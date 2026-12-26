use super::*;
use std::collections::BTreeSet;

pub(crate) fn migrate_app_settings(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS app_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL
         );",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_claims_facet_indexes(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_classification_claims_category_contact
             ON classification_claims(category, contact_id) WHERE contact_id IS NOT NULL;
         CREATE INDEX IF NOT EXISTS idx_classification_claims_subcategory_contact
             ON classification_claims(subcategory, contact_id) WHERE contact_id IS NOT NULL;",
    )
    .map_err(|e| e.to_string())
}

pub(crate) fn migrate_ai_rollback_support(db: &Connection) -> Result<(), String> {
    let columns = table_columns(db, "ai_field_changes")?;
    if !columns.iter().any(|c| c == "rolled_back") {
        db.execute(
            "ALTER TABLE ai_field_changes ADD COLUMN rolled_back INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|e| e.to_string())?;
    }
    seed_taxonomy(db)
}

pub(crate) fn migrate_classification_follow_up_queue(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS classification_follow_up_queue (
            contact_id TEXT PRIMARY KEY REFERENCES contacts(id) ON DELETE CASCADE,
            catalog_id TEXT NOT NULL REFERENCES deterministic_rule_catalogs(id),
            reason TEXT NOT NULL CHECK(reason IN ('no_match','conflict','geography_conflict','missing_subcategory')),
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_classification_follow_up_reason
            ON classification_follow_up_queue(reason, created_at);",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_system_provenance_table(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS classification_system_changes (
            id TEXT PRIMARY KEY,
            contact_id TEXT NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
            operation TEXT NOT NULL,
            field_name TEXT NOT NULL,
            old_value TEXT,
            new_value TEXT,
            evidence TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_classification_system_changes_contact
            ON classification_system_changes(contact_id,created_at);",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_reset_classification_hashes(db: &Connection) -> Result<(), String> {
    db.execute(
        "UPDATE contacts SET classification_hash=NULL,taxonomy_version_id=NULL",
        [],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_remove_obsolete_geography_hash(db: &Connection) -> Result<(), String> {
    db.execute("DROP INDEX IF EXISTS idx_contacts_geography_hash", [])
        .map_err(|error| error.to_string())?;
    if table_columns(db, "contacts")?
        .iter()
        .any(|name| name == "geography_hash")
    {
        db.execute("ALTER TABLE contacts DROP COLUMN geography_hash", [])
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(crate) fn migrate_retired_opencode_runs(db: &Connection) -> Result<(), String> {
    db.execute(
        "UPDATE ai_classification_runs
         SET status='failed',
             interruption_reason='OpenCode ritirato: la run non può essere ripresa',
             finished_at=coalesce(finished_at,?1),
             owner_session=NULL,
             lease_expires_at=NULL
         WHERE provider='opencode' AND status IN ('running','pausing','paused')",
        params![chrono::Utc::now().to_rfc3339()],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_benchmark_lifecycle(db: &Connection) -> Result<(), String> {
    for (column, definition) in [
        ("total_cases", "INTEGER NOT NULL DEFAULT 0"),
        ("processed_cases", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if !table_columns(db, "classification_benchmark_runs")?.contains(&column.to_owned()) {
            db.execute(
                &format!(
                    "ALTER TABLE classification_benchmark_runs ADD COLUMN {column} {definition}"
                ),
                [],
            )
            .map_err(|error| error.to_string())?;
        }
    }
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS classification_benchmark_controls (
            benchmark_run_id TEXT PRIMARY KEY
                REFERENCES classification_benchmark_runs(id) ON DELETE CASCADE,
            status TEXT NOT NULL CHECK(status IN ('pausing','paused','cancelled')),
            requested_at TEXT NOT NULL
        );",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_benchmark_result_escalation(db: &Connection) -> Result<(), String> {
    if !table_columns(db, "classification_benchmark_results")?.contains(&"escalated".to_owned()) {
        db.execute(
            "ALTER TABLE classification_benchmark_results ADD COLUMN escalated INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(crate) fn migrate_provider_runner_and_deterministic_catalog(
    db: &Connection,
) -> Result<(), String> {
    for (table, additions) in [
        (
            "ai_classification_runs",
            vec![
                ("provider", "TEXT NOT NULL DEFAULT 'opencode'"),
                (
                    "parent_run_id",
                    "TEXT REFERENCES ai_classification_runs(id)",
                ),
                ("deterministic_catalog_id", "TEXT"),
                ("deterministic_finished_at", "TEXT"),
            ],
        ),
        (
            "ai_run_candidates",
            vec![
                ("failure_kind", "TEXT"),
                ("attempt_count", "INTEGER NOT NULL DEFAULT 0"),
            ],
        ),
        (
            "ai_run_batches",
            vec![
                ("attempt", "INTEGER NOT NULL DEFAULT 1"),
                ("origin_batch_id", "TEXT"),
                ("usage_json", "TEXT NOT NULL DEFAULT '{}'"),
                ("input_bytes", "INTEGER NOT NULL DEFAULT 0"),
            ],
        ),
        (
            "ai_run_retries",
            vec![
                ("origin_batch_id", "TEXT"),
                ("provider", "TEXT NOT NULL DEFAULT 'opencode'"),
                ("model", "TEXT NOT NULL DEFAULT ''"),
                ("attempt", "INTEGER NOT NULL DEFAULT 1"),
                ("failure_kind", "TEXT NOT NULL DEFAULT 'structural'"),
                ("next_batch_size", "INTEGER NOT NULL DEFAULT 32"),
            ],
        ),
    ] {
        let columns = table_columns(db, table)?;
        for (name, definition) in additions {
            if !columns.iter().any(|column| column == name) {
                db.execute(
                    &format!("ALTER TABLE {table} ADD COLUMN {name} {definition}"),
                    [],
                )
                .map_err(|error| error.to_string())?;
            }
        }
    }

    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS deterministic_rule_catalogs (
            id TEXT PRIMARY KEY,
            semantic_version TEXT NOT NULL UNIQUE,
            status TEXT NOT NULL CHECK(status IN ('pending','active','retired')),
            rules_json TEXT NOT NULL,
            created_at TEXT NOT NULL,
            activated_at TEXT
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_deterministic_catalog_active
            ON deterministic_rule_catalogs(status) WHERE status='active';
        CREATE TABLE IF NOT EXISTS deterministic_rule_attributions (
            contact_id TEXT NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
            rule_id TEXT NOT NULL,
            rule_version INTEGER NOT NULL,
            catalog_id TEXT NOT NULL REFERENCES deterministic_rule_catalogs(id),
            run_id TEXT REFERENCES ai_classification_runs(id) ON DELETE SET NULL,
            taxonomy_version_id INTEGER NOT NULL REFERENCES taxonomy_versions(id),
            applied_at TEXT NOT NULL,
            PRIMARY KEY(contact_id, rule_id, rule_version, catalog_id)
        );
        CREATE INDEX IF NOT EXISTS idx_deterministic_attribution_rule
            ON deterministic_rule_attributions(rule_id,rule_version,catalog_id);
        CREATE TABLE IF NOT EXISTS deterministic_recheck_queue (
            contact_id TEXT PRIMARY KEY REFERENCES contacts(id) ON DELETE CASCADE,
            catalog_id TEXT NOT NULL REFERENCES deterministic_rule_catalogs(id),
            reason TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_ai_runs_parent ON ai_classification_runs(parent_run_id);
        CREATE INDEX IF NOT EXISTS idx_ai_candidates_failure
            ON ai_run_candidates(run_id,failure_kind) WHERE failure_kind IS NOT NULL;",
    )
    .map_err(|error| error.to_string())?;

    let now = chrono::Utc::now().to_rfc3339();
    db.execute(
        "INSERT OR IGNORE INTO deterministic_rule_catalogs(
            id,semantic_version,status,rules_json,created_at
         ) VALUES('exact-it-v1','1.1.0','pending',?1,?2)",
        params![crate::deterministic_rules::BUILTIN_CATALOG_JSON, now],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

fn migrate_deterministic_catalog_version(db: &Connection, version: &str) -> Result<(), String> {
    let now = chrono::Utc::now().to_rfc3339();
    db.execute(
        "INSERT OR IGNORE INTO deterministic_rule_catalogs(
            id,semantic_version,status,rules_json,created_at
         ) VALUES('exact-it-v1',?3,'pending',?1,?2)",
        params![
            crate::deterministic_rules::BUILTIN_CATALOG_JSON,
            now,
            version
        ],
    )
    .map_err(|error| error.to_string())?;
    db.execute(
        "UPDATE deterministic_rule_catalogs
         SET semantic_version=?2, rules_json=?1
         WHERE id='exact-it-v1'",
        params![crate::deterministic_rules::BUILTIN_CATALOG_JSON, version],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn migrate_deterministic_catalog_v11(db: &Connection) -> Result<(), String> {
    migrate_deterministic_catalog_version(db, "1.1.0")
}

pub(crate) fn migrate_deterministic_catalog_v12(db: &Connection) -> Result<(), String> {
    migrate_deterministic_catalog_version(db, "1.2.0")
}

pub(crate) fn migrate_sandboxed_web_discovery(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS search_runs (
            id TEXT PRIMARY KEY,
            query_text TEXT,
            intent_topic TEXT,
            intent_role TEXT,
            intent_region TEXT,
            status TEXT NOT NULL DEFAULT 'completed',
            seed_count INTEGER NOT NULL DEFAULT 0,
            page_count INTEGER NOT NULL DEFAULT 0,
            lead_count INTEGER NOT NULL DEFAULT 0,
            pdf_found INTEGER NOT NULL DEFAULT 0,
            error TEXT,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS search_leads (
            id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES search_runs(id) ON DELETE CASCADE,
            email TEXT NOT NULL,
            email_comparison_key TEXT NOT NULL,
            source_url TEXT,
            retrieved_at TEXT NOT NULL,
            score INTEGER NOT NULL DEFAULT 0,
            factors TEXT NOT NULL DEFAULT '[]',
            is_pec INTEGER NOT NULL DEFAULT 0,
            person_name TEXT,
            role TEXT
        );",
    )
    .map_err(|error| error.to_string())?;
    if table_columns(db, "search_leads")?
        .iter()
        .any(|column| column == "score")
    {
        db.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_search_leads_run_score
                ON search_leads(run_id, score DESC, email_comparison_key);",
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(crate) fn migrate_lead_source_catalog(db: &Connection) -> Result<(), String> {
    let run_columns = table_columns(db, "search_runs")?;
    if !run_columns.iter().any(|column| column == "source_id") {
        db.execute("ALTER TABLE search_runs ADD COLUMN source_id TEXT", [])
            .map_err(|error| error.to_string())?;
    }
    let lead_columns = table_columns(db, "search_leads")?;
    for column in [
        "category",
        "subcategory",
        "organization",
        "comune",
        "provincia",
        "regione",
        "website",
    ] {
        if !lead_columns.iter().any(|existing| existing == column) {
            db.execute(
                &format!("ALTER TABLE search_leads ADD COLUMN {column} TEXT"),
                [],
            )
            .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

pub(crate) fn migrate_lead_source_codes(db: &Connection) -> Result<(), String> {
    let lead_columns = table_columns(db, "search_leads")?;
    for column in ["official_code", "department"] {
        if !lead_columns.iter().any(|existing| existing == column) {
            db.execute(
                &format!("ALTER TABLE search_leads ADD COLUMN {column} TEXT"),
                [],
            )
            .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

pub(crate) fn migrate_drop_compliance_columns(db: &Connection) -> Result<(), String> {
    for table in ["email_candidates", "contacts"] {
        let columns = table_columns(db, table)?;
        for column in ["permitted_purpose", "lawful_basis", "consent_provenance"] {
            if columns.iter().any(|existing| existing == column) {
                db.execute(&format!("ALTER TABLE {table} DROP COLUMN {column}"), [])
                    .map_err(|error| error.to_string())?;
            }
        }
    }
    Ok(())
}

pub(crate) fn migrate_ai_run_batch_retries(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS ai_run_retries (
            run_id TEXT NOT NULL REFERENCES ai_classification_runs(id) ON DELETE CASCADE,
            contact_id TEXT NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
            validation_errors TEXT NOT NULL,
            raw_response TEXT,
            created_at TEXT NOT NULL,
            PRIMARY KEY(run_id, contact_id)
        );
        CREATE INDEX IF NOT EXISTS idx_ai_run_retries_run ON ai_run_retries(run_id);",
    )
    .map_err(|e| e.to_string())
}

pub(crate) fn migrate_deterministic_catalog_v13(db: &Connection) -> Result<(), String> {
    refresh_builtin_deterministic_catalog(db, "1.3.0")
}

pub(crate) fn refresh_builtin_deterministic_catalog(
    db: &Connection,
    semantic_version: &str,
) -> Result<(), String> {
    db.execute(
        "UPDATE deterministic_rule_catalogs
         SET semantic_version=?1, rules_json=?2
         WHERE id='exact-it-v1'",
        params![
            semantic_version,
            crate::deterministic_rules::BUILTIN_CATALOG_JSON
        ],
    )
    .map_err(|error| error.to_string())?;
    let catalog: crate::deterministic_rules::RuleCatalog =
        serde_json::from_str(crate::deterministic_rules::BUILTIN_CATALOG_JSON)
            .map_err(|error| error.to_string())?;
    let compiled = catalog.compile();
    let contacts = {
        let mut statement = db
            .prepare(
                "SELECT id,email,denomination,source_url,category,subcategory FROM contacts
                 WHERE classification_method='deterministic'",
            )
            .map_err(|error| error.to_string())?;

        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            })
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?
    };
    db.execute_batch(
        "DROP TABLE IF EXISTS temp.deterministic_refresh;
         CREATE TEMP TABLE deterministic_refresh(
             id TEXT PRIMARY KEY,
             category TEXT,
             subcategory TEXT
         );",
    )
    .map_err(|error| error.to_string())?;
    {
        let mut stage = db
            .prepare(
                "INSERT INTO temp.deterministic_refresh(id,category,subcategory) VALUES(?1,?2,?3)",
            )
            .map_err(|error| error.to_string())?;
        for (id, email, denomination, source_url, category, subcategory) in contacts {
            let matched = crate::deterministic_rules::evaluate_compiled(
                &compiled,
                crate::deterministic_rules::DeterministicEvidence {
                    email: &email,
                    denomination: denomination.as_deref(),
                    source_url: source_url.as_deref(),
                },
            )
            .ok()
            .flatten();
            let target = matched.map(|matched| {
                let sub = matched
                    .result
                    .subcategory
                    .or_else(|| crate::taxonomy::fallback_subcategory(matched.result.category));
                (matched.result.category, sub)
            });
            match target {
                Some((new_category, new_subcategory))
                    if new_category == category && new_subcategory == subcategory.as_deref() => {}
                Some((new_category, new_subcategory)) => {
                    stage
                        .execute(params![id, new_category, new_subcategory])
                        .map_err(|error| error.to_string())?;
                }
                None => {
                    stage
                        .execute(params![id, Option::<&str>::None, Option::<&str>::None])
                        .map_err(|error| error.to_string())?;
                }
            }
        }
    }
    db.execute_batch(
        "UPDATE contacts SET category=r.category,subcategory=r.subcategory,
             category_id=(SELECT id FROM categories WHERE name=r.category),
             subcategory_id=(SELECT s.id FROM subcategories s JOIN categories c ON c.id=s.category_id
                             WHERE c.name=r.category AND s.name=r.subcategory)
         FROM temp.deterministic_refresh r
         WHERE contacts.id=r.id AND r.category IS NOT NULL;
         UPDATE contacts SET category='Varie',subcategory=NULL,
             category_id=(SELECT id FROM categories WHERE name='Varie'),subcategory_id=NULL,
             classification_method='legacy',classification_confidence=0,
             classification_hash=NULL,classification_state='unprocessed',
             classification_state_reason=NULL
         FROM temp.deterministic_refresh r
         WHERE contacts.id=r.id AND r.category IS NULL;
         DROP TABLE temp.deterministic_refresh;",
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn migrate_classification_audit_repairs(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS taxonomy_change_candidate_contacts (
            candidate_id TEXT NOT NULL REFERENCES taxonomy_change_candidates(id) ON DELETE CASCADE,
            contact_id TEXT NOT NULL REFERENCES contacts(id) ON DELETE CASCADE,
            PRIMARY KEY(candidate_id, contact_id)
        );
        CREATE INDEX IF NOT EXISTS idx_taxonomy_candidate_contacts_contact
            ON taxonomy_change_candidate_contacts(contact_id);
        INSERT OR IGNORE INTO taxonomy_change_candidate_contacts(candidate_id,contact_id)
            SELECT id,origin_contact_id FROM taxonomy_change_candidates
            WHERE origin_contact_id IS NOT NULL
              AND origin_contact_id IN (SELECT id FROM contacts);",
    )
    .map_err(|error| error.to_string())?;
    db.execute(
        "UPDATE deterministic_rule_catalogs
         SET semantic_version='1.4.0', rules_json=?1
         WHERE id='exact-it-v1'",
        params![crate::deterministic_rules::BUILTIN_CATALOG_JSON],
    )
    .map_err(|error| error.to_string())?;
    repair_free_text_geography(db)?;
    restore_jev_agreements(db)
}

struct SystemChange<'a> {
    operation: &'a str,
    field: &'a str,
    old_value: Option<&'a str>,
    new_value: Option<&'a str>,
    evidence: &'a str,
}

fn log_system_change(
    db: &Connection,
    contact_id: &str,
    now: &str,
    change: SystemChange<'_>,
) -> Result<(), String> {
    let SystemChange {
        operation,
        field,
        old_value,
        new_value,
        evidence,
    } = change;
    db.execute(
        "INSERT INTO classification_system_changes(
            id,contact_id,operation,field_name,old_value,new_value,evidence,created_at
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            crate::new_contact_id(),
            contact_id,
            operation,
            field,
            old_value,
            new_value,
            evidence,
            now
        ],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn legacy_free_text_places(
    email: &str,
    denomination: Option<&str>,
    source_url: Option<&str>,
) -> (BTreeSet<&'static str>, BTreeSet<&'static str>) {
    let mut text = String::new();
    for value in [Some(email), denomination, source_url]
        .into_iter()
        .flatten()
    {
        text.push(' ');
        text.push_str(value);
        if let Some((local, domain)) = value.split_once('@') {
            text.push(' ');
            text.push_str(local);
            for label in domain.split('.') {
                text.push(' ');
                text.push_str(label);
            }
        }
    }
    let normed = crate::gazetteer::norm(&text);
    let tokens = normed.split_whitespace().collect::<Vec<_>>();
    let index = &*crate::gazetteer::GAZETTEER_INDEX;
    let (mut towns, mut provinces) = (BTreeSet::new(), BTreeSet::new());
    for start in 0..tokens.len() {
        for end in start + 1..=tokens.len().min(start + 6) {
            let phrase = tokens[start..end].join(" ");
            if phrase.chars().count() < 3 {
                continue;
            }
            if let Some(name) = index.municipalities.get(&phrase) {
                towns.insert(*name);
            }
            if let Some(name) = index.provinces.get(&phrase) {
                provinces.insert(*name);
            }
        }
    }
    (towns, provinces)
}

fn canonical_province(value: &str) -> Option<String> {
    fn strip(key: &str) -> &str {
        for prefix in [
            "provincia autonoma di ",
            "provincia di ",
            "provincia ",
            "citta metropolitana di ",
            "libero consorzio comunale di ",
        ] {
            if let Some(rest) = key.strip_prefix(prefix) {
                return rest;
            }
        }
        key.strip_suffix(" capitale").unwrap_or(key)
    }
    let key = crate::gazetteer::norm(value);
    let name = crate::gazetteer::GAZETTEER_INDEX
        .provinces
        .get(strip(&key))
        .or_else(|| crate::gazetteer::GAZETTEER_INDEX.provinces.get(&key))?;
    Some(strip(&crate::gazetteer::norm(name)).to_owned())
}

fn region_of_province(province: &str) -> Option<&'static str> {
    let key = canonical_province(province)?;
    crate::parsing::PROVINCE_REGIONS
        .iter()
        .find(|(name, _)| canonical_province(name).as_deref() == Some(key.as_str()))
        .map(|(_, region)| *region)
}

fn repair_free_text_geography(db: &Connection) -> Result<(), String> {
    let contacts = {
        let mut statement = db
            .prepare(
                "SELECT id,email,denomination,source_url,address,comune,provincia,regione
                 FROM contacts
                 WHERE (comune IS NOT NULL AND trim(comune)<>'' AND instr(comune,'|')=0)
                    OR (provincia IS NOT NULL AND trim(provincia)<>'' AND instr(provincia,'|')=0)",
            )
            .map_err(|error| error.to_string())?;

        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                ))
            })
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?
    };
    let mut sources = db
        .prepare(
            "SELECT coalesce(sr.raw_context,cs.raw_context) FROM contact_sources cs
             LEFT JOIN source_rows sr ON sr.id=cs.source_row_id
             WHERE cs.contact_id=?1",
        )
        .map_err(|error| error.to_string())?;
    let now = chrono::Utc::now().to_rfc3339();
    let index = &*crate::gazetteer::GAZETTEER_INDEX;
    let catalog: crate::deterministic_rules::RuleCatalog =
        serde_json::from_str(crate::deterministic_rules::BUILTIN_CATALOG_JSON)
            .map_err(|error| error.to_string())?;
    let compiled = catalog.compile();
    for (id, email, denomination, source_url, address, comune, provincia, regione) in contacts {
        let (legacy_towns, legacy_provinces) =
            legacy_free_text_places(&email, denomination.as_deref(), source_url.as_deref());
        let comune_name = comune
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty() && !value.contains('|'))
            .and_then(|value| {
                index
                    .municipalities
                    .get(&crate::gazetteer::norm(value))
                    .copied()
            });
        let province_name = provincia
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty() && !value.contains('|'))
            .and_then(canonical_province);
        let legacy_provinces = legacy_provinces
            .into_iter()
            .filter_map(canonical_province)
            .collect::<BTreeSet<_>>();
        let suspect_town = comune_name.filter(|name| legacy_towns.contains(name));
        let suspect_province = province_name
            .clone()
            .filter(|name| legacy_provinces.contains(name));
        if suspect_town.is_none() && suspect_province.is_none() {
            continue;
        }
        let strict = crate::ai_subq::extract_place_candidates(
            &crate::ai_subq::place_evidence_context(
                &email,
                denomination.as_deref(),
                source_url.as_deref(),
            ),
            "Italia",
        );
        let mut evidence_text = address.clone().unwrap_or_default();
        let raws = sources
            .query_map(params![id], |row| row.get::<_, String>(0))
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        for raw in raws {
            let Ok(serde_json::Value::Object(fields)) = serde_json::from_str(&raw) else {
                continue;
            };
            for value in fields.values().filter_map(|value| value.as_str()) {
                let lower = value.trim().to_ascii_lowercase();
                if lower.contains('@') || lower.starts_with("http") || lower.starts_with("www.") {
                    continue;
                }
                evidence_text.push(' ');
                evidence_text.push_str(value);
            }
        }
        let evidence = format!(" {} ", crate::gazetteer::norm(&evidence_text));
        let mentioned =
            |name: &str| evidence.contains(&format!(" {} ", crate::gazetteer::norm(name)));
        let rule_geo = crate::deterministic_rules::evaluate_compiled(
            &compiled,
            crate::deterministic_rules::DeterministicEvidence {
                email: &email,
                denomination: denomination.as_deref(),
                source_url: source_url.as_deref(),
            },
        )
        .ok()
        .flatten()
        .map(|matched| (matched.result.comune, matched.result.provincia))
        .unwrap_or_default();
        let strict_provinces = strict
            .admin_areas
            .iter()
            .filter_map(|name| canonical_province(name))
            .chain(strict.municipalities.iter().flat_map(|town| {
                index
                    .municipality_locations
                    .get(&crate::gazetteer::norm(town))
                    .into_iter()
                    .flatten()
                    .filter_map(|(_, province)| canonical_province(province))
            }))
            .chain(rule_geo.1.as_deref().and_then(canonical_province))
            .collect::<BTreeSet<_>>();

        let clear_town = suspect_town
            .filter(|name| !strict.municipalities.iter().any(|found| found == name))
            .filter(|name| rule_geo.0.as_deref() != Some(*name))
            .filter(|name| !mentioned(name));
        let town_provinces = clear_town
            .and_then(|name| {
                index
                    .municipality_locations
                    .get(&crate::gazetteer::norm(name))
            })
            .map(|locations| {
                locations
                    .iter()
                    .map(|(_, province)| *province)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let clear_province = province_name
            .filter(|name| {
                suspect_province.as_ref() == Some(name)
                    || town_provinces
                        .iter()
                        .any(|province| canonical_province(province).as_ref() == Some(name))
            })
            .filter(|name| !strict_provinces.contains(name))
            .filter(|name| !mentioned(name));
        let derived_region = provincia
            .as_deref()
            .filter(|_| clear_province.is_some())
            .and_then(region_of_province)
            .or_else(|| {
                town_provinces
                    .iter()
                    .find_map(|province| region_of_province(province))
                    .filter(|_| clear_province.is_some())
            });
        let clear_region = regione
            .as_deref()
            .map(str::trim)
            .filter(|value| {
                derived_region.is_some_and(|region| {
                    crate::gazetteer::norm(region) == crate::gazetteer::norm(value)
                })
            })
            .filter(|value| !mentioned(value))
            .map(str::to_owned);

        let note = "Riparazione audit 2026-09: luogo letto dal testo email tramite alias \
                    GeoNames o dominio del provider (es. .com → Como), non presente nelle fonti";
        if clear_town.is_some() {
            db.execute("UPDATE contacts SET comune=NULL WHERE id=?1", params![id])
                .map_err(|error| error.to_string())?;
            log_system_change(
                db,
                &id,
                &now,
                SystemChange {
                    operation: "geography_alias_repair",
                    field: "comune",
                    old_value: comune.as_deref(),
                    new_value: None,
                    evidence: note,
                },
            )?;
        }
        if clear_province.is_some() {
            db.execute(
                "UPDATE contacts SET provincia=NULL WHERE id=?1",
                params![id],
            )
            .map_err(|error| error.to_string())?;
            log_system_change(
                db,
                &id,
                &now,
                SystemChange {
                    operation: "geography_alias_repair",
                    field: "provincia",
                    old_value: provincia.as_deref(),
                    new_value: None,
                    evidence: note,
                },
            )?;
        }
        if let Some(old_region) = clear_region {
            db.execute("UPDATE contacts SET regione=NULL WHERE id=?1", params![id])
                .map_err(|error| error.to_string())?;
            log_system_change(
                db,
                &id,
                &now,
                SystemChange {
                    operation: "geography_alias_repair",
                    field: "regione",
                    old_value: Some(&old_region),
                    new_value: None,
                    evidence: note,
                },
            )?;
        }
    }
    Ok(())
}

fn restore_jev_agreements(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS jev_agreement_repair AS
         WITH latest AS (
             SELECT a.contact_id, a.raw_response,
                    ROW_NUMBER() OVER (PARTITION BY a.contact_id ORDER BY a.created_at DESC) AS rn
             FROM ai_run_artifacts a
             JOIN contacts c ON c.id=a.contact_id
             WHERE c.classification_state='insufficient_evidence'
               AND c.classification_state_reason='Evidenza insufficiente secondo Jev'
               AND json_valid(a.raw_response)
         )
         SELECT c.id AS contact_id, c.classification_state_reason AS old_reason,
                json_extract(l.raw_response,'$.category_confidence') AS confidence
         FROM contacts c
         JOIN latest l ON l.contact_id=c.id AND l.rn=1
         JOIN categories k ON k.name=c.category
         WHERE json_extract(l.raw_response,'$.category')=k.semantic_key
           AND json_extract(l.raw_response,'$.category_confidence')>=0.6;",
    )
    .map_err(|error| error.to_string())?;
    db.execute(
        "INSERT INTO classification_system_changes(
            id,contact_id,operation,field_name,old_value,new_value,evidence,created_at
         )
         SELECT lower(hex(randomblob(16))),contact_id,'jev_agreement_repair',
                'classification_state','insufficient_evidence','classified',
                'Riparazione audit 2026-09: Jev concordava con la categoria esistente (confidenza '
                    || printf('%.2f',confidence) || ')',
                ?1
         FROM jev_agreement_repair",
        params![chrono::Utc::now().to_rfc3339()],
    )
    .map_err(|error| error.to_string())?;
    db.execute_batch(
        "UPDATE contacts SET classification_state='classified',classification_state_reason=NULL
         WHERE id IN (SELECT contact_id FROM jev_agreement_repair);
         DROP TABLE jev_agreement_repair;",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_lead_sandbox_mirror(db: &Connection) -> Result<(), String> {
    let lead_columns = table_columns(db, "search_leads")?;
    for column in ["address", "postal_code", "paese", "method"] {
        if !lead_columns.iter().any(|existing| existing == column) {
            db.execute(
                &format!("ALTER TABLE search_leads ADD COLUMN {column} TEXT"),
                [],
            )
            .map_err(|error| error.to_string())?;
        }
    }
    let run_columns = table_columns(db, "search_runs")?;
    if !run_columns.iter().any(|column| column == "kind") {
        db.execute("ALTER TABLE search_runs ADD COLUMN kind TEXT", [])
            .map_err(|error| error.to_string())?;
    }
    db.execute_batch(
        "UPDATE search_runs SET kind = CASE WHEN source_id IS NULL THEN 'web' ELSE 'source' END
         WHERE kind IS NULL;
         CREATE INDEX IF NOT EXISTS idx_search_leads_comparison_key
            ON search_leads(email_comparison_key);
         CREATE TABLE IF NOT EXISTS search_seeds (
            id TEXT PRIMARY KEY,
            list_name TEXT NOT NULL,
            url TEXT,
            host TEXT,
            name TEXT,
            category TEXT,
            subcategory TEXT,
            comune TEXT,
            provincia TEXT,
            regione TEXT,
            address TEXT,
            postal_code TEXT,
            official_code TEXT,
            status TEXT NOT NULL DEFAULT 'pending',
            lead_count INTEGER NOT NULL DEFAULT 0,
            error TEXT,
            created_at TEXT NOT NULL,
            crawled_at TEXT
         );
         CREATE UNIQUE INDEX IF NOT EXISTS idx_search_seeds_identity
            ON search_seeds(list_name, coalesce(host, lower(coalesce(name,'')) || '|' || lower(coalesce(comune,''))));
         CREATE INDEX IF NOT EXISTS idx_search_seeds_status ON search_seeds(status, list_name);",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_contextdev_credits(db: &Connection) -> Result<(), String> {
    for table in ["search_runs", "search_seeds"] {
        if !table_columns(db, table)?
            .iter()
            .any(|column| column == "credits_used")
        {
            db.execute(
                &format!("ALTER TABLE {table} ADD COLUMN credits_used INTEGER NOT NULL DEFAULT 0"),
                [],
            )
            .map_err(|error| error.to_string())?;
        }
    }
    if has_table(db, "app_settings")? {
        db.execute("DELETE FROM app_settings WHERE key='tinyfish_api_key'", [])
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(crate) fn migrate_contextdev_keyless_and_monitors(db: &Connection) -> Result<(), String> {
    if !table_columns(db, "search_runs")?
        .iter()
        .any(|column| column == "keyless_requests")
    {
        db.execute(
            "ALTER TABLE search_runs ADD COLUMN keyless_requests INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS contextdev_monitors (
            directory_id TEXT PRIMARY KEY,
            monitor_id TEXT NOT NULL UNIQUE,
            target_type TEXT NOT NULL,
            target_url TEXT NOT NULL,
            frequency_hours INTEGER NOT NULL,
            created_at TEXT NOT NULL,
            checked_at TEXT,
            last_change_at TEXT,
            last_change_id TEXT,
            change_count INTEGER NOT NULL DEFAULT 0,
            pending_urls_json TEXT NOT NULL DEFAULT '[]',
            pending_summary TEXT,
            status TEXT NOT NULL DEFAULT 'active',
            last_error TEXT
        );",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_coverage_indexes(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_search_leads_coverage
             ON search_leads(category, subcategory, regione, email_comparison_key);",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_candidate_email_nocase_indexes(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_candidates_comparison_nocase
             ON email_candidates(comparison_key COLLATE NOCASE);
         CREATE INDEX IF NOT EXISTS idx_candidates_canonical_nocase
             ON email_candidates(canonical_email COLLATE NOCASE);",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_directory_crawl_state(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS directory_crawl_state (
            source_id TEXT NOT NULL,
            host TEXT NOT NULL,
            prefix TEXT NOT NULL DEFAULT '',
            queue_json TEXT NOT NULL DEFAULT '[]',
            visited_json TEXT NOT NULL DEFAULT '[]',
            updated_at TEXT NOT NULL,
            completed_at TEXT,
            PRIMARY KEY(source_id, host)
        );",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn migrate_directory_cursor_completed_at(db: &Connection) -> Result<(), String> {
    if !table_columns(db, "directory_crawl_state")?
        .iter()
        .any(|column| column == "completed_at")
    {
        db.execute(
            "ALTER TABLE directory_crawl_state ADD COLUMN completed_at TEXT",
            [],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}
