use crate::database::{blocking, open_db};
use futures::StreamExt;
use hickory_resolver::TokioResolver;
use rusqlite::{Connection, params};
use serde::Serialize;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

const PAUSED_KEY: &str = "email_checks_paused";
const HELO_NAME: &str = "localhost.localdomain";
const STEP_TIMEOUT: Duration = Duration::from_secs(15);
const RCPT_PAUSE: Duration = Duration::from_millis(500);
const SESSION_SIZE: usize = 20;
const ROUND_DOMAINS: usize = 40;
const PARALLEL_DOMAINS: usize = 8;
const MAX_MISSING_PER_SESSION: usize = 10;
const MAX_ATTEMPTS: i64 = 3;
const STRIKES_TO_BLACKLIST: i64 = 2;
const SESSION_GAP: i64 = 45;
const TOUCHY_GAP: i64 = 10 * 60;
const REFUSED_GAP: i64 = 30 * 60;
const SECOND_CHECK: i64 = 6 * 60 * 60;
const REACHABLE_HOSTS: [&str; 2] = [
    "gmail-smtp-in.l.google.com",
    "istruzione-it.mail.protection.outlook.com",
];
const MISSING_NOTE: &str = "Casella inesistente (verifica)";

const IDLE: u8 = 0;
const RUNNING: u8 = 1;
const BLOCKED: u8 = 2;
static NETWORK: AtomicU8 = AtomicU8::new(IDLE);

pub(crate) fn network_blocked() -> bool {
    NETWORK.load(Ordering::Relaxed) == BLOCKED
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Reply {
    Accepted,
    Missing,
    Unclear,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Verdict {
    Valid,
    Missing,
    Unclear,
}

#[derive(Debug, Default, PartialEq)]
struct DomainReport {
    answered: bool,
    accepts_all: bool,
    results: Vec<(String, Verdict)>,
}

fn classify(code: u16, text: &str) -> Reply {
    if matches!(code, 250 | 251) {
        return Reply::Accepted;
    }
    if !matches!(code, 550 | 551 | 553 | 554) {
        return Reply::Unclear;
    }
    let text = text.to_lowercase();
    const REFUSALS: [&str; 17] = [
        "block",
        "spam",
        "blacklist",
        "reputation",
        "dynamic",
        "helo",
        "ehlo",
        "reverse",
        "ptr",
        "banned",
        "relay",
        "rate",
        "too many",
        "authentication",
        "client host",
        "sender",
        "your ip",
    ];
    const UNKNOWN: [&str; 22] = [
        "5.1.1",
        "5.1.10",
        "invalid recipient",
        "user unknown",
        "unknown user",
        "recipient unknown",
        "unknown recipient",
        "does not exist",
        "doesn't exist",
        "no such",
        "mailbox unavailable",
        "mailbox not found",
        "no mailbox",
        "user not found",
        "recipient not found",
        "address not found",
        "invalid or expired",
        "unrouteable address",
        "recipient address rejected: access denied",
        "account is disabled",
        "mailbox is inactive",
        "utente sconosciuto",
    ];
    if REFUSALS.iter().any(|word| text.contains(word)) {
        return Reply::Unclear;
    }
    if UNKNOWN.iter().any(|word| text.contains(word)) {
        return Reply::Missing;
    }
    Reply::Unclear
}

struct Session {
    stream: BufReader<TcpStream>,
}

impl Session {
    async fn open(host: &str, port: u16) -> Option<Self> {
        let stream = tokio::time::timeout(STEP_TIMEOUT, TcpStream::connect((host, port)))
            .await
            .ok()?
            .ok()?;
        let mut session = Self {
            stream: BufReader::new(stream),
        };
        if session.read().await?.0 != 220 {
            return None;
        }
        if session.say(&format!("EHLO {HELO_NAME}")).await?.0 != 250 {
            return None;
        }
        (session.say("MAIL FROM:<>").await?.0 == 250).then_some(session)
    }

    async fn read(&mut self) -> Option<(u16, String)> {
        let mut text = String::new();
        loop {
            let mut line = String::new();
            let read = tokio::time::timeout(STEP_TIMEOUT, self.stream.read_line(&mut line))
                .await
                .ok()?
                .ok()?;
            if read == 0 || text.len() > 8_192 {
                return None;
            }
            text.push_str(line.get(4..).unwrap_or_default());
            if line.as_bytes().get(3) != Some(&b'-') {
                return Some((line.get(..3)?.parse().ok()?, text));
            }
        }
    }

    async fn say(&mut self, command: &str) -> Option<(u16, String)> {
        tokio::time::timeout(
            STEP_TIMEOUT,
            self.stream
                .get_mut()
                .write_all(format!("{command}\r\n").as_bytes()),
        )
        .await
        .ok()?
        .ok()?;
        self.read().await
    }

    async fn ask(&mut self, email: &str) -> Option<(u16, String)> {
        self.say(&format!("RCPT TO:<{email}>")).await
    }
}

async fn ask_server(host: &str, port: u16, domain: &str, emails: &[String]) -> DomainReport {
    let mut report = DomainReport::default();
    let Some(mut session) = Session::open(host, port).await else {
        return report;
    };
    let invented = format!("zz{}@{domain}", uuid::Uuid::new_v4().simple());
    let Some((code, text)) = session.ask(&invented).await else {
        return report;
    };
    let control = classify(code, &text);
    if control == Reply::Accepted {
        report.answered = true;
        report.accepts_all = true;
        let _ = session.say("QUIT").await;
        return report;
    }
    let mut missing = 0;
    for email in emails {
        tokio::time::sleep(RCPT_PAUSE).await;
        let Some((code, text)) = session.ask(email).await else {
            break;
        };
        if matches!(code, 421 | 452) {
            break;
        }
        report.answered = true;
        let verdict = match (classify(code, &text), control) {
            (Reply::Accepted, Reply::Missing) => Verdict::Valid,
            (Reply::Missing, _) => Verdict::Missing,
            _ => Verdict::Unclear,
        };
        missing += usize::from(verdict == Verdict::Missing);
        report.results.push((email.clone(), verdict));
        if missing >= MAX_MISSING_PER_SESSION {
            break;
        }
    }
    let _ = session.say("QUIT").await;
    report
}

async fn check_domain(resolver: &TokioResolver, domain: &str, emails: &[String]) -> DomainReport {
    let routing = crate::parsing::validate_domain(resolver, domain).await;
    match routing.status {
        crate::EmailStatus::Valid => {}
        crate::EmailStatus::DomainMissingMx => {
            return DomainReport {
                answered: true,
                accepts_all: false,
                results: emails
                    .iter()
                    .map(|email| (email.clone(), Verdict::Missing))
                    .collect(),
            };
        }
        _ => return DomainReport::default(),
    }
    let hosts = if routing.mx_hosts.is_empty() {
        vec![domain.to_owned()]
    } else {
        routing.mx_hosts
    };
    for host in hosts.iter().take(2) {
        let report = ask_server(host, 25, domain, emails).await;
        if report.answered {
            return report;
        }
    }
    DomainReport::default()
}

pub(crate) fn ensure_checks(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS email_checks (
            email TEXT PRIMARY KEY,
            domain TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'pending',
            strikes INTEGER NOT NULL DEFAULT 0,
            attempts INTEGER NOT NULL DEFAULT 0,
            priority INTEGER NOT NULL DEFAULT 0,
            next_at INTEGER DEFAULT 0,
            checked_at TEXT
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS idx_email_checks_due ON email_checks(domain,next_at);
         CREATE INDEX IF NOT EXISTS idx_email_checks_status ON email_checks(status);
         CREATE INDEX IF NOT EXISTS idx_email_checks_priority
             ON email_checks(domain,next_at) WHERE priority=1;
         CREATE TABLE IF NOT EXISTS email_check_domains (
            domain TEXT PRIMARY KEY,
            accepts_all INTEGER NOT NULL DEFAULT 0,
            answered INTEGER NOT NULL DEFAULT 0,
            failures INTEGER NOT NULL DEFAULT 0,
            next_at INTEGER NOT NULL DEFAULT 0
         ) WITHOUT ROWID;",
    )
    .map_err(|error| error.to_string())
}

fn settle_known_domains(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "INSERT OR IGNORE INTO email_check_domains(domain) SELECT DISTINCT domain FROM email_checks;
         UPDATE email_checks SET status='uncertain', next_at=NULL WHERE status='pending' AND domain IN
            (SELECT domain FROM email_check_domains WHERE accepts_all=1);",
    )
    .map_err(|error| error.to_string())
}

fn enqueue_contacts(db: &mut Connection) -> Result<(), String> {
    ensure_checks(db)?;
    let tx = db.transaction().map_err(|error| error.to_string())?;
    crate::address_repair::recover_blacklisted(&tx)?;
    crate::address_repair::tidy_contacts(
        &tx,
        "WHERE is_pec=0 AND is_exportable=1 AND instr(email,'@')>1
           AND NOT EXISTS (SELECT 1 FROM email_checks WHERE email_checks.email=lower(contacts.email))",
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO email_checks(email,domain)
         SELECT lower(email), lower(substr(email,instr(email,'@')+1)) FROM contacts
         WHERE is_pec=0 AND is_exportable=1 AND instr(email,'@')>1
           AND NOT EXISTS (SELECT 1 FROM email_checks WHERE email_checks.email=lower(contacts.email))",
        [],
    )
    .map_err(|error| error.to_string())?;
    settle_known_domains(&tx)?;
    tx.commit().map_err(|error| error.to_string())
}

pub(crate) fn prioritize(db: &Connection, emails: &[String]) -> Result<(), String> {
    ensure_checks(db)?;
    let mut statement = db
        .prepare(
            "INSERT INTO email_checks(email,domain,priority) VALUES(?1,?2,1)
             ON CONFLICT(email) DO UPDATE SET priority=1",
        )
        .map_err(|error| error.to_string())?;
    for email in emails {
        let domain = email.rsplit('@').next().unwrap_or_default();
        statement
            .execute(params![email, domain])
            .map_err(|error| error.to_string())?;
    }
    settle_known_domains(db)
}

fn due_domains(
    db: &Connection,
    now: i64,
    priority: bool,
    limit: usize,
) -> Result<Vec<String>, String> {
    let filter = if priority { "AND c.priority=1" } else { "" };
    let mut statement = db
        .prepare(&format!(
            "SELECT d.domain FROM email_check_domains d WHERE d.next_at<=?1 AND EXISTS
                (SELECT 1 FROM email_checks c WHERE c.domain=d.domain AND c.next_at<=?1 {filter})
             ORDER BY d.next_at LIMIT ?2"
        ))
        .map_err(|error| error.to_string())?;
    statement
        .query_map(params![now, limit as i64], |row| row.get(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())
}

fn next_round(db: &Connection, now: i64) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut domains = due_domains(db, now, true, ROUND_DOMAINS)?;
    for domain in due_domains(db, now, false, ROUND_DOMAINS)? {
        if domains.len() < ROUND_DOMAINS && !domains.contains(&domain) {
            domains.push(domain);
        }
    }
    let mut statement = db
        .prepare(
            "SELECT email FROM email_checks WHERE domain=?1 AND next_at<=?2
             ORDER BY priority DESC, next_at LIMIT ?3",
        )
        .map_err(|error| error.to_string())?;
    domains
        .into_iter()
        .map(|domain| {
            let emails = statement
                .query_map(params![domain, now, SESSION_SIZE as i64], |row| row.get(0))
                .map_err(|error| error.to_string())?
                .collect::<Result<Vec<String>, _>>()
                .map_err(|error| error.to_string())?;
            Ok((domain, emails))
        })
        .collect()
}

fn save_report(
    db: &mut Connection,
    domain: &str,
    report: &DomainReport,
    now: i64,
) -> Result<(), String> {
    let tx = db.transaction().map_err(|error| error.to_string())?;
    let run = |sql: &str, values: &[&dyn rusqlite::ToSql]| {
        tx.execute(sql, values).map_err(|error| error.to_string())
    };
    let mut blacklist = Vec::new();
    if report.accepts_all {
        run(
            "UPDATE email_check_domains SET accepts_all=1, answered=1 WHERE domain=?1",
            &[&domain],
        )?;
        run(
            "UPDATE email_checks SET status='uncertain', next_at=NULL, checked_at=datetime('now')
             WHERE domain=?1 AND next_at IS NOT NULL",
            &[&domain],
        )?;
    } else if report.answered {
        run(
            "UPDATE email_check_domains SET answered=1,
                next_at=?2+CASE WHEN failures>0 THEN ?4 ELSE ?3 END WHERE domain=?1",
            &[&domain, &now, &SESSION_GAP, &TOUCHY_GAP],
        )?;
        for (email, verdict) in &report.results {
            match verdict {
                Verdict::Valid => {
                    run(
                        "UPDATE email_checks SET status='valid', strikes=0, next_at=NULL,
                            checked_at=datetime('now') WHERE email=?1",
                        &[email],
                    )?;
                    run(
                        "UPDATE contacts SET mailbox_status='valid' WHERE email=?1 COLLATE NOCASE",
                        &[email],
                    )?;
                }
                Verdict::Missing => {
                    run(
                        "UPDATE email_checks SET strikes=strikes+1, checked_at=datetime('now'),
                            status=CASE WHEN strikes+1>=?2 THEN 'missing' ELSE 'suspect' END,
                            next_at=CASE WHEN strikes+1>=?2 THEN NULL ELSE ?3 END WHERE email=?1",
                        &[email, &STRIKES_TO_BLACKLIST, &(now + SECOND_CHECK)],
                    )?;
                    let confirmed: bool = tx
                        .query_row(
                            "SELECT status='missing' FROM email_checks WHERE email=?1",
                            params![email],
                            |row| row.get(0),
                        )
                        .map_err(|error| error.to_string())?;
                    if confirmed {
                        blacklist.push((email.clone(), MISSING_NOTE.to_owned()));
                    }
                }
                Verdict::Unclear => {
                    run(
                        "UPDATE email_checks SET status='uncertain', attempts=attempts+1,
                            checked_at=datetime('now'),
                            next_at=CASE WHEN attempts+1>=?2 THEN NULL ELSE ?3 END WHERE email=?1",
                        &[email, &MAX_ATTEMPTS, &(now + REFUSED_GAP)],
                    )?;
                }
            }
        }
    } else {
        run(
            "UPDATE email_check_domains SET failures=failures+1, next_at=?2+CASE
                WHEN answered=1 THEN ?3 WHEN failures>=3 THEN 4*?4 ELSE ?4 END WHERE domain=?1",
            &[&domain, &now, &REFUSED_GAP, &SECOND_CHECK],
        )?;
        run(
            "UPDATE email_checks SET status='uncertain' WHERE domain=?1 AND status='pending'
               AND NOT EXISTS (SELECT 1 FROM email_check_domains d WHERE d.domain=?1 AND d.answered=1)",
            &[&domain],
        )?;
    }
    tx.commit().map_err(|error| error.to_string())?;
    if !blacklist.is_empty() {
        crate::email_campaigns::record_suppressions(db, &blacklist, "verifica")?;
    }
    Ok(())
}

fn is_paused(db: &Connection) -> bool {
    db.query_row(
        "SELECT value='1' FROM app_settings WHERE key=?1",
        params![PAUSED_KEY],
        |row| row.get(0),
    )
    .unwrap_or(false)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CheckStatus {
    total: i64,
    checked: i64,
    valid: i64,
    missing: i64,
    uncertain: i64,
    state: String,
}

fn check_status(db: &Connection) -> Result<CheckStatus, String> {
    ensure_checks(db)?;
    let mut status = CheckStatus::default();
    let mut statement = db
        .prepare("SELECT status,COUNT(*) FROM email_checks GROUP BY status")
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|error| error.to_string())?;
    for row in rows {
        let (name, count) = row.map_err(|error| error.to_string())?;
        status.total += count;
        match name.as_str() {
            "valid" => status.valid += count,
            "missing" | "suspect" => status.missing += count,
            "uncertain" => status.uncertain += count,
            _ => continue,
        }
        status.checked += count;
    }
    status.state = if is_paused(db) {
        "paused"
    } else if network_blocked() {
        "blocked"
    } else {
        "running"
    }
    .to_owned();
    Ok(status)
}

#[tauri::command]
pub(crate) async fn get_email_check_status(app: tauri::AppHandle) -> Result<CheckStatus, String> {
    blocking(move || check_status(&*open_db(&app)?)).await
}

#[tauri::command]
pub(crate) async fn set_email_checks_paused(
    app: tauri::AppHandle,
    paused: bool,
) -> Result<CheckStatus, String> {
    blocking(move || {
        let db = open_db(&app)?;
        db.execute(
            "INSERT INTO app_settings(key,value,updated_at) VALUES(?1,?2,?3)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
            params![
                PAUSED_KEY,
                if paused { "1" } else { "0" },
                chrono::Utc::now().to_rfc3339()
            ],
        )
        .map_err(|error| error.to_string())?;
        check_status(&db)
    })
    .await
}

async fn mail_port_open() -> bool {
    for host in REACHABLE_HOSTS {
        if Session::open(host, 25).await.is_some() {
            return true;
        }
    }
    false
}

async fn run_round(app: &tauri::AppHandle, resolver: &TokioResolver) -> Result<bool, String> {
    let now = chrono::Utc::now().timestamp();
    let handle = app.clone();
    let round = blocking(move || {
        let db = open_db(&handle)?;
        if is_paused(&db) {
            return Ok(Vec::new());
        }
        next_round(&db, now)
    })
    .await?;
    if round.is_empty() {
        return Ok(false);
    }
    let mut reports = futures::stream::iter(round)
        .map(|(domain, emails)| async move {
            let report = check_domain(resolver, &domain, &emails).await;
            (domain, report)
        })
        .buffer_unordered(PARALLEL_DOMAINS);
    let mut silent = 0;
    while let Some((domain, report)) = reports.next().await {
        silent = if report.answered { 0 } else { silent + 1 };
        if silent > PARALLEL_DOMAINS && !mail_port_open().await {
            NETWORK.store(BLOCKED, Ordering::Relaxed);
            return Ok(false);
        }
        let handle = app.clone();
        blocking(move || {
            let mut db = open_db(&handle)?;
            save_report(&mut db, &domain, &report, chrono::Utc::now().timestamp())
        })
        .await?;
    }
    Ok(true)
}

pub(crate) async fn watch_mailboxes(app: tauri::AppHandle) {
    tokio::time::sleep(Duration::from_secs(30)).await;
    let Some(resolver) = TokioResolver::builder_tokio()
        .ok()
        .and_then(|builder| builder.build().ok())
    else {
        return;
    };
    let mut filled_at = 0;
    loop {
        if NETWORK.load(Ordering::Relaxed) != RUNNING {
            let open = mail_port_open().await;
            NETWORK.store(if open { RUNNING } else { BLOCKED }, Ordering::Relaxed);
            if !open {
                tokio::time::sleep(Duration::from_secs(10 * 60)).await;
                continue;
            }
        }
        let now = chrono::Utc::now().timestamp();
        if now - filled_at > 60 * 60 {
            let handle = app.clone();
            if blocking(move || enqueue_contacts(&mut *open_db(&handle)?))
                .await
                .is_ok()
            {
                filled_at = now;
            }
        }
        if !matches!(run_round(&app, &resolver).await, Ok(true)) {
            tokio::time::sleep(Duration::from_secs(20)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_clear_answers_mean_a_missing_mailbox() {
        for text in [
            "Invalid Recipient <a@libero.it> [smtp-12.iol.local; LIB_520]",
            "RCPT TO:<a@tin.it> User unknown",
            "5.1.1 <a@tiscali.it> recipient does not exist",
            "5.4.1 Recipient address rejected: Access denied. For more information see https://aka.ms/EXOSmtpErrors",
            "5.5.0 Requested action not taken: mailbox unavailable (S2017062302).",
            "5.7.1 Backscatter Protection detected an invalid or expired email address",
        ] {
            assert_eq!(classify(550, text), Reply::Missing, "{text}");
        }
        for (code, text) in [
            (550, "5.7.1 Service unavailable, client host blocked"),
            (550, "5.7.606 Access denied, banned sending IP"),
            (554, "5.7.1 Relay access denied"),
            (504, "5.5.2 Helo command rejected"),
            (550, "mailbox unavailable due to spam reputation"),
            (450, "4.2.0 Recipient address rejected: Greylisted"),
            (452, "Too many recipients"),
        ] {
            assert_eq!(classify(code, text), Reply::Unclear, "{text}");
        }
        assert_eq!(classify(250, "2.1.5 OK"), Reply::Accepted);
    }

    async fn mail_server(accepts_all: bool, drop_after: usize) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(socket);
            stream.get_mut().write_all(b"220 pronto\r\n").await.unwrap();
            let mut asked = 0;
            loop {
                let mut line = String::new();
                if stream.read_line(&mut line).await.unwrap_or(0) == 0 {
                    return;
                }
                let reply: &[u8] = if line.starts_with("EHLO") {
                    b"250-ciao\r\n250 SIZE 1000\r\n"
                } else if line.starts_with("RCPT") {
                    asked += 1;
                    if asked > drop_after {
                        return;
                    }
                    if accepts_all || line.contains("buona") {
                        b"250 ok\r\n"
                    } else {
                        b"550 5.1.1 User unknown\r\n"
                    }
                } else {
                    assert!(!line.starts_with("DATA"));
                    b"250 ok\r\n"
                };
                stream.get_mut().write_all(reply).await.unwrap();
            }
        });
        port
    }

    #[tokio::test]
    async fn server_answers_become_verdicts() {
        let emails = ["buona@x.it", "morta@x.it", "altra@x.it"].map(str::to_owned);
        let port = mail_server(false, 3).await;
        let report = ask_server("127.0.0.1", port, "x.it", &emails).await;
        assert!(report.answered && !report.accepts_all);
        assert_eq!(
            report.results,
            [
                (emails[0].clone(), Verdict::Valid),
                (emails[1].clone(), Verdict::Missing),
            ]
        );
        let port = mail_server(true, 9).await;
        let report = ask_server("127.0.0.1", port, "x.it", &emails).await;
        assert!(report.accepts_all && report.results.is_empty());
    }

    fn contact_db(emails: &[&str]) -> Connection {
        let mut db = crate::test_support::migrated_db();
        for email in emails {
            let (local, domain) = email.split_once('@').unwrap();
            db.execute(
                "INSERT INTO contacts(id,email,email_local_part,email_domain,email_tld,status,validation_notes,source_file,category,is_exportable,is_pec) \
                 VALUES(?1,?1,?2,?3,'.it','valid','[]','t','Cultura',1,0)",
                params![email, local, domain],
            )
            .unwrap();
        }
        db.execute("UPDATE contacts SET is_exportable=1", [])
            .unwrap();
        enqueue_contacts(&mut db).unwrap();
        db
    }

    fn status_of(db: &Connection, email: &str) -> String {
        db.query_row(
            "SELECT status FROM email_checks WHERE email=?1",
            params![email],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn a_mailbox_is_blacklisted_only_after_two_checks() {
        let mut db = contact_db(&["a@x.it", "b@x.it"]);
        let report = DomainReport {
            answered: true,
            accepts_all: false,
            results: vec![
                ("a@x.it".to_owned(), Verdict::Missing),
                ("b@x.it".to_owned(), Verdict::Valid),
            ],
        };
        save_report(&mut db, "x.it", &report, 1_000).unwrap();
        assert_eq!(status_of(&db, "a@x.it"), "suspect");
        assert_eq!(status_of(&db, "b@x.it"), "valid");
        let banned = |db: &Connection| {
            crate::email_campaigns::blacklisted_among(db, &["a@x.it".to_owned()])
                .unwrap()
                .len()
        };
        assert_eq!(banned(&db), 0);
        assert!(next_round(&db, 1_000 + 60).unwrap().is_empty());
        let later = 1_000 + SECOND_CHECK;
        assert_eq!(
            next_round(&db, later).unwrap(),
            [("x.it".to_owned(), vec!["a@x.it".to_owned()])]
        );
        save_report(&mut db, "x.it", &report, later).unwrap();
        assert_eq!(banned(&db), 1);
        let status = check_status(&db).unwrap();
        assert_eq!((status.total, status.valid, status.missing), (2, 1, 1));
    }

    #[test]
    fn silent_and_accept_all_domains_stay_uncertain() {
        let mut db = contact_db(&["a@x.it", "b@y.it", "c@z.it"]);
        save_report(&mut db, "x.it", &DomainReport::default(), 1_000).unwrap();
        let accepts_all = DomainReport {
            answered: true,
            accepts_all: true,
            results: Vec::new(),
        };
        save_report(&mut db, "y.it", &accepts_all, 1_000).unwrap();
        assert_eq!(status_of(&db, "a@x.it"), "uncertain");
        assert_eq!(status_of(&db, "b@y.it"), "uncertain");
        assert_eq!(status_of(&db, "c@z.it"), "pending");
        prioritize(&db, &["nuovo@y.it".to_owned(), "c@z.it".to_owned()]).unwrap();
        assert_eq!(status_of(&db, "nuovo@y.it"), "uncertain");
        let round = next_round(&db, 1_001).unwrap();
        assert_eq!(round, [("z.it".to_owned(), vec!["c@z.it".to_owned()])]);
    }

    #[test]
    fn a_touchy_server_keeps_its_addresses_waiting() {
        let mut db = contact_db(&["a@x.it", "b@x.it"]);
        let first = DomainReport {
            answered: true,
            accepts_all: false,
            results: vec![("a@x.it".to_owned(), Verdict::Valid)],
        };
        save_report(&mut db, "x.it", &first, 1_000).unwrap();
        save_report(&mut db, "x.it", &DomainReport::default(), 2_000).unwrap();
        assert_eq!(status_of(&db, "b@x.it"), "pending");
        assert!(next_round(&db, 2_100).unwrap().is_empty());
        assert_eq!(next_round(&db, 2_000 + REFUSED_GAP).unwrap().len(), 1);
    }

    #[tokio::test]
    #[ignore = "contatta server di posta reali: EMAIL_CHECK_SAMPLE=file con «esito indirizzo» per riga"]
    async fn live_sample_matches_known_outcomes() {
        let Ok(path) = std::env::var("EMAIL_CHECK_SAMPLE") else {
            return;
        };
        let text = std::fs::read_to_string(path).unwrap();
        let mut domains: std::collections::BTreeMap<String, Vec<String>> = Default::default();
        let mut known = std::collections::HashMap::new();
        for line in text.lines() {
            let (outcome, email) = line.split_once(' ').unwrap();
            known.insert(email.to_owned(), outcome.to_owned());
            domains
                .entry(email.rsplit('@').next().unwrap().to_owned())
                .or_default()
                .push(email.to_owned());
        }
        let resolver = TokioResolver::builder_tokio().unwrap().build().unwrap();
        let resolver = &resolver;
        let reports: Vec<_> = futures::stream::iter(domains)
            .map(|(domain, emails)| async move {
                let report = check_domain(resolver, &domain, &emails).await;
                (domain, emails.len(), report)
            })
            .buffer_unordered(PARALLEL_DOMAINS)
            .collect()
            .await;
        let mut table: std::collections::BTreeMap<(String, String), usize> = Default::default();
        for (domain, count, report) in reports {
            println!(
                "{domain} {count} risponde={} accetta_tutto={} esiti={}",
                report.answered,
                report.accepts_all,
                report.results.len()
            );
            for (email, verdict) in report.results {
                *table
                    .entry((known[&email].clone(), format!("{verdict:?}")))
                    .or_default() += 1;
                assert!(!(known[&email] == "delivered" && verdict == Verdict::Missing));
            }
        }
        println!("{table:?}");
    }
}
