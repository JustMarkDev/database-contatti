use crate::address_flaws::{address_flaws, flag_contacts, intended_domain, without_glued_label};
use crate::parsing::{email_parts, is_valid_email_syntax};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use std::sync::LazyLock;

static ENCODED_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:mail%3a|%20|[^\p{L}\p{N}_@]+)").expect("valid prefix regex"));
static PHONE_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{6,}-?([a-z]{4,}[^@]*@)").expect("valid phone regex"));
static SPACE_PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^20([a-z][^@]*@istruzione\.it)$").expect("valid encoded space regex")
});

const MAILBOX_GONE: &str = "(source_file='verifica' OR source_file='nightmail'
    AND (note LIKE 'Indirizzo inesistente%' OR note LIKE 'Indirizzo non valido%'))";

pub(crate) fn mailbox_gone(source: &str, note: &str) -> bool {
    source == "verifica"
        || source == "nightmail"
            && (note.starts_with("Indirizzo inesistente")
                || note.starts_with("Indirizzo non valido"))
}

pub(crate) fn repaired_address(email: &str) -> Option<String> {
    let original = email.trim().to_lowercase();
    let flaws = address_flaws(&original);
    if !flaws.typo || flaws.placeholder || flaws.disposable {
        return None;
    }
    let bare = ENCODED_PREFIX_RE.replace(&original, "");
    let (local, domain) = without_glued_label(&bare).rsplit_once('@')?;
    let domain = intended_domain(domain).unwrap_or(domain);
    let joined = format!("{local}@{domain}");
    let joined = PHONE_PREFIX_RE.replace(&joined, "$1");
    let repaired = SPACE_PREFIX_RE.replace(&joined, "$1").into_owned();
    (repaired != original && is_valid_email_syntax(&repaired) && !address_flaws(&repaired).any())
        .then_some(repaired)
}

fn exists(db: &Connection, sql: &str, email: &str) -> Result<bool, String> {
    db.prepare_cached(sql)
        .and_then(|mut statement| statement.exists(params![email]))
        .map_err(|error| error.to_string())
}

fn is_free(db: &Connection, email: &str) -> Result<bool, String> {
    for sql in [
        "SELECT 1 FROM contacts WHERE email=?1 COLLATE NOCASE",
        "SELECT 1 FROM contacts WHERE email_comparison_key=?1 COLLATE NOCASE",
        "SELECT 1 FROM blacklist WHERE normalized_email=?1 COLLATE NOCASE",
        "SELECT 1 FROM suppressions WHERE comparison_key=?1 COLLATE NOCASE AND lifted_at IS NULL",
    ] {
        if exists(db, sql, email)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn rename_contact(db: &Connection, id: &str, email: &str) -> Result<(), String> {
    let (local, domain, tld) = email_parts(email);
    db.prepare_cached(
        "UPDATE contacts SET email=?2,email_local_part=?3,email_domain=?4,email_tld=?5,
            email_comparison_key=?2,mailbox_status='unknown',
            is_disposable=0,is_placeholder=0,is_typo_suspected=0
         WHERE id=?1",
    )
    .and_then(|mut statement| statement.execute(params![id, email, local, domain, tld]))
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn rows(db: &Connection, sql: &str) -> Result<Vec<(String, String)>, String> {
    db.prepare(sql)
        .and_then(|mut statement| {
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
        .map_err(|error| error.to_string())
}

pub(crate) fn repair_contacts(db: &Connection, scope: &str) -> Result<usize, String> {
    crate::email_verify::ensure_checks(db)?;
    let mut repaired = 0;
    for (id, email) in rows(
        db,
        &format!("SELECT id,email FROM contacts {scope} AND is_typo_suspected=1"),
    )? {
        let Some(target) = repaired_address(&email) else {
            continue;
        };
        if !is_free(db, &target)? {
            continue;
        }
        rename_contact(db, &id, &target)?;
        db.execute(
            "DELETE FROM email_checks WHERE email=?1",
            params![email.to_lowercase()],
        )
        .map_err(|error| error.to_string())?;
        repaired += 1;
    }
    Ok(repaired)
}

pub(crate) fn tidy_contacts(db: &Connection, scope: &str) -> Result<(), String> {
    if flag_contacts(db, scope)? > 0 {
        repair_contacts(db, scope)?;
    }
    Ok(())
}

fn ensure_archive(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS blacklisted_contacts (
            email TEXT PRIMARY KEY COLLATE NOCASE,
            data TEXT NOT NULL
         ) WITHOUT ROWID;",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn archive_contact(db: &Connection, email: &str) -> Result<(), String> {
    ensure_archive(db)?;
    let fields = crate::schema::table_columns(db, "contacts")?
        .iter()
        .filter(|column| *column != "macroarea")
        .map(|column| format!("'{column}',{column}"))
        .collect::<Vec<_>>();
    let parts = fields
        .chunks(40)
        .map(|chunk| format!("json_object({})", chunk.join(",")))
        .collect::<Vec<_>>();
    let data = parts
        .into_iter()
        .reduce(|all, part| format!("json_patch({all},{part})"))
        .unwrap_or_else(|| "'{}'".to_owned());
    db.execute(
        &format!(
            "INSERT OR REPLACE INTO blacklisted_contacts(email,data)
             SELECT lower(email),{data} FROM contacts WHERE email=?1 COLLATE NOCASE"
        ),
        params![email],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn restore_archived(db: &Connection, email: &str, target: &str) -> Result<bool, String> {
    ensure_archive(db)?;
    let data: Option<String> = db
        .query_row(
            "SELECT data FROM blacklisted_contacts WHERE email=?1",
            params![email],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    let Some(data) = data else {
        return Ok(false);
    };
    let saved: serde_json::Value =
        serde_json::from_str(&data).map_err(|error| error.to_string())?;
    let columns = crate::schema::table_columns(db, "contacts")?
        .into_iter()
        .filter(|column| column != "macroarea" && !saved[column.as_str()].is_null())
        .filter(|column| column != "organization_id" && column != "taxonomy_version_id")
        .collect::<Vec<_>>();
    let values = columns
        .iter()
        .map(|column| format!("json_extract(?1,'$.{column}')"))
        .collect::<Vec<_>>();
    db.execute(
        &format!(
            "INSERT INTO contacts({}) VALUES({})",
            columns.join(","),
            values.join(",")
        ),
        params![data],
    )
    .map_err(|error| error.to_string())?;
    let id = saved["id"].as_str().unwrap_or_default();
    rename_contact(db, id, target)?;
    db.execute(
        "DELETE FROM blacklisted_contacts WHERE email=?1",
        params![email],
    )
    .map(|_| true)
    .map_err(|error| error.to_string())
}

fn restore_from_sources(db: &Connection, email: &str, target: &str) -> Result<bool, String> {
    let (local, domain, tld) = email_parts(target);
    let field = |name: &str| {
        format!(
            "(SELECT nullif(nullif(trim(value),''),'null') FROM json_each(sr.raw_context)
              WHERE lower(key)='{name}' LIMIT 1)"
        )
    };
    db.execute(
        &format!(
            "INSERT INTO contacts(id,email,email_local_part,email_domain,email_tld,
                email_comparison_key,raw_email,status,routing_status,validation_notes,source_file,
                category,subcategory,organization_name,denomination,person_name,role,department,
                address,postal_code,official_code,source_url,comune,provincia,regione,
                first_seen_at,last_seen_at)
             SELECT ?2,?3,?4,?5,?6,?3,ec.raw_email,'valid','routing_ok','[]',
                coalesce(i.file_name,'recupero'),coalesce(ec.category,'Varie'),ec.subcategory,
                ec.organization_name,ec.denomination,ec.person_name,ec.role,ec.department,
                ec.address,ec.postal_code,ec.official_code,ec.source_url,{},{},{},
                ec.first_seen_at,ec.last_seen_at
             FROM email_candidates ec
             LEFT JOIN source_rows sr ON sr.id=ec.source_row_id
             LEFT JOIN imports i ON i.id=sr.import_id
             WHERE ec.canonical_email=?1 COLLATE NOCASE
             ORDER BY length(coalesce(sr.raw_context,'')) DESC LIMIT 1",
            field("comune"),
            field("provincia"),
            field("regione"),
        ),
        params![email, crate::new_contact_id(), target, local, domain, tld],
    )
    .map(|added| added > 0)
    .map_err(|error| error.to_string())
}

pub(crate) fn recover_blacklisted(db: &Connection) -> Result<usize, String> {
    let mut recovered = 0;
    for (email, _) in rows(
        db,
        &format!("SELECT normalized_email,source_file FROM blacklist WHERE {MAILBOX_GONE}"),
    )? {
        let Some(target) = repaired_address(&email) else {
            continue;
        };
        if is_free(db, &target)?
            && (restore_archived(db, &email, &target)?
                || restore_from_sources(db, &email, &target)?)
        {
            recovered += 1;
        }
    }
    Ok(recovered)
}

pub(crate) fn restore_removed(db: &Connection, email: &str) -> Result<(), String> {
    if is_free(db, email)? && restore_archived(db, email, email)? {
        crate::email_verify::ensure_checks(db)?;
        db.execute("DELETE FROM email_checks WHERE email=?1", params![email])
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(crate) fn migrate_repair_addresses(db: &Connection) -> Result<(), String> {
    repair_contacts(db, "WHERE 1=1")?;
    recover_blacklisted(db).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(db: &Connection, id: &str, email: &str) {
        let (local, domain, tld) = email_parts(email);
        db.execute(
            "INSERT INTO contacts(id,email,email_local_part,email_domain,email_tld,
                email_comparison_key,status,validation_notes,source_file,category,comune)
             VALUES(?1,?2,?3,?4,?5,?2,'valid','[]','f.csv','Istruzione','Cesenatico')",
            params![id, email, local, domain, tld],
        )
        .unwrap();
    }

    fn contacts(db: &Connection) -> Vec<(String, String)> {
        rows(
            db,
            "SELECT email,coalesce(comune,'') FROM contacts ORDER BY email",
        )
        .unwrap()
    }

    fn suppress(db: &mut Connection, email: &str, note: &str, source: &str) {
        crate::email_campaigns::record_suppressions(
            db,
            &[(email.to_owned(), note.to_owned())],
            source,
        )
        .unwrap();
    }

    #[test]
    fn obvious_mistakes_have_one_correction() {
        for (wrong, right) in [
            ("RMIC883008@struzione.it", "rmic883008@istruzione.it"),
            ("primolevi.pl@ibero.it", "primolevi.pl@libero.it"),
            ("e-mailangela60@gmail.com", "angela60@gmail.com"),
            ("-claudiaadamo@hotmail.com", "claudiaadamo@hotmail.com"),
            ("mail%3a8rgt.gemona@ana.it", "8rgt.gemona@ana.it"),
            ("0803141265info@contactitalia.it", "info@contactitalia.it"),
            ("20luic848009@istruzione.it", "luic848009@istruzione.it"),
            (
                "0871961126-chic81300t@istruzione.it",
                "chic81300t@istruzione.it",
            ),
        ] {
            assert_eq!(repaired_address(wrong).as_deref(), Some(right));
        }
        for hopeless in [
            "a@gmail.com",
            "004008@istruzione.it",
            "nome_cognome@gmail.com",
            "esempio@esempio.com",
            "-@studenti.it",
            "spic81600t@istruzione.it",
        ] {
            assert_eq!(repaired_address(hopeless), None, "{hopeless}");
        }
    }

    #[test]
    fn contacts_are_corrected_unless_the_right_address_is_taken() {
        let mut db = crate::test_support::migrated_db();
        suppress(&mut db, "fermato@libero.it", "no", "blacklist.csv");
        for (id, email) in [
            ("a", "rmic883008@struzione.it"),
            ("b", "scuola@ibero.it"),
            ("c", "scuola@libero.it"),
            ("d", "fermato@ibero.it"),
        ] {
            add(&db, id, email);
        }
        tidy_contacts(&db, "WHERE 1=1").unwrap();
        let emails: Vec<String> = contacts(&db).into_iter().map(|(email, _)| email).collect();
        assert_eq!(
            emails,
            [
                "fermato@ibero.it",
                "rmic883008@istruzione.it",
                "scuola@ibero.it",
                "scuola@libero.it"
            ]
        );
    }

    #[test]
    fn only_missing_mailboxes_are_recovered_from_the_blacklist() {
        let mut db = crate::test_support::migrated_db();
        for (id, email, note, source) in [
            ("a", "uno@ibero.it", "Casella inesistente", "verifica"),
            (
                "b",
                "due@ibero.it",
                "Indirizzo inesistente (bounce permanente) su Nightmail",
                "nightmail",
            ),
            ("c", "tre@ibero.it", "Disiscritto da Nightmail", "nightmail"),
            ("d", "quattro@ibero.it", "", "blacklist.csv"),
        ] {
            add(&db, id, email);
            suppress(&mut db, email, note, source);
        }
        assert!(contacts(&db).is_empty());
        assert_eq!(recover_blacklisted(&db).unwrap(), 2);
        assert_eq!(recover_blacklisted(&db).unwrap(), 0);
        let place = "Cesenatico".to_owned();
        assert_eq!(
            contacts(&db),
            [
                ("due@libero.it".to_owned(), place.clone()),
                ("uno@libero.it".to_owned(), place),
            ]
        );
        let blocked: i64 = db
            .query_row("SELECT count(*) FROM blacklist", [], |row| row.get(0))
            .unwrap();
        assert_eq!(blocked, 4);
    }

    #[test]
    fn contacts_deleted_by_older_versions_come_back_from_their_sources() {
        let mut db = crate::test_support::migrated_db();
        db.execute_batch(
            r#"INSERT INTO imports(id,file_name,relative_path,file_hash,status,parsed_rows,contacts_found,imported_at)
                VALUES('i','Scuole.txt','Scuole.txt','h','completed',1,1,'now');
               INSERT INTO source_rows(id,import_id,row_number,raw_context,created_at)
                VALUES('r','i',1,'{"Comune":"Roma","Regione":"Lazio","provincia":"null"}','now');
               INSERT INTO email_candidates(id,source_row_id,raw_email,canonical_email,comparison_key,
                    category,first_seen_at,last_seen_at)
                VALUES('e','r','rmic883008@struzione.it','rmic883008@struzione.it',
                    'rmic883008@struzione.it','Istruzione','2026-08-20','2026-08-20');"#,
        )
        .unwrap();
        suppress(&mut db, "rmic883008@struzione.it", "x", "verifica");
        assert_eq!(recover_blacklisted(&db).unwrap(), 1);
        let found: (String, String, String, Option<String>, String) = db
            .query_row(
                "SELECT email,comune,macroarea,provincia,source_file FROM contacts WHERE is_exportable=1",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(
            found,
            (
                "rmic883008@istruzione.it".to_owned(),
                "Roma".to_owned(),
                "Centro".to_owned(),
                None,
                "Scuole.txt".to_owned()
            )
        );
    }

    #[test]
    fn removing_a_missing_mailbox_from_the_blacklist_brings_its_contact_back() {
        let mut db = crate::test_support::migrated_db();
        add(&db, "a", "scuola@libero.it");
        suppress(&mut db, "scuola@libero.it", "x", "verifica");
        assert!(contacts(&db).is_empty());
        crate::blacklist::remove_blacklist_email(&db, "scuola@libero.it").unwrap();
        assert_eq!(
            contacts(&db),
            [("scuola@libero.it".to_owned(), "Cesenatico".to_owned())]
        );
    }
}
