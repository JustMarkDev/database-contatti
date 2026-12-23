use super::*;
use crate::{contacts::*, discovery::LeadFilters, schema::*};
use rusqlite::{Connection, params};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const REGIONS: [(&str, &str, &str); 8] = [
    ("Lombardia", "MI", "Milano"),
    ("Lazio", "RM", "Roma"),
    ("Piemonte", "TO", "Torino"),
    ("Veneto", "VE", "Venezia"),
    ("Campania", "NA", "Napoli"),
    ("Sicilia", "PA", "Palermo"),
    ("Toscana", "FI", "Firenze"),
    ("Emilia-Romagna", "BO", "Bologna"),
];

fn statement_profile() -> &'static Mutex<HashMap<String, (u32, Duration)>> {
    static PROFILE: OnceLock<Mutex<HashMap<String, (u32, Duration)>>> = OnceLock::new();
    PROFILE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn install_profiler(db: &mut Connection) {
    if std::env::var("DBC_SCALE_NO_PROFILE").is_ok() {
        return;
    }
    db.trace_v2(
        rusqlite::trace::TraceEventCodes::SQLITE_TRACE_PROFILE,
        Some(|event: rusqlite::trace::TraceEvent<'_>| {
            if let rusqlite::trace::TraceEvent::Profile(statement, elapsed) = event {
                let sql = statement
                    .sql()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let key = sql.chars().take(150).collect::<String>();
                let mut profile = statement_profile().lock().unwrap();
                let entry = profile.entry(key).or_default();
                entry.0 += 1;
                entry.1 += elapsed;
            }
        }),
    )
    .unwrap();
}

fn report_profile(label: &str) {
    let mut profile = statement_profile().lock().unwrap();
    let mut rows = profile.drain().collect::<Vec<_>>();
    rows.sort_by_key(|row| std::cmp::Reverse(row.1.1));
    for (sql, (count, elapsed)) in rows.into_iter().take(40) {
        if elapsed.as_millis() < 5 {
            continue;
        }
        println!(
            "[scale][profile] op={label} total_ms={} calls={count} sql={sql}",
            elapsed.as_millis()
        );
    }
}

fn open_scale_database(path: &str) -> Connection {
    let mut db = Connection::open(path).unwrap();
    crate::database::configure_connection(&mut db, true).unwrap();
    if let Ok(pragmas) = std::env::var("DBC_SCALE_PRAGMAS") {
        db.execute_batch(&pragmas).unwrap();
    }
    db
}

fn time_once<T>(label: &str, work: impl FnOnce() -> T) -> T {
    statement_profile().lock().unwrap().clear();
    let started = Instant::now();
    let value = work();
    println!(
        "[scale] op={label} ms={:.1}",
        started.elapsed().as_secs_f64() * 1000.0
    );
    report_profile(label);
    value
}

fn time_repeated(label: &str, mut work: impl FnMut()) {
    let mut samples = Vec::new();
    for run in 0..3 {
        statement_profile().lock().unwrap().clear();
        let started = Instant::now();
        work();
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
        if run == 0 {
            report_profile(label);
        }
    }
    let mut sorted = samples.clone();
    sorted.sort_by(f64::total_cmp);
    println!(
        "[scale] op={label} median_ms={:.1} min_ms={:.1} max_ms={:.1}",
        sorted[1], sorted[0], sorted[2]
    );
}

fn env_usize(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn taxonomy_pairs() -> Vec<(&'static str, &'static str)> {
    TAXONOMY
        .iter()
        .flat_map(|(category, subcategories)| {
            subcategories
                .iter()
                .map(move |subcategory| (*category, *subcategory))
        })
        .collect()
}

#[test]
#[ignore = "builds a synthetic database at DBC_SCALE_BUILD; run explicitly"]
fn app_performance_build_scale_database() {
    let path = std::env::var("DBC_SCALE_BUILD").expect("DBC_SCALE_BUILD");
    let count = env_usize("DBC_SCALE_CONTACTS", 1_000_000);
    let _ = std::fs::remove_file(&path);
    let mut db = open_scale_database(&path);
    migrate_database(&mut db, Some(std::path::Path::new(&path)), false).unwrap();
    let pairs = taxonomy_pairs();
    let now = "2026-12-01T00:00:00Z";
    let started = Instant::now();
    suspend_contact_triggers(&db).unwrap();
    let tx = db.transaction().unwrap();
    tx.execute(
        "INSERT INTO import_attempts(id,status,parser_version,started_at,completed_at,report_json)
         VALUES ('scale-attempt','completed','parser-v2',?1,?1,'{}')",
        params![now],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO imports(id,file_name,relative_path,file_hash,status,parsed_rows,contacts_found,
            imported_at,import_attempt_id,content_sha256,hash_algorithm,error_count,report_json)
         VALUES ('scale-import','scale.csv','scale.csv','hash','completed',?1,?1,?2,
            'scale-attempt','hash','sha256',0,'{}')",
        params![count as i64, now],
    )
    .unwrap();
    {
        let mut contact = tx
            .prepare(
                "INSERT INTO contacts(
                    id,email,email_local_part,email_domain,email_tld,status,validation_notes,
                    source_file,category,subcategory,contact_kind,paese,comune,provincia,regione,
                    website,source_url,classification_method,classification_confidence,
                    classification_evidence,needs_review,raw_email,email_comparison_key,
                    normalization_method,organization_name,denomination,person_name,role,
                    department,address,postal_code,official_code,routing_status,mailbox_status,
                    suppression_status,first_seen_at,last_seen_at,source_occurrence_count,
                    independent_source_count,is_role_mailbox,is_pec,is_disposable,
                    is_placeholder,is_typo_suspected,classification_state,is_exportable
                 ) VALUES (?1,?2,?3,?4,'.it','valid','[]','scale.csv',?5,?6,'istituzionale',
                    'Italia',?7,?8,?9,?10,?10,'ai',0.92,'[\"source:scale\"]',0,?2,?2,'canonical',
                    ?11,?11,?12,'Responsabile','Segreteria',?13,'20100',?14,'routing_ok',
                    'unknown','active',?15,?15,2,2,0,?16,0,0,0,'classified',1)",
            )
            .unwrap();
        let mut source_row = tx
            .prepare(
                "INSERT INTO source_rows(id,import_id,source_sheet,row_number,raw_context,
                    parse_status,candidate_count,created_at)
                 VALUES (?1,'scale-import','',?2,?3,'parsed',2,?4)",
            )
            .unwrap();
        let mut candidate = tx
            .prepare(
                "INSERT INTO email_candidates(id,source_row_id,raw_email,canonical_email,
                    comparison_key,normalization_method,extraction_method,contact_id,status,
                    syntax_status,routing_status,mailbox_status,candidate_status,
                    current_disposition,quality_score,score_factors_json,occurrence_index,
                    first_seen_at,last_seen_at,category,subcategory,outreach_eligible)
                 VALUES (?1,?2,?3,?3,?3,'canonical','parser',?4,'linked','syntax_ok',
                    'routing_ok','unknown','linked','linked',0.9,'{}',?5,?6,?6,?7,?8,1)",
            )
            .unwrap();
        let mut disposition = tx
            .prepare(
                "INSERT INTO candidate_dispositions(id,candidate_id,disposition,reason_code,
                    details_json,is_current,created_at)
                 VALUES (?1,?1,'linked','routing_ok','{}',1,?2)",
            )
            .unwrap();
        let mut source = tx
            .prepare(
                "INSERT INTO contact_sources(id,contact_id,import_id,source_file,source_sheet,
                    source_row,raw_context,source_url,source_row_id)
                 VALUES (?1,?2,'scale-import','scale.csv','',?3,?4,?5,?6)",
            )
            .unwrap();
        let mut claim = tx
            .prepare(
                "INSERT INTO classification_claims(id,candidate_id,contact_id,source_row_id,
                    category,subcategory,confidence,method,source_authority,evidence_json,created_at)
                 VALUES (?1,?2,?3,?4,?5,?6,0.92,'ai','import','[]',?7)",
            )
            .unwrap();
        for index in 0..count {
            let (category, subcategory) = pairs[index % pairs.len()];
            let (regione, provincia, comune) = REGIONS[index % REGIONS.len()];
            let domain = format!("ente{}", index / 3);
            let local = format!("ufficio{index}");
            let email = format!("{local}@{domain}.it");
            let id = format!("c{index}");
            let website = format!("https://www.{domain}.it/contatti");
            contact
                .execute(params![
                    id,
                    email,
                    local,
                    domain,
                    category,
                    subcategory,
                    comune,
                    provincia,
                    regione,
                    website,
                    format!("{category} {comune} {index}"),
                    format!("Mario Rossi {index}"),
                    format!("Via Roma {index}"),
                    format!("CF{index:011}"),
                    now,
                    i64::from(index % 7 == 0),
                ])
                .unwrap();
            for occurrence in 0..2 {
                let row_id = format!("scale-import::{}", index * 2 + occurrence);
                let candidate_id = format!("k{index}-{occurrence}");
                source_row
                    .execute(params![
                        row_id,
                        (index * 2 + occurrence + 1) as i64,
                        format!("{email};{category};{comune}"),
                        now
                    ])
                    .unwrap();
                candidate
                    .execute(params![
                        candidate_id,
                        row_id,
                        email,
                        id,
                        occurrence as i64,
                        now,
                        category,
                        subcategory
                    ])
                    .unwrap();
                disposition.execute(params![candidate_id, now]).unwrap();
                source
                    .execute(params![
                        format!("s{index}-{occurrence}"),
                        id,
                        (index * 2 + occurrence + 1) as i64,
                        format!("{email};{category};{comune}"),
                        website,
                        row_id
                    ])
                    .unwrap();
                claim
                    .execute(params![
                        format!("cl{index}-{occurrence}"),
                        candidate_id,
                        id,
                        row_id,
                        category,
                        subcategory,
                        now
                    ])
                    .unwrap();
            }
        }
    }
    resume_contact_triggers(&tx).unwrap();
    tx.commit().unwrap();
    db.execute_batch("ANALYZE; PRAGMA wal_checkpoint(TRUNCATE);")
        .unwrap();
    println!(
        "[scale] built contacts={count} ms={:.0}",
        started.elapsed().as_secs_f64() * 1000.0
    );
}

fn scatter_mix(value: u64) -> u64 {
    let mut z = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn scatter_id(kind: u64, index: usize, variant: usize) -> String {
    let seed = (kind << 56) ^ ((variant as u64) << 40) ^ index as u64;
    format!(
        "{:016x}{:016x}",
        scatter_mix(seed),
        scatter_mix(seed ^ 0xA5A5_A5A5)
    )
}

fn scatter_order(count: usize, pass: usize) -> impl Iterator<Item = usize> {
    let step = [
        1_000_003usize,
        999_983,
        1_000_033,
        998_651,
        1_000_037,
        997_369,
        1_000_039,
        996_323,
    ][pass % 8];
    let offset = scatter_mix(pass as u64) as usize % count.max(1);
    (0..count).map(move |position| (position.wrapping_mul(step).wrapping_add(offset)) % count)
}

#[test]
#[ignore = "builds a worst-case database at DBC_SCALE_BUILD; run explicitly"]
fn app_performance_build_worst_database() {
    let path = std::env::var("DBC_SCALE_BUILD").expect("DBC_SCALE_BUILD");
    let count = env_usize("DBC_SCALE_CONTACTS", 1_000_000);
    let occurrences = env_usize("DBC_SCALE_OCCURRENCES", 5);
    let runs = env_usize("DBC_SCALE_RUNS", 3);
    let _ = std::fs::remove_file(&path);
    let mut db = open_scale_database(&path);
    migrate_database(&mut db, Some(std::path::Path::new(&path)), false).unwrap();
    let pairs = taxonomy_pairs();
    let now = "2026-12-01T00:00:00Z";
    let started = Instant::now();
    let contact_id = |index: usize| scatter_id(1, index, 0);
    let email_of = |index: usize| format!("ufficio{index}@ente{}.it", index / 3);
    suspend_contact_triggers(&db).unwrap();
    {
        let tx = db.transaction().unwrap();
        tx.execute(
            "INSERT INTO import_attempts(id,status,parser_version,started_at,completed_at,report_json)
             VALUES ('scale-attempt','completed','parser-v2',?1,?1,'{}')",
            params![now],
        )
        .unwrap();
        let mut contact = tx
            .prepare(
                "INSERT INTO contacts(
                    id,email,email_local_part,email_domain,email_tld,status,validation_notes,
                    source_file,category,subcategory,contact_kind,paese,comune,provincia,regione,
                    website,source_url,classification_method,classification_confidence,
                    classification_evidence,needs_review,raw_email,email_comparison_key,
                    normalization_method,organization_name,denomination,person_name,role,
                    department,address,postal_code,official_code,routing_status,mailbox_status,
                    suppression_status,first_seen_at,last_seen_at,source_occurrence_count,
                    independent_source_count,is_role_mailbox,is_pec,is_disposable,
                    is_placeholder,is_typo_suspected,classification_state,is_exportable
                 ) VALUES (?1,?2,?3,?4,'.it','valid','[]',?17,?5,?6,'istituzionale',
                    'Italia',?7,?8,?9,?10,?10,'ai',0.92,'[\"source:scale\"]',0,?2,?2,'canonical',
                    ?11,?11,?12,'Responsabile','Segreteria',?13,'20100',?14,'routing_ok',
                    'unknown','active',?15,?15,?18,?18,0,?16,0,0,0,'classified',1)",
            )
            .unwrap();
        for index in scatter_order(count, 99) {
            let (category, subcategory) = pairs[index % pairs.len()];
            let (regione, provincia, comune) = REGIONS[index % REGIONS.len()];
            let domain = format!("ente{}", index / 3);
            let website = format!("https://www.{domain}.it/contatti");
            contact
                .execute(params![
                    contact_id(index),
                    email_of(index),
                    format!("ufficio{index}"),
                    domain,
                    category,
                    subcategory,
                    comune,
                    provincia,
                    regione,
                    website,
                    format!("{category} {comune} {index}"),
                    format!("Mario Rossi {index}"),
                    format!("Via Roma {index}"),
                    format!("CF{index:011}"),
                    now,
                    i64::from(index % 7 == 0),
                    format!("catalogo-{}.csv", index % 40),
                    occurrences as i64,
                ])
                .unwrap();
        }
        drop(contact);
        tx.commit().unwrap();
    }
    println!(
        "[scale] contacts done ms={:.0}",
        started.elapsed().as_secs_f64() * 1000.0
    );
    for pass in 0..occurrences {
        let tx = db.transaction().unwrap();
        let import_id = format!("scale-import-{pass}");
        tx.execute(
            "INSERT INTO imports(id,file_name,relative_path,file_hash,status,parsed_rows,contacts_found,
                imported_at,import_attempt_id,content_sha256,hash_algorithm,error_count,report_json)
             VALUES (?1,?2,?2,?1,'completed',?3,?3,?4,'scale-attempt',?1,'sha256',0,'{}')",
            params![import_id, format!("catalogo-{pass}.csv"), count as i64, now],
        )
        .unwrap();
        {
            let mut source_row = tx
                .prepare(
                    "INSERT INTO source_rows(id,import_id,source_sheet,row_number,raw_context,
                        parse_status,candidate_count,created_at)
                     VALUES (?1,?2,'',?3,?4,'parsed',1,?5)",
                )
                .unwrap();
            let mut candidate = tx
                .prepare(
                    "INSERT INTO email_candidates(id,source_row_id,raw_email,canonical_email,
                        comparison_key,normalization_method,extraction_method,contact_id,status,
                        syntax_status,routing_status,mailbox_status,candidate_status,
                        current_disposition,quality_score,score_factors_json,occurrence_index,
                        first_seen_at,last_seen_at,category,subcategory,outreach_eligible)
                     VALUES (?1,?2,?3,?3,?3,'canonical','parser',?4,'linked','syntax_ok',
                        'routing_ok','unknown','linked','linked',0.9,'{}',0,?5,?5,?6,?7,1)",
                )
                .unwrap();
            let mut disposition = tx
                .prepare(
                    "INSERT INTO candidate_dispositions(id,candidate_id,disposition,reason_code,
                        details_json,is_current,created_at)
                     VALUES (?1,?2,'linked','routing_ok','{}',1,?3)",
                )
                .unwrap();
            let mut source = tx
                .prepare(
                    "INSERT INTO contact_sources(id,contact_id,import_id,source_file,source_sheet,
                        source_row,raw_context,source_url,source_row_id)
                     VALUES (?1,?2,?3,?4,'',?5,?6,?7,?8)",
                )
                .unwrap();
            let mut claim = tx
                .prepare(
                    "INSERT INTO classification_claims(id,candidate_id,contact_id,source_row_id,
                        category,subcategory,confidence,method,source_authority,evidence_json,created_at)
                     VALUES (?1,?2,?3,?4,?5,?6,0.92,'ai','import','[]',?7)",
                )
                .unwrap();
            for (row_number, index) in scatter_order(count, pass).enumerate() {
                let (category, subcategory) = pairs[index % pairs.len()];
                let (regione, provincia, comune) = REGIONS[index % REGIONS.len()];
                let email = email_of(index);
                let row_id = scatter_id(2, index, pass);
                let candidate_id = scatter_id(3, index, pass);
                let raw = format!(
                    "{{\"email\":\"{email}\",\"denominazione\":\"{category} {comune} {index}\",\"tipologia\":\"{subcategory}\",\"regione\":\"{regione}\",\"provincia\":\"{provincia}\",\"indirizzo\":\"Via Roma {index}\"}}"
                );
                let contact = contact_id(index);
                source_row
                    .execute(params![
                        row_id,
                        import_id,
                        (row_number + 1) as i64,
                        raw,
                        now
                    ])
                    .unwrap();
                candidate
                    .execute(params![
                        candidate_id,
                        row_id,
                        email,
                        contact,
                        now,
                        category,
                        subcategory
                    ])
                    .unwrap();
                disposition
                    .execute(params![scatter_id(4, index, pass), candidate_id, now])
                    .unwrap();
                source
                    .execute(params![
                        scatter_id(5, index, pass),
                        contact,
                        import_id,
                        format!("catalogo-{pass}.csv"),
                        (row_number + 1) as i64,
                        raw,
                        format!("https://www.ente{}.it/contatti", index / 3),
                        row_id
                    ])
                    .unwrap();
                claim
                    .execute(params![
                        scatter_id(6, index, pass),
                        candidate_id,
                        contact,
                        row_id,
                        category,
                        subcategory,
                        now
                    ])
                    .unwrap();
            }
        }
        tx.commit().unwrap();
        println!(
            "[scale] pass {pass} done ms={:.0}",
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
    build_worst_history(&mut db, count, runs, now, &started);
    let tx = db.transaction().unwrap();
    resume_contact_triggers(&tx).unwrap();
    tx.commit().unwrap();
    db.execute_batch("ANALYZE; PRAGMA wal_checkpoint(TRUNCATE);")
        .unwrap();
    println!(
        "[scale] built worst contacts={count} occurrences={occurrences} runs={runs} ms={:.0}",
        started.elapsed().as_secs_f64() * 1000.0
    );
}

fn build_worst_history(
    db: &mut Connection,
    count: usize,
    runs: usize,
    now: &str,
    started: &Instant,
) {
    let contact_id = |index: usize| scatter_id(1, index, 0);
    for run in 0..runs {
        let tx = db.transaction().unwrap();
        let run_id = format!("scale-run-{run}");
        let status = ["cancelled", "failed", "completed"][run % 3];
        tx.execute(
            "INSERT INTO ai_classification_runs(id,model,profile,prompt_version,status,total,started_at,finished_at)
             VALUES (?1,'scale','scale','taxonomy-v9-batch',?2,?3,?4,?4)",
            params![run_id, status, count as i64, now],
        )
        .unwrap();
        {
            let mut candidate = tx
                .prepare(
                    "INSERT INTO ai_run_candidates(run_id,contact_id,ordinal,status,processed_at)
                     VALUES (?1,?2,?3,?4,?5)",
                )
                .unwrap();
            let mut change = tx
                .prepare(
                    "INSERT INTO ai_field_changes(id,run_id,contact_id,field_name,old_value,new_value,
                        change_kind,status,confidence,evidence,created_at)
                     VALUES (?1,?2,?3,?4,NULL,?5,'aggiunto','applied',1.0,
                        '[\"Passo deterministico · Dominio comunale risolto esattamente\"]',?6)",
                )
                .unwrap();
            let mut snapshot = tx
                .prepare(
                    "INSERT INTO quality_score_snapshots(id,contact_id,score_version,routing_confidence,
                        source_confidence,freshness_score,factors_json,created_at)
                     VALUES (?1,?2,'v1',0.9,0.3,0.25,'{}',?3)",
                )
                .unwrap();
            let mut component = tx
                .prepare(
                    "INSERT INTO quality_score_components(snapshot_id,component,value,evidence_json)
                     VALUES (?1,?2,0.5,'{\"reason\":\"legacy source date unavailable\"}')",
                )
                .unwrap();
            for (ordinal, index) in scatter_order(count, 10 + run).enumerate() {
                let contact = contact_id(index);
                let state = match (status, ordinal * 10 / count.max(1)) {
                    ("completed", _) => "processed",
                    (_, 0..=2) => "processed",
                    (_, 3..=5) => "skipped",
                    _ => "pending",
                };
                candidate
                    .execute(params![run_id, contact, ordinal as i64, state, now])
                    .unwrap();
                if state == "processed" {
                    for field in ["comune", "provincia"] {
                        change
                            .execute(params![
                                scatter_id(7, index, run * 2 + usize::from(field == "comune")),
                                run_id,
                                contact,
                                field,
                                REGIONS[index % REGIONS.len()].2,
                                now
                            ])
                            .unwrap();
                    }
                }
                if run == 0 {
                    let snapshot_id = scatter_id(8, index, 0);
                    snapshot
                        .execute(params![snapshot_id, contact, now])
                        .unwrap();
                    for name in [
                        "routing",
                        "source",
                        "freshness",
                        "mailbox",
                        "entity",
                        "usefulness",
                    ] {
                        component.execute(params![snapshot_id, name]).unwrap();
                    }
                }
            }
        }
        tx.commit().unwrap();
        println!(
            "[scale] run {run} done ms={:.0}",
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
}

#[test]
#[ignore = "finishes an interrupted worst-case database at DBC_SCALE_BUILD; run explicitly"]
fn app_performance_finish_worst_database() {
    let path = std::env::var("DBC_SCALE_BUILD").expect("DBC_SCALE_BUILD");
    let count = env_usize("DBC_SCALE_CONTACTS", 1_000_000);
    let runs = env_usize("DBC_SCALE_RUNS", 3);
    let mut db = open_scale_database(&path);
    let started = Instant::now();
    build_worst_history(&mut db, count, runs, "2026-12-01T00:00:00Z", &started);
    let tx = db.transaction().unwrap();
    resume_contact_triggers(&tx).unwrap();
    tx.commit().unwrap();
    db.execute_batch("ANALYZE; PRAGMA wal_checkpoint(TRUNCATE);")
        .unwrap();
    println!(
        "[scale] finished worst ms={:.0}",
        started.elapsed().as_secs_f64() * 1000.0
    );
}

fn seed_leads(db: &Connection, count: usize) -> String {
    let run_id = crate::discovery::create_run(
        db,
        &crate::discovery::RunRecord {
            kind: "web",
            query_text: "scala",
            source_id: Some("indicepa"),
            seed_count: 0,
            now: "2026-12-01T00:00:00Z",
        },
        "completed",
    )
    .unwrap();
    let existing = {
        let mut statement = db
            .prepare(
                "SELECT email_comparison_key FROM contacts
                 WHERE email_comparison_key IS NOT NULL AND rowid % 7 = 3 LIMIT ?1",
            )
            .unwrap();
        statement
            .query_map(params![(count / 2) as i64], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    let tx = db.unchecked_transaction().unwrap();
    {
        let mut insert = tx
            .prepare(
                "INSERT INTO search_leads(id,run_id,email,email_comparison_key,source_url,
                    retrieved_at,is_pec,person_name,role,category,subcategory,organization,
                    comune,provincia,regione,website,official_code,department,address,
                    postal_code,paese,method)
                 VALUES (?1,?2,?3,?3,'https://lead.example.it',?4,0,'Anna Bianchi','Dirigente',
                    'Istruzione','Infanzia',?5,'Bergamo','BG','Lombardia',
                    'https://lead.example.it',?6,'Segreteria','Via Milano 1','24100','Italia','web')",
            )
            .unwrap();
        for index in 0..count {
            let email = existing
                .get(index)
                .cloned()
                .unwrap_or_else(|| format!("nuovo-lead{index}@scuola{}.it", index / 2));
            insert
                .execute(params![
                    format!("lead-{index}"),
                    run_id,
                    email,
                    "2026-12-01T00:00:00Z",
                    format!("Scuola {index}"),
                    format!("LEAD{index}")
                ])
                .unwrap();
        }
    }
    tx.commit().unwrap();
    run_id
}

fn blacklist_file(db: &Connection, count: usize) -> ImportFile {
    let existing = {
        let mut statement = db
            .prepare("SELECT email FROM contacts WHERE rowid % 5 = 1 LIMIT ?1")
            .unwrap();
        statement
            .query_map(params![(count * 3 / 10) as i64], |row| {
                row.get::<_, String>(0)
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    let mut text = String::from("email\n");
    for index in 0..count {
        match existing.get(index) {
            Some(email) => text.push_str(email),
            None => text.push_str(&format!("bloccato{index}@spam{}.it", index % 997)),
        }
        text.push('\n');
    }
    ImportFile {
        path: None,
        name: format!("blacklist-{count}.csv"),
        relative_path: format!("blacklist-{count}-{}.csv", uuid::Uuid::new_v4()),
        bytes: text.into_bytes(),
    }
}

#[test]
#[ignore = "needs DBC_SCALE_DB pointing at a disposable database copy"]
fn app_performance_scale_operations() {
    let path = std::env::var("DBC_SCALE_DB").expect("DBC_SCALE_DB");
    let blacklist_count = env_usize("DBC_SCALE_BLACKLIST", 100_000);
    let lead_count = env_usize("DBC_SCALE_LEADS", 20_000);
    let import_count = env_usize("DBC_SCALE_IMPORT", 20_000);
    let mut db = open_scale_database(&path);
    if std::env::var("DBC_SCALE_ONLY_IMPORT").is_ok() {
        install_profiler(&mut db);
        import_benchmark(&mut db, import_count);
        return;
    }
    time_once("startup_migrate", || {
        migrate_database(&mut db, Some(std::path::Path::new(&path)), false).unwrap()
    });
    install_profiler(&mut db);
    let contacts: i64 = db
        .query_row("SELECT COUNT(*) FROM contacts", [], |row| row.get(0))
        .unwrap();
    let candidates: i64 = db
        .query_row("SELECT COUNT(*) FROM email_candidates", [], |row| {
            row.get(0)
        })
        .unwrap();
    println!("[scale] dataset contacts={contacts} candidates={candidates}");

    time_once("startup_score_refresh", || {
        crate::schema::refresh_scores_if_due(&db, i64::MAX / 2).unwrap()
    });

    time_repeated("dashboard_default", || {
        let filtered = load_contacts(&db, &ListFilters::default(), 100, 0).unwrap();
        assert!(!filtered.contacts.is_empty());
        db.query_row(
            "SELECT COUNT(*) FROM contacts WHERE status='valid' AND coalesce(suppression_status,'active')='active'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap();
        crate::imports::load_filter_options(&db).unwrap();
        count_classification_reviews(&db, "pending").unwrap();
        crate::blacklist::load_blacklist_stats(&db).unwrap();
    });
    time_repeated("list_page_with_total", || {
        load_contacts(&db, &ListFilters::default(), 100, 0).unwrap();
    });
    time_repeated("list_scroll_offset_100k", || {
        load_contacts_page(&db, &ListFilters::default(), 100, 100_000, false).unwrap();
    });
    for column in ["comune", "organization", "score"] {
        time_repeated(&format!("list_sort_{column}_desc"), || {
            let filters = ListFilters {
                sort: Some(ListSort {
                    column: column.to_owned(),
                    direction: "desc".to_owned(),
                }),
                ..ListFilters::default()
            };
            load_contacts(&db, &filters, 100, 0).unwrap();
        });
    }
    time_repeated("list_filter_category_regione", || {
        let filters = ListFilters {
            category: FieldFilter {
                include: vec!["Istruzione".to_owned()],
                exclude: Vec::new(),
            },
            regione: FieldFilter {
                include: vec!["Lombardia".to_owned()],
                exclude: Vec::new(),
            },
            ..ListFilters::default()
        };
        load_contacts(&db, &filters, 100, 0).unwrap();
    });
    time_repeated("search_text_milano", || {
        let filters = ListFilters {
            query: "milano".to_owned(),
            ..ListFilters::default()
        };
        load_contacts(&db, &filters, 100, 0).unwrap();
    });
    time_repeated("facets", || {
        crate::imports::load_filter_options(&db).unwrap();
    });
    time_repeated("export_page_reviews", || {
        count_classification_reviews(&db, "pending").unwrap();
    });

    let file = blacklist_file(&db, blacklist_count);
    let report = time_once(&format!("blacklist_import_{blacklist_count}"), || {
        crate::blacklist::import_blacklist_files_transaction(&mut db, vec![file], false).unwrap()
    });
    println!(
        "[scale] blacklist inserted={} duplicates={} removed_contacts={}",
        report.inserted, report.duplicates, report.removed_contacts
    );
    time_repeated("blacklist_list_page", || {
        crate::blacklist::load_blacklist_page(&db, "", 100, 0).unwrap();
    });
    time_repeated("blacklist_search", || {
        crate::blacklist::load_blacklist_page(&db, "spam12", 100, 0).unwrap();
    });
    time_repeated("dashboard_after_blacklist", || {
        load_contacts(&db, &ListFilters::default(), 100, 0).unwrap();
        crate::imports::load_filter_options(&db).unwrap();
    });

    let victim: String = db
        .query_row(
            "SELECT email FROM contacts WHERE is_exportable=1 ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    time_once("blacklist_add_single", || {
        let tx = db.transaction().unwrap();
        tx.execute(
            "INSERT OR IGNORE INTO blacklist(normalized_email,source_file,imported_at)
             VALUES (?1,'manual','2026-12-01T00:00:00Z')",
            params![victim.to_lowercase()],
        )
        .unwrap();
        crate::blacklist::suppress_blacklisted_email(
            &tx,
            &victim.to_lowercase(),
            "manual",
            "2026-12-01T00:00:00Z",
        )
        .unwrap();
        tx.commit().unwrap();
    });

    let doomed: String = db
        .query_row(
            "SELECT id FROM contacts WHERE is_exportable=1 ORDER BY rowid LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    time_once("delete_single_contact", || {
        let tx = db.transaction().unwrap();
        tx.execute(
            "UPDATE email_candidates SET contact_id=NULL WHERE contact_id=?1",
            params![doomed],
        )
        .unwrap();
        tx.execute("DELETE FROM contacts WHERE id=?1", params![doomed])
            .unwrap();
        tx.commit().unwrap();
    });

    let run_id = time_once(&format!("leads_seed_{lead_count}"), || {
        seed_leads(&db, lead_count)
    });
    let run_filter = LeadFilters {
        run: FieldFilter {
            include: vec![run_id.clone()],
            exclude: Vec::new(),
        },
        ..LeadFilters::default()
    };
    time_repeated("leads_list_page", || {
        crate::discovery::list_sandbox_leads(&db, &LeadFilters::default(), 100, 0).unwrap();
    });
    time_repeated("leads_filter_options", || {
        crate::discovery::lead_filter_options(&db, &[]).unwrap();
    });
    let promoted = time_once(&format!("leads_promote_{lead_count}"), || {
        crate::discovery::promote_leads_inner(&db, &run_filter).unwrap()
    });
    println!(
        "[scale] promoted added={} updated={} skipped_blacklist={}",
        promoted.added, promoted.updated, promoted.skipped_blacklist
    );

    import_benchmark(&mut db, import_count);
    time_once("import_prep_backfill_query", || {
        let mut statement = db
            .prepare(
                "SELECT DISTINCT sr.import_id
                 FROM email_candidates ec
                 CROSS JOIN source_rows sr ON sr.id=ec.source_row_id
                 WHERE ec.routing_status<>'routing_ok' AND NOT EXISTS (
                     SELECT 1 FROM verification_events ve
                     WHERE ve.candidate_id=ec.id AND ve.method='suppression'
                 )",
            )
            .unwrap();
        statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .count()
    });
}

#[test]
#[ignore = "needs DBC_SCALE_DB pointing at a disposable database copy"]
fn app_performance_schema_drift() {
    let path = std::env::var("DBC_SCALE_DB").expect("DBC_SCALE_DB");
    let fresh_path = format!("{path}.fresh");
    let _ = std::fs::remove_file(&fresh_path);
    let mut fresh = open_scale_database(&fresh_path);
    migrate_database(&mut fresh, Some(std::path::Path::new(&fresh_path)), false).unwrap();
    let mut aged = open_scale_database(&path);
    migrate_database(&mut aged, Some(std::path::Path::new(&path)), false).unwrap();
    let objects = |db: &Connection| {
        db.prepare("SELECT type,name,tbl_name,coalesce(sql,'') FROM sqlite_schema WHERE name NOT LIKE 'sqlite_stat%'")
            .unwrap()
            .query_map([], |row| {
                let sql: String = row.get(3)?;
                Ok((
                    (row.get::<_, String>(0)?, row.get::<_, String>(1)?),
                    (row.get::<_, String>(2)?, sql.split_whitespace().collect::<Vec<_>>().join(" ")),
                ))
            })
            .unwrap()
            .collect::<Result<HashMap<_, _>, _>>()
            .unwrap()
    };
    let fresh_objects = objects(&fresh);
    let aged_objects = objects(&aged);
    for (key, (table, sql)) in &aged_objects {
        match fresh_objects.get(key) {
            None => println!("[drift] only_aged {} {} on {table}: {sql}", key.0, key.1),
            Some((_, fresh_sql)) if fresh_sql != sql => {
                println!(
                    "[drift] differs {} {}\n  aged:  {sql}\n  fresh: {fresh_sql}",
                    key.0, key.1
                )
            }
            _ => {}
        }
    }
    for key in fresh_objects.keys() {
        if !aged_objects.contains_key(key) {
            println!("[drift] only_fresh {} {}", key.0, key.1);
        }
    }
    drop(fresh);
    let _ = std::fs::remove_file(&fresh_path);
}

#[test]
#[ignore = "needs DBC_SCALE_DB"]
fn app_performance_scale_explain() {
    let path = std::env::var("DBC_SCALE_DB").expect("DBC_SCALE_DB");
    let db = open_scale_database(&path);
    println!("version {}", rusqlite::version());
    for sql in [
        "SELECT id FROM email_candidates WHERE (comparison_key=?1 COLLATE NOCASE OR canonical_email=?1 COLLATE NOCASE) AND coalesce(disposition_reason,'')<>'non_contact_mailbox'",
        "DELETE FROM contacts WHERE email_comparison_key=?1 COLLATE NOCASE OR email=?1 COLLATE NOCASE",
        "SELECT id FROM email_candidates WHERE comparison_key=?1 AND coalesce(disposition_reason,'')<>'non_contact_mailbox'",
        "DELETE FROM contacts WHERE rowid IN (SELECT rowid FROM contacts WHERE email_comparison_key=?1 COLLATE NOCASE UNION SELECT rowid FROM contacts WHERE email=?1 COLLATE NOCASE)",
        "SELECT DISTINCT sr.import_id FROM email_candidates ec CROSS JOIN source_rows sr ON sr.id=ec.source_row_id WHERE ec.routing_status<>'routing_ok' AND NOT EXISTS (SELECT 1 FROM verification_events ve WHERE ve.candidate_id=ec.id AND ve.method='suppression') AND ?1 IS NOT NULL",
        "UPDATE contacts SET is_exportable=0 WHERE rowid IN (SELECT rowid FROM contacts WHERE email_comparison_key=?1 COLLATE NOCASE UNION SELECT rowid FROM contacts WHERE email_comparison_key IS NULL AND email=?1 COLLATE NOCASE) AND is_exportable=1",
    ] {
        let mut statement = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let rows = statement
            .query_map(params!["ufficio700@ente233.it"], |row| {
                row.get::<_, String>(3)
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        println!("{sql}\n  {}", rows.join("\n  "));
        let started = Instant::now();
        if !sql.starts_with("SELECT") {
            continue;
        }
        let mut select = db.prepare(sql).unwrap();
        let count = select
            .query_map(params!["ufficio700@ente233.it"], |_| Ok(()))
            .unwrap()
            .count();
        println!(
            "  rows={count} ms={:.2}",
            started.elapsed().as_secs_f64() * 1000.0
        );
    }
}

fn import_benchmark(db: &mut Connection, import_count: usize) {
    time_once(&format!("import_persist_{import_count}"), || {
        let tx = db.transaction().unwrap();
        let indexing = match std::env::var("DBC_SCALE_IMPORT_MODE").as_deref() {
            Ok("bulk") => ContactIndexing::begin_rebuild(&tx),
            Ok("deferred") => ContactIndexing::begin_deferred(&tx),
            Ok("live") => Ok(ContactIndexing::Live),
            _ => ContactIndexing::begin(&tx, import_count),
        }
        .unwrap();
        let mut cache = ContactImportCache::default();
        let reimport = std::env::var("DBC_SCALE_REIMPORT").is_ok();
        for index in 0..import_count {
            let email = if reimport {
                format!("ufficio{index}@ente{}.it", index / 3)
            } else {
                format!("importato{index}@comune{}.it", index / 4)
            };
            let (local, domain, tld) = crate::parsing::email_parts(&email);
            let contact = ImportContact {
                raw_email: email.clone(),
                normalized_email: email.clone(),
                comparison_key: email.clone(),
                normalization_method: "canonical".to_owned(),
                email_local_part: local,
                email_domain: domain,
                email_tld: tld,
                status: EmailStatus::Valid,
                validation_notes: Vec::new(),
                source_file: std::sync::Arc::from("nuovo.csv"),
                category: "Pubblica amministrazione".to_owned(),
                subcategory: Some("Comune".to_owned()),
                contact_kind: "istituzionale".to_owned(),
                paese: "Italia".to_owned(),
                is_pec: false,
                comune: Some("Bergamo".to_owned()),
                provincia: Some("BG".to_owned()),
                regione: Some("Lombardia".to_owned()),
                macroarea: None,
                website: None,
                source_url: None,
                source_sheet: None,
                source_row: index + 1,
                raw_context: std::sync::Arc::from(""),
                classification_method: "column".to_owned(),
                classification_confidence: 0.9,
                classification_evidence: Vec::new(),
            };
            save_contact_for_import(
                &tx,
                &contact,
                "",
                None,
                None,
                "2026-12-01T00:00:00Z",
                &mut cache,
            )
            .unwrap();
        }
        flush_contact_import_cache(&tx, &mut cache, "2026-12-01T00:00:00Z").unwrap();
        indexing.finish(&tx).unwrap();
        tx.commit().unwrap();
    });
}
