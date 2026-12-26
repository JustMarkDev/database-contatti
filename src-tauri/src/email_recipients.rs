use crate::open_db;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 50 * 1024 * 1024;
const MAX_RECIPIENTS: usize = 500_000;
const MAX_NAME_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecipientList {
    pub(crate) id: String,
    pub(crate) name: String,
    #[serde(default = "enabled")]
    pub(crate) skip_recent: bool,
}

fn enabled() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecipientCounts {
    pub(crate) uploaded: usize,
    pub(crate) blacklisted: usize,
    pub(crate) pec: usize,
    pub(crate) recent: usize,
    pub(crate) in_database: usize,
}

struct Recipient {
    email: String,
    is_pec: bool,
}

pub(crate) fn ensure_tables(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS email_recipient_lists (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            created_at TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS email_recipient_list_items (
            list_id TEXT NOT NULL,
            email TEXT NOT NULL,
            position INTEGER NOT NULL,
            is_pec INTEGER NOT NULL,
            PRIMARY KEY (list_id, email)
         ) WITHOUT ROWID;",
    )
    .map_err(|error| error.to_string())
}

const BLOCKED: &str = "items.email IN (SELECT normalized_email FROM blacklist)";

fn recent() -> String {
    format!(
        "items.email IN (SELECT email FROM email_campaign_sends \
         WHERE launched_at IS NOT NULL AND launched_at >= datetime('now','-{} days'))",
        crate::email_campaigns::RECENT_DAYS
    )
}

fn allowed(include_pec: bool) -> &'static str {
    if include_pec { "1=1" } else { "items.is_pec=0" }
}

fn count(db: &Connection, list: &RecipientList, condition: &str) -> Result<usize, String> {
    db.query_row(
        &format!(
            "SELECT COUNT(*) FROM email_recipient_list_items AS items WHERE items.list_id=?1 AND {condition}"
        ),
        params![list.id],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count.max(0) as usize)
    .map_err(|error| error.to_string())
}

pub(crate) fn recipient_counts(
    db: &Connection,
    list: &RecipientList,
    include_pec: bool,
) -> Result<RecipientCounts, String> {
    ensure_tables(db)?;
    crate::email_campaigns::ensure_send_log(db)?;
    let in_database = db
        .query_row(
            "SELECT COUNT(DISTINCT lower(contacts.email)) FROM contacts WHERE lower(contacts.email) IN \
             (SELECT email FROM email_recipient_list_items WHERE list_id=?1)",
            params![list.id],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|error| error.to_string())?
        .max(0) as usize;
    Ok(RecipientCounts {
        uploaded: count(db, list, "1=1")?,
        blacklisted: count(db, list, BLOCKED)?,
        pec: count(db, list, &format!("items.is_pec=1 AND NOT {BLOCKED}"))?,
        recent: count(
            db,
            list,
            &format!(
                "{} AND NOT {BLOCKED} AND {}",
                allowed(include_pec),
                recent()
            ),
        )?,
        in_database,
    })
}

fn ensure_known(db: &Connection, list: &RecipientList) -> Result<(), String> {
    ensure_tables(db)?;
    let known = db
        .query_row(
            "SELECT 1 FROM email_recipient_lists WHERE id=?1",
            params![list.id],
            |_| Ok(()),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .is_some();
    if !known {
        return Err(format!(
            "L'elenco «{}» non è più disponibile: caricalo di nuovo.",
            list.name
        ));
    }
    Ok(())
}

pub(crate) fn recipient_emails(
    db: &Connection,
    list: &RecipientList,
    include_pec: bool,
) -> Result<Vec<String>, String> {
    ensure_known(db, list)?;
    crate::email_campaigns::ensure_send_log(db)?;
    let recent = recent();
    let skip = if list.skip_recent {
        format!(" AND NOT {recent}")
    } else {
        String::new()
    };
    let mut statement = db
        .prepare(&format!(
            "SELECT items.email FROM email_recipient_list_items AS items \
             WHERE items.list_id=?1 AND {} AND NOT {BLOCKED}{skip} \
             ORDER BY {recent}, items.position",
            allowed(include_pec)
        ))
        .map_err(|error| error.to_string())?;
    statement
        .query_map(params![list.id], |row| row.get(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<String>, _>>()
        .map_err(|error| error.to_string())
}

fn save_list(
    db: &mut Connection,
    name: &str,
    recipients: &[Recipient],
) -> Result<RecipientList, String> {
    ensure_tables(db)?;
    let joined = recipients
        .iter()
        .map(|recipient| format!("{}{}", recipient.email, u8::from(recipient.is_pec)))
        .collect::<Vec<_>>()
        .join("\n");
    let id = crate::imports::sha256_hex(joined.as_bytes());
    let tx = db.transaction().map_err(|error| error.to_string())?;
    tx.execute(
        "INSERT INTO email_recipient_lists(id,name,created_at) VALUES(?1,?2,?3) \
         ON CONFLICT(id) DO UPDATE SET name=excluded.name",
        params![id, name, chrono::Utc::now().to_rfc3339()],
    )
    .map_err(|error| error.to_string())?;
    {
        let mut statement = tx
            .prepare(
                "INSERT OR IGNORE INTO email_recipient_list_items(list_id,email,position,is_pec) \
                 VALUES(?1,?2,?3,?4)",
            )
            .map_err(|error| error.to_string())?;
        for (position, recipient) in recipients.iter().enumerate() {
            statement
                .execute(params![
                    id,
                    recipient.email,
                    position as i64,
                    recipient.is_pec
                ])
                .map_err(|error| error.to_string())?;
        }
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(RecipientList {
        id,
        name: name.to_owned(),
        skip_recent: true,
    })
}

fn read_recipients(path: &Path) -> Result<Vec<Recipient>, String> {
    let size = std::fs::metadata(path)
        .map_err(|error| error.to_string())?
        .len();
    if size > MAX_BYTES {
        return Err("Elenco troppo grande: massimo 50 MB per file.".to_owned());
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let parsed = if matches!(extension.as_str(), "pdf" | "docx") {
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        let text = crate::email_documents::document_text(&extension, &bytes)?;
        let mut file = crate::imports::import_file_entry(path, None)?;
        file.path = None;
        file.bytes = text.into_bytes();
        crate::parsing::parse_text(&file)?
    } else if crate::imports::is_supported_import_file(path) {
        crate::parsing::parse_file(&crate::imports::import_file_entry(path, None)?.load()?)?
    } else {
        return Err(
            "Formato non supportato: usa TXT, CSV, TSV, Excel, ODS, ODT, DOCX o PDF.".to_owned(),
        );
    };
    Ok(parsed
        .contacts
        .into_iter()
        .map(|contact| Recipient {
            email: contact.normalized_email.to_lowercase(),
            is_pec: contact.is_pec,
        })
        .filter(|recipient| crate::parsing::is_valid_email_syntax(&recipient.email))
        .collect())
}

fn stored_recipients(db: &Connection, list: &RecipientList) -> Result<Vec<Recipient>, String> {
    ensure_known(db, list)?;
    let mut statement = db
        .prepare(
            "SELECT email,is_pec FROM email_recipient_list_items WHERE list_id=?1 ORDER BY position",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map(params![list.id], |row| {
            Ok(Recipient {
                email: row.get(0)?,
                is_pec: row.get(1)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

fn joined_name(base: Option<&RecipientList>, name: String) -> String {
    let Some(base) = base else {
        return name;
    };
    if base.name.split(" + ").any(|part| part == name) {
        return base.name.clone();
    }
    let joined = format!("{} + {name}", base.name);
    if joined.chars().count() <= MAX_NAME_CHARS {
        joined
    } else {
        format!(
            "{}…",
            joined
                .chars()
                .take(MAX_NAME_CHARS - 1)
                .collect::<String>()
                .trim_end()
        )
    }
}

pub(crate) fn load_recipients(
    db: &mut Connection,
    paths: &[PathBuf],
    base: Option<&RecipientList>,
) -> Result<RecipientList, String> {
    let mut recipients = match base {
        Some(base) => stored_recipients(db, base)?,
        None => Vec::new(),
    };
    let known = recipients.len();
    let mut seen: HashSet<String> = recipients
        .iter()
        .map(|recipient| recipient.email.clone())
        .collect();
    let mut found = 0;
    for path in paths {
        let read = read_recipients(path)?;
        found += read.len();
        recipients.extend(
            read.into_iter()
                .filter(|recipient| seen.insert(recipient.email.clone())),
        );
    }
    if found == 0 {
        return Err("Nel file non c'è nessun indirizzo email valido.".to_owned());
    }
    if base.is_some() && recipients.len() == known {
        return Err("Questi indirizzi sono già tutti nell'elenco.".to_owned());
    }
    if recipients.len() > MAX_RECIPIENTS {
        return Err("Elenco troppo grande: massimo 500.000 indirizzi.".to_owned());
    }
    let name = match paths {
        [path] => path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Elenco".to_owned()),
        paths => format!("{} file", paths.len()),
    };
    let saved = save_list(db, &joined_name(base, name), &recipients)?;
    Ok(RecipientList {
        skip_recent: base.is_none_or(|base| base.skip_recent),
        ..saved
    })
}

#[tauri::command]
pub(crate) async fn load_email_recipients(
    app: tauri::AppHandle,
    paths: Vec<String>,
    base: Option<RecipientList>,
) -> Result<RecipientList, String> {
    crate::database::blocking(move || {
        let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        load_recipients(&mut *open_db(&app)?, &paths, base.as_ref())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let path = std::env::temp_dir().join(format!("recipients-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn uploaded_addresses_are_used_even_when_unknown_to_the_database() {
        let folder = folder();
        let csv = folder.join("risposte.csv");
        std::fs::write(
            &csv,
            "nome;email\nAnna;Anna@Nuovo.it\nBruno;bruno@nuovo.it\nAnna;anna@nuovo.it\nStop;stop@nuovo.it\nPec;ente@pec.it\n",
        )
        .unwrap();
        let txt = folder.join("altri.txt");
        std::fs::write(&txt, "carla@nuovo.it\nbruno@nuovo.it\nnon una email\n").unwrap();
        let mut db = crate::test_support::migrated_db();
        db.execute(
            "INSERT INTO blacklist(normalized_email,source_file,imported_at) VALUES('stop@nuovo.it','x','x')",
            [],
        )
        .unwrap();
        let list = load_recipients(&mut db, &[csv.clone(), txt], None).unwrap();
        assert_eq!(list.name, "2 file");
        assert_eq!(
            recipient_emails(&db, &list, false).unwrap(),
            vec!["anna@nuovo.it", "bruno@nuovo.it", "carla@nuovo.it"]
        );
        assert_eq!(
            recipient_counts(&db, &list, false).unwrap(),
            RecipientCounts {
                uploaded: 5,
                blacklisted: 1,
                pec: 1,
                recent: 0,
                in_database: 0,
            }
        );
        assert!(
            recipient_emails(&db, &list, true)
                .unwrap()
                .contains(&"ente@pec.it".to_owned())
        );
        let contacts: i64 = db
            .query_row("SELECT COUNT(*) FROM contacts", [], |row| row.get(0))
            .unwrap();
        assert_eq!(contacts, 0);

        crate::email_campaigns::record_attached(&db, "c1", &["anna@nuovo.it".to_owned()]).unwrap();
        crate::email_campaigns::mark_launched(&db, "c1").unwrap();
        assert_eq!(
            recipient_emails(&db, &list, false).unwrap(),
            vec!["bruno@nuovo.it", "carla@nuovo.it"]
        );
        let everyone = RecipientList {
            skip_recent: false,
            ..list
        };
        assert_eq!(
            recipient_emails(&db, &everyone, false).unwrap(),
            vec!["bruno@nuovo.it", "carla@nuovo.it", "anna@nuovo.it"]
        );
        assert_eq!(recipient_counts(&db, &everyone, false).unwrap().recent, 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn more_lists_can_be_added_to_the_first_one() {
        let folder = folder();
        let first = folder.join("uno.txt");
        let second = folder.join("due.txt");
        std::fs::write(&first, "anna@nuovo.it\nbruno@nuovo.it\n").unwrap();
        std::fs::write(&second, "bruno@nuovo.it\ncarla@nuovo.it\n").unwrap();
        let mut db = crate::test_support::migrated_db();
        let base = RecipientList {
            skip_recent: false,
            ..load_recipients(&mut db, std::slice::from_ref(&first), None).unwrap()
        };
        let both = load_recipients(&mut db, std::slice::from_ref(&second), Some(&base)).unwrap();
        assert_eq!(both.name, "uno.txt + due.txt");
        assert!(!both.skip_recent);
        assert_eq!(
            recipient_emails(&db, &both, false).unwrap(),
            vec!["anna@nuovo.it", "bruno@nuovo.it", "carla@nuovo.it"]
        );
        assert_eq!(recipient_emails(&db, &base, false).unwrap().len(), 2);
        assert!(load_recipients(&mut db, &[second], Some(&both)).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn lists_without_addresses_or_no_longer_stored_are_refused() {
        let folder = folder();
        let empty = folder.join("vuoto.txt");
        std::fs::write(&empty, "nessun indirizzo").unwrap();
        let image = folder.join("foto.png");
        std::fs::write(&image, "x").unwrap();
        let mut db = crate::test_support::migrated_db();
        assert!(load_recipients(&mut db, &[empty], None).is_err());
        assert!(load_recipients(&mut db, &[image], None).is_err());
        let missing = RecipientList {
            id: "manca".to_owned(),
            name: "vecchio.csv".to_owned(),
            skip_recent: true,
        };
        assert!(
            recipient_emails(&db, &missing, false)
                .unwrap_err()
                .contains("vecchio.csv")
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
