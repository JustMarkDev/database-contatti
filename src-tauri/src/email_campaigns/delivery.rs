use super::*;
use crate::database::{blocking, open_db};

#[derive(Clone)]
enum Store {
    App(tauri::AppHandle),
    #[cfg(test)]
    File(PathBuf),
}

impl Store {
    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Connection) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let store = self.clone();
        blocking(move || match store {
            Store::App(app) => work(&mut *open_db(&app)?),
            #[cfg(test)]
            Store::File(path) => {
                work(&mut Connection::open(path).map_err(|error| error.to_string())?)
            }
        })
        .await
    }

    async fn pull_suppressions(&self, nightmail: &Nightmail) -> Result<(), String> {
        match self {
            Store::App(app) => pull_suppressions(app, nightmail).await.map(|_| ()),
            #[cfg(test)]
            Store::File(_) => Ok(()),
        }
    }
}

static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const TICK: Duration = Duration::from_secs(60);
const RELIABLE_SCORE: i64 = 65;
const SMALL_LOT: usize = 100;
const FULL_LOT: usize = 500;
const DAILY_BOUNCES: i64 = 9;
const BOUNCE_RESERVE: i64 = 2;
const GOOD_ONES_RESERVE: usize = 3;
const SETTLE_MINUTES: i64 = 30;
const DAY_SECONDS: i64 = 24 * 60 * 60;

const CHECKING: &str = "Verifica indirizzi";
const COOLING: &str = "Pausa rimbalzi: riprende da solo";
const DAILY: &str = "Limite di oggi raggiunto";
const SETTLING: &str = "In attesa degli esiti";
const HELD: &str = "Account in pausa su Nightmail";

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Uploaded,
    Institution,
    Person,
}

const KINDS: [(Kind, &str, &str); 3] = [
    (Kind::Uploaded, "uploaded", UPLOAD_EVIDENCE),
    (Kind::Institution, "institution", CONSENT_EVIDENCE),
    (Kind::Person, "person", PERSONAL_EVIDENCE),
];

impl Kind {
    fn name(self) -> &'static str {
        KINDS
            .iter()
            .find(|(kind, _, _)| *kind == self)
            .map_or("institution", |(_, name, _)| name)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Delivery {
    id: String,
    state: String,
    per_day: Option<i64>,
    rate_share: f64,
    note: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct Lot {
    id: String,
    size: i64,
    launched_at: Option<i64>,
    settled: bool,
    summary: Option<String>,
}

pub(super) fn ensure_tables(db: &Connection) -> Result<(), String> {
    ensure_send_log(db)?;
    crate::email_verify::ensure_checks(db)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS email_deliveries (
            campaign_id TEXT PRIMARY KEY,
            state TEXT NOT NULL,
            per_day INTEGER,
            rate_share REAL NOT NULL DEFAULT 0.5,
            note TEXT
         );
         CREATE TABLE IF NOT EXISTS email_delivery_queue (
            campaign_id TEXT NOT NULL,
            email TEXT NOT NULL,
            kind TEXT NOT NULL,
            score INTEGER NOT NULL,
            lot_id TEXT,
            PRIMARY KEY (campaign_id, email)
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS idx_email_delivery_queue_lot
             ON email_delivery_queue(campaign_id, lot_id);
         CREATE TABLE IF NOT EXISTS email_delivery_lots (
            lot_id TEXT PRIMARY KEY,
            campaign_id TEXT NOT NULL,
            size INTEGER NOT NULL,
            launched_at INTEGER,
            settled INTEGER NOT NULL DEFAULT 0,
            summary TEXT
         );",
    )
    .map_err(|error| error.to_string())
}

fn scores(db: &Connection) -> Result<std::collections::HashMap<String, i64>, String> {
    let mut statement = db
        .prepare("SELECT lower(email),coalesce(quality_score,0) FROM contacts")
        .map_err(|error| error.to_string())?;
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(|error| error.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())
}

pub(super) fn enqueue(
    db: &mut Connection,
    campaign_id: &str,
    recipients: &[(String, Kind)],
) -> Result<(), String> {
    ensure_tables(db)?;
    let scores = scores(db)?;
    let tx = db.transaction().map_err(|error| error.to_string())?;
    forget(&tx, campaign_id)?;
    tx.execute(
        "INSERT INTO email_deliveries(campaign_id,state) VALUES(?1,'ready')",
        params![campaign_id],
    )
    .map_err(|error| error.to_string())?;
    {
        let mut statement = tx
            .prepare(
                "INSERT OR IGNORE INTO email_delivery_queue(campaign_id,email,kind,score) VALUES(?1,?2,?3,?4)",
            )
            .map_err(|error| error.to_string())?;
        for (email, kind) in recipients {
            let score = match kind {
                Kind::Person => 100,
                _ if crate::address_flaws::address_flaws(email).any() => 0,
                _ => scores.get(email).copied().unwrap_or(RELIABLE_SCORE),
            };
            statement
                .execute(params![campaign_id, email, kind.name(), score])
                .map_err(|error| error.to_string())?;
        }
    }
    let emails: Vec<String> = recipients.iter().map(|(email, _)| email.clone()).collect();
    record_attached(&tx, campaign_id, &emails)?;
    crate::email_verify::prioritize(&tx, &emails)?;
    tx.commit().map_err(|error| error.to_string())
}

pub(super) fn forget(db: &Connection, campaign_id: &str) -> Result<(), String> {
    ensure_tables(db)?;
    for table in [
        "email_deliveries",
        "email_delivery_queue",
        "email_delivery_lots",
    ] {
        db.execute(
            &format!("DELETE FROM {table} WHERE campaign_id=?1"),
            params![campaign_id],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn deliveries(db: &Connection) -> Result<Vec<Delivery>, String> {
    ensure_tables(db)?;
    let mut statement = db
        .prepare("SELECT campaign_id,state,per_day,rate_share,note FROM email_deliveries WHERE state<>'ready'")
        .map_err(|error| error.to_string())?;
    statement
        .query_map([], |row| {
            Ok(Delivery {
                id: row.get(0)?,
                state: row.get(1)?,
                per_day: row.get(2)?,
                rate_share: row.get(3)?,
                note: row.get(4)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())
}

fn lots(db: &Connection, campaign_id: &str) -> Result<Vec<Lot>, String> {
    let mut statement = db
        .prepare(
            "SELECT lot_id,size,launched_at,settled,summary FROM email_delivery_lots
             WHERE campaign_id=?1 ORDER BY rowid",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map(params![campaign_id], |row| {
            Ok(Lot {
                id: row.get(0)?,
                size: row.get(1)?,
                launched_at: row.get(2)?,
                settled: row.get(3)?,
                summary: row.get(4)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())
}

fn set_state(
    db: &Connection,
    campaign_id: &str,
    state: &str,
    note: Option<&str>,
) -> Result<(), String> {
    db.execute(
        "UPDATE email_deliveries SET state=?2, note=?3 WHERE campaign_id=?1",
        params![campaign_id, state, note],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn sent_since(db: &Connection, campaign_id: Option<&str>, since: i64) -> Result<i64, String> {
    db.query_row(
        "SELECT coalesce(sum(size),0) FROM email_delivery_lots
         WHERE launched_at>=?1 AND (?2 IS NULL OR campaign_id=?2)",
        params![since, campaign_id],
        |row| row.get(0),
    )
    .map_err(|error| error.to_string())
}

fn prune_queue(db: &Connection, campaign_id: &str) -> Result<(), String> {
    db.execute(
        "DELETE FROM email_delivery_queue WHERE campaign_id=?1 AND lot_id IS NULL AND (
            EXISTS (SELECT 1 FROM blacklist WHERE normalized_email=email_delivery_queue.email)
            OR EXISTS (SELECT 1 FROM email_checks c
                       WHERE c.email=email_delivery_queue.email AND c.status='missing'))",
        params![campaign_id],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

#[derive(Debug, Default, PartialEq)]
struct Pending {
    ready: Vec<(String, String)>,
    doubtful: Vec<(String, String)>,
    waiting: usize,
}

fn pending(db: &Connection, campaign_id: &str, blocked: bool) -> Result<Pending, String> {
    let mut statement = db
        .prepare(
            "SELECT q.email,q.kind,q.score,coalesce(c.status,'pending')
             FROM email_delivery_queue q LEFT JOIN email_checks c ON c.email=q.email
             WHERE q.campaign_id=?1 AND q.lot_id IS NULL ORDER BY q.score DESC, q.email",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![campaign_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(|error| error.to_string())?;
    let mut pending = Pending::default();
    for row in rows {
        let (email, kind, score, status) = row.map_err(|error| error.to_string())?;
        match status.as_str() {
            "valid" => pending.ready.push((email, kind)),
            "suspect" => pending.waiting += 1,
            "pending" if !blocked => pending.waiting += 1,
            _ if score >= RELIABLE_SCORE => pending.ready.push((email, kind)),
            _ => pending.doubtful.push((email, kind)),
        }
    }
    Ok(pending)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Limits {
    sent: i64,
    bounced: i64,
    room: usize,
    lot: usize,
}

#[derive(Debug, PartialEq)]
enum Step {
    Send { ready: usize, doubtful: usize },
    Wait(&'static str),
    Done,
}

fn spare_bounces(limits: Limits, lot: usize) -> i64 {
    let allowed = DAILY_BOUNCES.max((limits.sent + lot as i64) * 15 / 1_000);
    allowed - limits.bounced - BOUNCE_RESERVE
}

fn next_step(ready: usize, doubtful: usize, waiting: usize, limits: Limits) -> Step {
    if ready + doubtful + waiting == 0 {
        return Step::Done;
    }
    if limits.room == 0 {
        return Step::Wait(DAILY);
    }
    let size = limits.lot.min(limits.room);
    let spare = spare_bounces(limits, size.min(ready));
    if spare <= 0 {
        return Step::Wait(COOLING);
    }
    if waiting > 0 && ready < size.min(SMALL_LOT / 2) {
        return Step::Wait(CHECKING);
    }
    let spare = spare as usize;
    if ready == 0 {
        return Step::Send {
            ready: 0,
            doubtful: doubtful.min(spare).min(size),
        };
    }
    let share = (size * doubtful).div_ceil(ready + doubtful);
    let doubtful = share
        .min(spare.saturating_sub(GOOD_ONES_RESERVE))
        .min((ready.min(size) / 25).max(1));
    let ready = ready.min(size.saturating_sub(doubtful).max(1));
    Step::Send {
        ready,
        doubtful: doubtful.min(size - ready),
    }
}

fn spread(rows: &[(String, String)], wanted: usize) -> Vec<String> {
    let wanted = wanted.min(rows.len());
    (0..wanted)
        .map(|index| rows[index * rows.len() / wanted].0.clone())
        .collect()
}

fn reserve_lot(
    db: &mut Connection,
    campaign_id: &str,
    lot_id: &str,
    emails: &[String],
) -> Result<(), String> {
    let tx = db.transaction().map_err(|error| error.to_string())?;
    tx.execute(
        "INSERT INTO email_delivery_lots(lot_id,campaign_id,size) VALUES(?1,?2,?3)",
        params![lot_id, campaign_id, emails.len() as i64],
    )
    .map_err(|error| error.to_string())?;
    for email in emails {
        tx.execute(
            "UPDATE email_delivery_queue SET lot_id=?3 WHERE campaign_id=?1 AND email=?2",
            params![campaign_id, email, lot_id],
        )
        .map_err(|error| error.to_string())?;
    }
    tx.commit().map_err(|error| error.to_string())
}

fn lot_emails(
    db: &Connection,
    campaign_id: &str,
    lot_id: &str,
) -> Result<Vec<Vec<String>>, String> {
    let mut statement = db
        .prepare(
            "SELECT email FROM email_delivery_queue WHERE campaign_id=?1 AND lot_id=?2 AND kind=?3",
        )
        .map_err(|error| error.to_string())?;
    KINDS
        .iter()
        .map(|(_, name, _)| {
            statement
                .query_map(params![campaign_id, lot_id, name], |row| row.get(0))
                .map_err(|error| error.to_string())?
                .collect::<Result<Vec<String>, _>>()
                .map_err(|error| error.to_string())
        })
        .collect()
}

fn lot_launched(
    db: &mut Connection,
    campaign_id: &str,
    lot_id: &str,
    now: i64,
) -> Result<(), String> {
    let tx = db.transaction().map_err(|error| error.to_string())?;
    tx.execute(
        "UPDATE email_delivery_lots SET launched_at=?2 WHERE lot_id=?1",
        params![lot_id, now],
    )
    .map_err(|error| error.to_string())?;
    tx.execute(
        "UPDATE email_campaign_sends SET launched_at=datetime('now') WHERE campaign_id=?1 AND email IN
            (SELECT email FROM email_delivery_queue WHERE campaign_id=?1 AND lot_id=?2)",
        params![campaign_id, lot_id],
    )
    .map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())
}

fn close_lot(db: &mut Connection, lot_id: &str, untouched: bool) -> Result<(), String> {
    let tx = db.transaction().map_err(|error| error.to_string())?;
    let steps: &[&str] = if untouched {
        &[
            "UPDATE email_delivery_queue SET lot_id=NULL WHERE lot_id=?1",
            "DELETE FROM email_delivery_lots WHERE lot_id=?1",
        ]
    } else {
        &["UPDATE email_delivery_lots SET settled=1 WHERE lot_id=?1"]
    };
    for sql in steps {
        tx.execute(sql, params![lot_id])
            .map_err(|error| error.to_string())?;
    }
    tx.commit().map_err(|error| error.to_string())
}

fn cancel_local(db: &mut Connection, campaign_id: &str) -> Result<(), String> {
    let tx = db.transaction().map_err(|error| error.to_string())?;
    for sql in [
        "UPDATE email_delivery_queue SET lot_id=NULL WHERE campaign_id=?1 AND lot_id IN
            (SELECT lot_id FROM email_delivery_lots WHERE campaign_id=?1 AND launched_at IS NULL)",
        "DELETE FROM email_delivery_lots WHERE campaign_id=?1 AND launched_at IS NULL",
        "UPDATE email_campaign_sends SET launched_at=NULL WHERE campaign_id=?1 AND email NOT IN
            (SELECT email FROM email_delivery_queue WHERE campaign_id=?1 AND lot_id IS NOT NULL)",
        "DELETE FROM email_delivery_queue WHERE campaign_id=?1 AND lot_id IS NULL",
    ] {
        tx.execute(sql, params![campaign_id])
            .map_err(|error| error.to_string())?;
    }
    set_state(&tx, campaign_id, "canceled", None)?;
    tx.commit().map_err(|error| error.to_string())
}

pub(super) fn start(
    db: &Connection,
    campaign_id: &str,
    pacing: &CampaignPacingChoice,
) -> Result<(), String> {
    ensure_tables(db)?;
    let rate_share = validate_rate_share(pacing.rate_share)?;
    let per_day = match pacing.mode.as_str() {
        "perDay" => Some(validate_per_day(
            pacing
                .per_day
                .ok_or("Scegli quanti messaggi inviare al giorno.")?,
        )?),
        "recommended" | "full" => None,
        _ => return Err("Ritmo di invio non riconosciuto.".to_owned()),
    };
    let updated = db
        .execute(
            "UPDATE email_deliveries SET state='active', per_day=?2, rate_share=?3, note=?4
             WHERE campaign_id=?1 AND state='ready'",
            params![campaign_id, per_day, rate_share, CHECKING],
        )
        .map_err(|error| error.to_string())?;
    if updated == 0 {
        return Err("Scegli di nuovo i destinatari prima di inviare.".to_owned());
    }
    mark_launched(db, campaign_id)
}

fn lot_draft(parent: &Value, number: usize) -> Value {
    let mut draft = strip_nulls(parent["draft"].clone());
    let name: String = parent["draft"]["name"]
        .as_str()
        .unwrap_or("Campagna")
        .chars()
        .take(190)
        .collect();
    if let Some(fields) = draft.as_object_mut() {
        fields.remove("audience");
        fields.insert("name".to_owned(), json!(format!("{name} · {number}")));
    }
    draft
}

async fn send_lot(
    nightmail: &Nightmail,
    lot_id: &str,
    emails: &[Vec<String>],
    rate_share: f64,
) -> Result<(), String> {
    let path = format!("/v1/campaigns/{lot_id}");
    if nightmail.get(&path).await?["state"].as_str() != Some("draft") {
        return Ok(());
    }
    let sources: Vec<(&[String], &str)> = emails
        .iter()
        .zip(KINDS)
        .map(|(emails, (_, _, evidence))| (emails.as_slice(), evidence))
        .collect();
    attach_audience(nightmail, lot_id, &sources).await?;
    let (_, revision) = editable_campaign(nightmail, lot_id).await?;
    nightmail
        .post(
            &format!("{path}/send"),
            &json!({
                "revision": revision,
                "pacing": { "autoPause": true, "rateShare": rate_share },
            }),
        )
        .await
        .map(|_| ())
}

fn outcomes_in(campaign: &Value) -> bool {
    let counts = &campaign["counts"]["byStatus"];
    let open: i64 = [
        "queued",
        "attempting",
        "accepted",
        "sent",
        "delayed",
        "acceptance_unknown",
    ]
    .iter()
    .filter_map(|key| counts[key].as_i64())
    .sum();
    let total = campaign["counts"]["total"].as_i64().unwrap_or_default();
    total > 0 && open * 50 <= total
}

async fn bounced_since(nightmail: &Nightmail, since: i64) -> Result<i64, String> {
    let from = chrono::DateTime::from_timestamp(since, 0)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let mut total = 0;
    let mut cursor: Option<String> = None;
    loop {
        let mut path = format!(
            "/v1/emails?limit={SYNC_PAGE_LIMIT}&status=bounced&since={}",
            urlencode(&from)
        );
        if let Some(cursor) = &cursor {
            path.push_str(&format!("&cursor={}", urlencode(cursor)));
        }
        let page = nightmail.get(&path).await?;
        total += page["data"].as_array().map_or(0, Vec::len) as i64;
        cursor = page["nextCursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            return Ok(total);
        }
    }
}

enum Outcome {
    Waiting(String),
    Paused(String),
    Done,
}

async fn launch_reserved(
    store: &Store,
    nightmail: &Nightmail,
    delivery: &Delivery,
    lot_id: &str,
) -> Result<Outcome, String> {
    let (campaign, lot) = (delivery.id.clone(), lot_id.to_owned());
    let emails = store.run(move |db| lot_emails(db, &campaign, &lot)).await?;
    if let Err(error) = send_lot(nightmail, lot_id, &emails, delivery.rate_share).await {
        return Ok(if error.contains("non raggiungibile") {
            Outcome::Waiting(error)
        } else {
            Outcome::Paused(error)
        });
    }
    let (campaign, lot) = (delivery.id.clone(), lot_id.to_owned());
    store
        .run(move |db| lot_launched(db, &campaign, &lot, chrono::Utc::now().timestamp()))
        .await?;
    Ok(Outcome::Waiting("In invio".to_owned()))
}

fn sender_held(sender: &SenderStatus) -> bool {
    matches!(sender.standing.as_deref(), Some("restrict") | Some("pause"))
}

async fn advance(
    store: &Store,
    nightmail: &Nightmail,
    delivery: &Delivery,
) -> Result<Outcome, String> {
    let now = chrono::Utc::now().timestamp();
    let since = now - DAY_SECONDS;
    let id = delivery.id.clone();
    let (lots, sent, sent_here) = store
        .run(move |db| {
            Ok((
                lots(db, &id)?,
                sent_since(db, None, since)?,
                sent_since(db, Some(&id), since)?,
            ))
        })
        .await?;
    if let Some(lot) = lots.iter().find(|lot| lot.launched_at.is_none()) {
        return launch_reserved(store, nightmail, delivery, &lot.id).await;
    }
    let sender = sender_status(&nightmail.get("/v1/sender-score").await?);
    if sender_held(&sender) {
        return Ok(Outcome::Waiting(HELD.to_owned()));
    }
    let bounced = bounced_since(nightmail, since).await?;
    let mut limits = Limits {
        sent,
        bounced,
        room: usize::MAX,
        lot: if sender.warming_up || sender.standing.is_some() {
            SMALL_LOT
        } else {
            FULL_LOT
        },
    };
    for (cap, used) in [(sender.daily_limit, sent), (delivery.per_day, sent_here)] {
        if let Some(cap) = cap {
            limits.room = limits.room.min((cap - used).max(0) as usize);
        }
    }
    if let Some(lot) = lots.last().filter(|lot| !lot.settled) {
        let campaign = nightmail.get(&format!("/v1/campaigns/{}", lot.id)).await?;
        let summary = campaign_summary(&campaign);
        let complaints = summary.counts.get("complained").copied().unwrap_or(0);
        if complaints >= 2 {
            return Ok(Outcome::Paused(
                "Più persone l'hanno segnata come spam".to_owned(),
            ));
        }
        match summary.state.as_str() {
            "paused" => {
                let code = campaign["delivery"]["pauseReason"]["code"].as_str();
                if code == Some("PAUSED_BY_USER") {
                    return Ok(Outcome::Paused("In pausa su Nightmail".to_owned()));
                }
                if spare_bounces(limits, 0) <= 0 {
                    return Ok(Outcome::Waiting(COOLING.to_owned()));
                }
                nightmail
                    .post(&format!("/v1/campaigns/{}/resume", lot.id), &json!({}))
                    .await?;
                return Ok(Outcome::Waiting("In invio".to_owned()));
            }
            "done" => {
                let expired = lot
                    .launched_at
                    .is_some_and(|at| now - at > SETTLE_MINUTES * 60);
                if !outcomes_in(&campaign) && !expired {
                    return Ok(Outcome::Waiting(SETTLING.to_owned()));
                }
                let id = lot.id.clone();
                store
                    .run(move |db| {
                        db.execute(
                            "UPDATE email_delivery_lots SET settled=1 WHERE lot_id=?1",
                            params![id],
                        )
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                    })
                    .await?;
            }
            "failed" => {
                return Ok(Outcome::Paused(
                    summary
                        .error
                        .unwrap_or_else(|| "Invio non riuscito".to_owned()),
                ));
            }
            "canceled" => {
                return Ok(Outcome::Paused("Annullata su Nightmail".to_owned()));
            }
            _ => {
                return Ok(Outcome::Waiting(
                    summary.waiting.unwrap_or_else(|| "In invio".to_owned()),
                ));
            }
        }
    }
    store.pull_suppressions(nightmail).await?;
    let id = delivery.id.clone();
    let pending = store
        .run(move |db| {
            prune_queue(db, &id)?;
            pending(db, &id, crate::email_verify::network_blocked())
        })
        .await?;
    let (ready, doubtful) = match next_step(
        pending.ready.len(),
        pending.doubtful.len(),
        pending.waiting,
        limits,
    ) {
        Step::Done => return Ok(Outcome::Done),
        Step::Wait(CHECKING) => {
            return Ok(Outcome::Waiting(format!(
                "{CHECKING}: {} da controllare",
                pending.waiting
            )));
        }
        Step::Wait(reason) => return Ok(Outcome::Waiting(reason.to_owned())),
        Step::Send { ready, doubtful } => (ready, doubtful),
    };
    let mut emails = spread(&pending.ready, ready);
    emails.extend(spread(&pending.doubtful, doubtful));
    let parent = nightmail
        .get(&format!("/v1/campaigns/{}", delivery.id))
        .await?;
    let lot_id = if parent["state"].as_str() == Some("draft") {
        delivery.id.clone()
    } else {
        nightmail
            .post("/v1/campaigns", &lot_draft(&parent, lots.len() + 1))
            .await?["id"]
            .as_str()
            .ok_or("Nightmail non ha restituito la campagna.")?
            .to_owned()
    };
    let (id, lot) = (delivery.id.clone(), lot_id.clone());
    store
        .run(move |db| reserve_lot(db, &id, &lot, &emails))
        .await?;
    launch_reserved(store, nightmail, delivery, &lot_id).await
}

async fn tick(app: &tauri::AppHandle) -> Result<(), String> {
    let store = Store::App(app.clone());
    let active = store
        .run(|db| Ok(deliveries(db)?.iter().any(|d| d.state == "active")))
        .await?;
    if !active {
        return Ok(());
    }
    let (nightmail, _) = client(app).await?;
    advance_all(&store, &nightmail).await
}

async fn advance_all(store: &Store, nightmail: &Nightmail) -> Result<(), String> {
    let _lock = LOCK.lock().await;
    for delivery in store.run(|db| deliveries(db)).await? {
        if delivery.state != "active" {
            continue;
        }
        let (state, note) = match advance(store, nightmail, &delivery).await {
            Ok(Outcome::Done) => ("done", None),
            Ok(Outcome::Waiting(note)) => ("active", Some(note)),
            Ok(Outcome::Paused(note)) => ("paused", Some(note)),
            Err(error) => ("active", Some(error)),
        };
        store
            .run(move |db| set_state(db, &delivery.id, state, note.as_deref()))
            .await?;
    }
    Ok(())
}

pub(crate) async fn watch_deliveries(app: tauri::AppHandle) {
    loop {
        let _ = tick(&app).await;
        tokio::time::sleep(TICK).await;
    }
}

pub(super) async fn control(
    app: &tauri::AppHandle,
    nightmail: &Nightmail,
    campaign_id: &str,
    action: &str,
) -> Result<bool, String> {
    control_in(&Store::App(app.clone()), nightmail, campaign_id, action).await
}

async fn control_in(
    store: &Store,
    nightmail: &Nightmail,
    campaign_id: &str,
    action: &str,
) -> Result<bool, String> {
    let _lock = LOCK.lock().await;
    let id = campaign_id.to_owned();
    let (found, lots) = store
        .run(move |db| {
            let found = deliveries(db)?.iter().any(|delivery| delivery.id == id);
            Ok((found, lots(db, &id)?))
        })
        .await?;
    if !found {
        return Ok(false);
    }
    let mut closed = None;
    if let Some(lot) = lots
        .last()
        .filter(|lot| lot.launched_at.is_some() && !lot.settled)
    {
        let path = format!("/v1/campaigns/{}", lot.id);
        let current = nightmail.get(&path).await?;
        let untouched = current["counts"]["total"].as_i64().unwrap_or_default() == 0;
        closed = match current["state"].as_str() {
            Some("failed" | "canceled") => Some((lot.id.clone(), untouched)),
            Some("done") => Some((lot.id.clone(), false)),
            _ => None,
        };
        let applies = match current["state"].as_str().unwrap_or_default() {
            "sending" | "preparing" | "scheduled" => action != "resume",
            "paused" => action != "pause",
            "failed" => action == "cancel",
            _ => false,
        };
        if applies {
            nightmail
                .post(&format!("{path}/{action}"), &json!({}))
                .await?;
        }
    }
    let (id, action) = (campaign_id.to_owned(), action.to_owned());
    store
        .run(move |db| match action.as_str() {
            "cancel" => cancel_local(db, &id),
            "pause" => set_state(db, &id, "paused", None),
            _ => {
                if let Some((lot, untouched)) = closed {
                    close_lot(db, &lot, untouched)?;
                }
                set_state(db, &id, "active", Some("In invio"))
            }
        })
        .await?;
    Ok(true)
}

pub(super) fn set_pace(
    db: &Connection,
    campaign_id: &str,
    per_day: Option<i64>,
    rate_share: Option<f64>,
) -> Result<bool, String> {
    ensure_tables(db)?;
    db.execute(
        "UPDATE email_deliveries SET per_day=coalesce(?2,per_day), rate_share=coalesce(?3,rate_share)
         WHERE campaign_id=?1 AND state<>'ready'",
        params![campaign_id, per_day, rate_share],
    )
    .map(|updated| updated > 0)
    .map_err(|error| error.to_string())
}

pub(super) fn lot_ids(db: &Connection, campaign_id: &str) -> Result<Vec<String>, String> {
    ensure_tables(db)?;
    Ok(lots(db, campaign_id)?
        .into_iter()
        .filter(|lot| lot.launched_at.is_some())
        .map(|lot| lot.id)
        .collect())
}

pub(super) struct Group {
    delivery: Delivery,
    lots: Vec<Lot>,
    pending: i64,
    sent_today: i64,
}

impl Group {
    pub(super) fn owns(&self, campaign_id: &str) -> bool {
        self.delivery.id == campaign_id || self.lots.iter().any(|lot| lot.id == campaign_id)
    }
}

pub(super) fn groups(db: &Connection) -> Result<Vec<Group>, String> {
    let since = chrono::Utc::now().timestamp() - DAY_SECONDS;
    deliveries(db)?
        .into_iter()
        .map(|delivery| {
            let pending = db
                .query_row(
                    "SELECT COUNT(*) FROM email_delivery_queue WHERE campaign_id=?1 AND lot_id IS NULL",
                    params![delivery.id],
                    |row| row.get(0),
                )
                .map_err(|error| error.to_string())?;
            Ok(Group {
                lots: lots(db, &delivery.id)?,
                sent_today: sent_since(db, Some(&delivery.id), since)?,
                pending,
                delivery,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct LotResult {
    state: String,
    counts: BTreeMap<String, i64>,
    stats: Option<CampaignStats>,
}

fn total_stats(results: &[LotResult]) -> Option<CampaignStats> {
    let all: Vec<&CampaignStats> = results.iter().filter_map(|r| r.stats.as_ref()).collect();
    if all.is_empty() {
        return None;
    }
    let sum = |pick: fn(&CampaignStats) -> i64| all.iter().map(|stats| pick(stats)).sum::<i64>();
    let rate = |part: i64, whole: i64| (whole > 0).then_some(part as f64 / whole as f64);
    let (accepted, delivered) = (sum(|s| s.accepted), sum(|s| s.delivered));
    let (bounced, complained) = (sum(|s| s.bounced), sum(|s| s.complained));
    let (opened, clicked) = (sum(|s| s.opened), sum(|s| s.clicked));
    Some(CampaignStats {
        accepted,
        delivered,
        bounced,
        complained,
        opened,
        clicked,
        tracking: all.iter().any(|stats| stats.tracking),
        delivery_rate: rate(delivered, accepted),
        bounce_rate: rate(bounced, accepted),
        complaint_rate: rate(complained, accepted),
        open_rate: rate(opened, delivered),
        click_rate: rate(clicked, delivered),
    })
}

pub(super) fn merge(
    summaries: Vec<CampaignSummary>,
    groups: &[Group],
) -> (Vec<CampaignSummary>, Vec<(String, String)>) {
    let mut saved = Vec::new();
    let mut results: std::collections::HashMap<String, LotResult> = groups
        .iter()
        .flat_map(|group| &group.lots)
        .filter_map(|lot| {
            Some((
                lot.id.clone(),
                serde_json::from_str(lot.summary.as_deref()?).ok()?,
            ))
        })
        .collect();
    for summary in &summaries {
        let launched = groups.iter().any(|group| {
            group
                .lots
                .iter()
                .any(|lot| lot.id == summary.id && lot.launched_at.is_some())
        });
        if !launched {
            continue;
        }
        let known = results.remove(&summary.id).unwrap_or_default();
        let result = LotResult {
            state: summary.state.clone(),
            counts: summary.counts.clone(),
            stats: summary.stats.clone().or(known.stats),
        };
        if let Ok(text) = serde_json::to_string(&result) {
            saved.push((summary.id.clone(), text));
        }
        results.insert(summary.id.clone(), result);
    }
    let merged = summaries
        .into_iter()
        .filter_map(|mut summary| {
            let Some(group) = groups.iter().find(|group| group.owns(&summary.id)) else {
                return Some(summary);
            };
            if group.delivery.id != summary.id {
                return None;
            }
            let launched: Vec<&Lot> = group
                .lots
                .iter()
                .filter(|lot| lot.launched_at.is_some())
                .collect();
            let lots: Vec<LotResult> = launched
                .iter()
                .filter_map(|lot| results.get(&lot.id).cloned())
                .collect();
            summary.counts = BTreeMap::new();
            for (status, count) in lots.iter().flat_map(|lot| &lot.counts) {
                *summary.counts.entry(status.clone()).or_default() += count;
            }
            summary.stats = total_stats(&lots);
            let sent: i64 = launched.iter().map(|lot| lot.size).sum();
            summary.recipients = Some(sent + group.pending);
            summary.state = match group.delivery.state.as_str() {
                "active" if launched.is_empty() => "preparing",
                "active" => "sending",
                other => other,
            }
            .to_owned();
            summary.finish_at = None;
            summary.error = None;
            summary.waiting = None;
            summary.pause_reason = None;
            match summary.state.as_str() {
                "paused" => summary.pause_reason = group.delivery.note.clone(),
                "sending" | "preparing" => summary.waiting = group.delivery.note.clone(),
                _ => {}
            }
            summary.pacing = group.delivery.per_day.map(|per_day| CampaignPacingInfo {
                per_day: Some(per_day),
                rate_share: Some(group.delivery.rate_share),
                window_expanded: group.sent_today,
                ..CampaignPacingInfo::default()
            });
            Some(summary)
        })
        .collect();
    (merged, saved)
}

pub(super) fn save_results(db: &Connection, saved: &[(String, String)]) -> Result<(), String> {
    for (lot_id, summary) in saved {
        db.execute(
            "UPDATE email_delivery_lots SET summary=?2 WHERE lot_id=?1 AND summary IS NOT ?2",
            params![lot_id, summary],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(super) fn needs_stats(groups: &[Group], campaign_id: &str) -> bool {
    let recent = chrono::Utc::now().timestamp() - 3 * DAY_SECONDS;
    groups
        .iter()
        .flat_map(|group| &group.lots)
        .find(|lot| lot.id == campaign_id)
        .is_none_or(|lot| lot.summary.is_none() || lot.launched_at.is_some_and(|at| at > recent))
}

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod tests;
