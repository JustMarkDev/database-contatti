use crate::database::{open_db, reset_database_runtime};
use crate::schema::migrate_database;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use tauri::Manager;
use zip::ZipArchive;

const MAX_RESTORE_BYTES: u64 = 32 * 1024 * 1024 * 1024;
const ZSTD_LEVEL: i32 = 3;
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const ZIP_MAGIC: [u8; 2] = *b"PK";
const IO_BUFFER: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackupFormat {
    Zstd,
    Zip,
    Raw,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct BackupReport {
    pub path: String,
    pub size_bytes: u64,
    pub contact_count: usize,
    pub blacklist_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RestoreReport {
    pub contact_count: usize,
    pub blacklist_count: usize,
    pub candidates_count: usize,
}

#[tauri::command]
pub(crate) async fn export_database_backup(
    app: tauri::AppHandle,
    destination_path: String,
) -> Result<BackupReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = data_dir(&app)?;
        let db = open_db(&app)?;
        export_database_backup_impl(&db, &dir, &destination_path)
    })
    .await
    .map_err(|e| format!("Esportazione interrotta: {e}"))?
}

#[tauri::command]
pub(crate) async fn import_database_backup(
    app: tauri::AppHandle,
    source_path: String,
) -> Result<RestoreReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = data_dir(&app)?;
        {
            let db = open_db(&app)?;
            if let Some(busy) = operation_in_progress(&db)? {
                return Err(format!(
                    "Impossibile ripristinare mentre è in corso: {busy}. Attendere o annullare l'operazione."
                ));
            }
        }
        reset_database_runtime();
        let result = import_database_backup_impl(&dir, &source_path);
        let reopened = open_db(&app);
        let report = result?;
        reopened?;
        Ok(report)
    })
    .await
    .map_err(|e| format!("Importazione interrotta: {e}"))?
}

fn data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map_err(|err| format!("Cartella dati non disponibile: {err}"))
}

pub(crate) fn operation_in_progress(db: &Connection) -> Result<Option<&'static str>, String> {
    if crate::imports::import_running() {
        return Ok(Some("un'importazione"));
    }
    if crate::lead_crawl::crawl_running() {
        return Ok(Some("una ricerca contatti"));
    }
    let active = |sql: &str| -> Result<bool, String> {
        db.query_row(sql, [], |row| row.get::<_, bool>(0))
            .map_err(|e| e.to_string())
    };
    if active(
        "SELECT EXISTS(SELECT 1 FROM ai_classification_runs WHERE status IN ('running','pausing'))",
    )? {
        return Ok(Some("un'esecuzione IA"));
    }
    Ok(None)
}

const SECRET_SETTINGS: [&str; 4] = [
    crate::ai_subq::SUBQ_SETTINGS_KEY,
    crate::ai_subq::LEGACY_TYPESAFE_SETTINGS_KEY,
    crate::contextdev::SETTINGS_KEY,
    crate::email_campaigns::KEY_SETTING,
];

fn strip_secrets(path: &Path) -> Result<(), String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    for key in SECRET_SETTINGS {
        conn.execute("DELETE FROM app_settings WHERE key=?1", [key])
            .map_err(|e| format!("Impossibile rimuovere le chiavi API dal backup: {e}"))?;
    }
    Ok(())
}

fn carry_over_secrets(from_live: &Path, into: &Path) {
    let Ok(old) =
        Connection::open_with_flags(from_live, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return;
    };
    let Ok(new) = Connection::open(into) else {
        return;
    };
    for key in SECRET_SETTINGS {
        let row = old.query_row(
            "SELECT value,updated_at FROM app_settings WHERE key=?1",
            [key],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        );
        if let Ok((value, updated_at)) = row {
            let _ = new.execute(
                "INSERT INTO app_settings(key,value,updated_at) VALUES(?1,?2,?3)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",
                rusqlite::params![key, value, updated_at],
            );
        }
    }
}

fn is_plain_path(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        ["sqlite3", "sqlite", "db"]
            .iter()
            .any(|plain| ext.eq_ignore_ascii_case(plain))
    })
}

fn detect_format(path: &Path) -> Result<BackupFormat, String> {
    let mut head = [0_u8; 4];
    let read = File::open(path)
        .and_then(|mut file| file.read(&mut head))
        .map_err(|e| format!("Impossibile leggere il file di backup: {e}"))?;
    Ok(if read >= 4 && head == ZSTD_MAGIC {
        BackupFormat::Zstd
    } else if read >= 2 && head[..2] == ZIP_MAGIC {
        BackupFormat::Zip
    } else {
        BackupFormat::Raw
    })
}

fn count(db: &Connection, sql: &str) -> usize {
    db.query_row(sql, [], |row| row.get::<_, i64>(0))
        .map_or(0, |value| value as usize)
}

pub(crate) fn export_database_backup_impl(
    db: &Connection,
    dir: &Path,
    destination_path: &str,
) -> Result<BackupReport, String> {
    let dest_path = PathBuf::from(destination_path);
    let parent = match dest_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    std::fs::create_dir_all(&parent)
        .map_err(|e| format!("Impossibile creare la cartella di destinazione: {e}"))?;
    let name = dest_path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| "Nome file di esportazione non valido".to_owned())?;
    let partial = parent.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4()));

    let contact_count = count(
        db,
        "SELECT COUNT(*) FROM contacts WHERE status='valid' AND coalesce(suppression_status,'active')='active'",
    );
    let blacklist_count = count(db, "SELECT COUNT(*) FROM blacklist");

    let written = if is_plain_path(&dest_path) {
        snapshot_database(db, &partial)
    } else {
        write_compressed_backup(db, dir, &partial)
    };
    let published = written.and_then(|()| {
        std::fs::rename(&partial, &dest_path)
            .map_err(|e| format!("Impossibile scrivere il file di destinazione: {e}"))
    });
    if let Err(error) = published {
        let _ = std::fs::remove_file(&partial);
        return Err(error);
    }

    let size_bytes = std::fs::metadata(&dest_path).map(|m| m.len()).unwrap_or(0);
    Ok(BackupReport {
        path: dest_path.to_string_lossy().to_string(),
        size_bytes,
        contact_count,
        blacklist_count,
    })
}

fn snapshot_database(db: &Connection, target: &Path) -> Result<(), String> {
    let result = (|| {
        let mut snapshot = Connection::open(target)
            .map_err(|e| format!("Impossibile creare lo snapshot del database: {e}"))?;
        {
            let backup = rusqlite::backup::Backup::new(db, &mut snapshot)
                .map_err(|e| format!("Errore durante la creazione dello snapshot: {e}"))?;
            loop {
                match backup
                    .step(-1)
                    .map_err(|e| format!("Errore durante la creazione dello snapshot: {e}"))?
                {
                    rusqlite::backup::StepResult::Done => break,
                    _ => std::thread::sleep(std::time::Duration::from_millis(250)),
                }
            }
        }
        snapshot
            .query_row("PRAGMA journal_mode=DELETE", [], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|e| format!("Errore durante la finalizzazione dello snapshot: {e}"))?;
        drop(snapshot);
        strip_secrets(target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(target);
    }
    result
}

fn write_compressed_backup(db: &Connection, dir: &Path, out_path: &Path) -> Result<(), String> {
    let snapshot = dir.join(format!("backup_temp_{}.sqlite3", uuid::Uuid::new_v4()));
    let result = snapshot_database(db, &snapshot).and_then(|()| {
        let source = File::open(&snapshot)
            .map_err(|e| format!("Impossibile leggere file temporaneo: {e}"))?;
        let target = File::create(out_path)
            .map_err(|e| format!("Impossibile creare il file di backup {out_path:?}: {e}"))?;
        let mut encoder = zstd::stream::write::Encoder::new(
            BufWriter::with_capacity(IO_BUFFER, target),
            ZSTD_LEVEL,
        )
        .map_err(|e| format!("Errore avvio compressione: {e}"))?;
        encoder
            .include_checksum(true)
            .map_err(|e| format!("Errore avvio compressione: {e}"))?;
        let workers = std::thread::available_parallelism().map_or(1, |count| count.get() as u32);
        encoder
            .multithread(workers)
            .map_err(|e| format!("Errore avvio compressione: {e}"))?;
        std::io::copy(
            &mut BufReader::with_capacity(IO_BUFFER, source),
            &mut encoder,
        )
        .map_err(|e| format!("Errore di compressione: {e}"))?;
        let mut finished = encoder
            .finish()
            .map_err(|e| format!("Errore finalizzazione backup: {e}"))?;
        finished
            .flush()
            .map_err(|e| format!("Errore scrittura backup: {e}"))
    });
    let _ = std::fs::remove_file(&snapshot);
    result
}

fn copy_limited(reader: impl Read, target: &Path) -> Result<(), String> {
    let mut out_file =
        File::create(target).map_err(|e| format!("Impossibile estrarre il database: {e}"))?;
    let written = std::io::copy(
        &mut BufReader::with_capacity(IO_BUFFER, reader).take(MAX_RESTORE_BYTES + 1),
        &mut BufWriter::with_capacity(IO_BUFFER, &mut out_file),
    )
    .map_err(|e| format!("Errore durante l'estrazione: {e}"))?;
    if written > MAX_RESTORE_BYTES {
        return Err("Il database nel backup supera il limite di dimensione.".to_owned());
    }
    Ok(())
}

fn extract_database(source_path: &Path, target: &Path) -> Result<BackupFormat, String> {
    let format = detect_format(source_path)?;
    match format {
        BackupFormat::Raw => {
            std::fs::copy(source_path, target)
                .map_err(|e| format!("Impossibile copiare il database sorgente: {e}"))?;
        }
        BackupFormat::Zstd => {
            let file = File::open(source_path)
                .map_err(|e| format!("Impossibile aprire il backup: {e}"))?;
            let decoder = zstd::stream::read::Decoder::new(file)
                .map_err(|e| format!("Backup non valido: {e}"))?;
            copy_limited(decoder, target)
                .map_err(|e| format!("{e} (backup incompleto o danneggiato?)"))?;
        }
        BackupFormat::Zip => extract_zip_database(source_path, target)?,
    }
    Ok(format)
}

fn extract_zip_database(source_path: &Path, target: &Path) -> Result<(), String> {
    let zip_file =
        File::open(source_path).map_err(|e| format!("Impossibile aprire l'archivio ZIP: {e}"))?;
    let mut archive = ZipArchive::new(BufReader::new(zip_file))
        .map_err(|e| format!("Archivio ZIP non valido: {e}"))?;
    if archive.is_empty() {
        return Err("L'archivio ZIP è vuoto.".to_string());
    }

    let mut target_index = 0;
    for i in 0..archive.len() {
        if let Ok(file) = archive.by_index(i) {
            let Ok(name) = file.name() else { continue };
            let name = name.to_lowercase();
            if name == "contatti.sqlite3" || name.ends_with("/contatti.sqlite3") {
                target_index = i;
                break;
            }
            if name.ends_with(".sqlite3") || name.ends_with(".db") {
                target_index = i;
            }
        }
    }

    let file_in_zip = archive
        .by_index(target_index)
        .map_err(|e| format!("Impossibile leggere il file dall'archivio: {e}"))?;
    copy_limited(file_in_zip, target)
}

fn verify_database(path: &Path, format: BackupFormat) -> Result<RestoreReport, String> {
    let mut conn = Connection::open(path)
        .map_err(|e| format!("Impossibile aprire il file di database ripristinato: {e}"))?;
    if format == BackupFormat::Zstd {
        conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |row| {
            row.get::<_, i64>(0)
        })
        .map_err(|e| format!("Database non valido: {e}"))?;
    } else {
        let check: String = conn
            .query_row("PRAGMA quick_check(1);", [], |row| row.get(0))
            .map_err(|e| format!("Controllo integrità fallito: {e}"))?;
        if !check.eq_ignore_ascii_case("ok") {
            return Err(format!("Database corrotto: {check}"));
        }
    }
    migrate_database(&mut conn, Some(path), false).map_err(|e| {
        format!("Impossibile applicare le migrazioni al database ripristinato: {e}")
    })?;
    Ok(RestoreReport {
        contact_count: count(
            &conn,
            "SELECT COUNT(*) FROM contacts WHERE status='valid' AND coalesce(suppression_status,'active')='active'",
        ),
        blacklist_count: count(&conn, "SELECT COUNT(*) FROM blacklist"),
        candidates_count: count(&conn, "SELECT COUNT(*) FROM email_candidates"),
    })
}

const LIVE_SUFFIXES: [&str; 3] = ["", "-wal", "-shm"];

fn live_path(dir: &Path, suffix: &str, previous: bool) -> PathBuf {
    let tag = if previous { ".pre-restore" } else { "" };
    dir.join(format!("contatti.sqlite3{tag}{suffix}"))
}

fn swap_live_database(dir: &Path, verified: &Path) -> Result<(), String> {
    for suffix in LIVE_SUFFIXES {
        let _ = std::fs::remove_file(live_path(dir, suffix, true));
    }
    for suffix in LIVE_SUFFIXES {
        let live = live_path(dir, suffix, false);
        if live.exists() {
            std::fs::rename(&live, live_path(dir, suffix, true))
                .map_err(|e| format!("Impossibile conservare il database attivo: {e}"))?;
        }
    }
    if let Err(error) = std::fs::rename(verified, live_path(dir, "", false)) {
        for suffix in LIVE_SUFFIXES {
            let previous = live_path(dir, suffix, true);
            if previous.exists() {
                let _ = std::fs::rename(previous, live_path(dir, suffix, false));
            }
        }
        return Err(format!(
            "Impossibile sostituire il database attivo: {error}"
        ));
    }
    Ok(())
}

pub(crate) fn import_database_backup_impl(
    dir: &Path,
    source_path_str: &str,
) -> Result<RestoreReport, String> {
    let source_path = PathBuf::from(source_path_str);
    if !source_path.exists() {
        return Err(format!(
            "Il file specificato non esiste: {}",
            source_path.display()
        ));
    }
    std::fs::create_dir_all(dir)
        .map_err(|err| format!("Impossibile creare cartella dati {dir:?}: {err}"))?;

    let temp_import_path = dir.join(format!("import_temp_{}.sqlite3", uuid::Uuid::new_v4()));
    let outcome = extract_database(&source_path, &temp_import_path)
        .and_then(|format| verify_database(&temp_import_path, format))
        .and_then(|report| {
            carry_over_secrets(&live_path(dir, "", false), &temp_import_path);
            swap_live_database(dir, &temp_import_path).map(|()| report)
        });
    if outcome.is_err() {
        let _ = std::fs::remove_file(&temp_import_path);
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_sample_db(path: &Path, email: &str) {
        let conn = crate::test_support::migrated_db_at(path);
        conn.execute(
            "INSERT INTO contacts (
                id, email, email_local_part, email_domain,
                email_tld, status, validation_notes, source_file, category, contact_kind, paese,
                classification_method, classification_confidence
             ) VALUES (
                'test-id-1', ?1,
                'mario.rossi', 'example.test', '.test', 'valid', '[]', 'test.csv', 'Altro', 'ente_pubblico',
                'Italia', 'rules', 1.0
             )",
            [email],
        )
        .expect("insert contact");
        conn.execute(
            "INSERT INTO blacklist (
                normalized_email, source_file, imported_at, note
             ) VALUES (
                'spam@example.test', 'blacklist.csv', '2026-01-01T00:00:00Z', 'test'
             )",
            [],
        )
        .expect("insert blacklist");
    }

    fn work_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("test_{tag}_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create work_dir");
        dir
    }

    fn email_in(path: &Path) -> String {
        Connection::open(path)
            .expect("open")
            .query_row("SELECT email FROM contacts", [], |r| r.get(0))
            .expect("email")
    }

    #[test]
    fn compressed_export_and_restore_round_trip_keeps_the_previous_database() {
        let source = work_dir("backup_source");
        let live = work_dir("backup_live");
        create_sample_db(&source.join("contatti.sqlite3"), "nuovo@example.test");
        create_sample_db(&live.join("contatti.sqlite3"), "vecchio@example.test");

        let db = Connection::open(source.join("contatti.sqlite3")).expect("open");
        let zip = source.join("backup.sqlite3.zst");
        let report =
            export_database_backup_impl(&db, &source, zip.to_str().unwrap()).expect("export");
        assert_eq!(detect_format(&zip).unwrap(), BackupFormat::Zstd);
        assert_eq!((report.contact_count, report.blacklist_count), (1, 1));
        drop(db);
        assert_eq!(
            std::fs::read_dir(&source).unwrap().count(),
            2,
            "no temp files left"
        );

        let restored = import_database_backup_impl(&live, zip.to_str().unwrap()).expect("restore");
        assert_eq!(restored.contact_count, 1);
        assert_eq!(
            email_in(&live.join("contatti.sqlite3")),
            "nuovo@example.test"
        );
        assert_eq!(
            email_in(&live.join("contatti.sqlite3.pre-restore")),
            "vecchio@example.test"
        );
    }

    #[test]
    fn legacy_zip_backups_still_restore() {
        let source = work_dir("legacy_zip_source");
        let live = work_dir("legacy_zip_live");
        create_sample_db(&source.join("contatti.sqlite3"), "zip@example.test");
        create_sample_db(&live.join("contatti.sqlite3"), "vecchio@example.test");
        let zip_path = source.join("legacy.zip");
        {
            let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            zip.start_file(
                "contatti.sqlite3",
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )
            .unwrap();
            zip.write_all(&std::fs::read(source.join("contatti.sqlite3")).unwrap())
                .unwrap();
            zip.finish().unwrap();
        }
        assert_eq!(detect_format(&zip_path).unwrap(), BackupFormat::Zip);
        import_database_backup_impl(&live, zip_path.to_str().unwrap()).unwrap();
        assert_eq!(email_in(&live.join("contatti.sqlite3")), "zip@example.test");
    }

    #[test]
    fn truncated_compressed_backup_is_rejected_and_leaves_live_untouched() {
        let source = work_dir("truncated_source");
        let live = work_dir("truncated_live");
        create_sample_db(&source.join("contatti.sqlite3"), "nuovo@example.test");
        create_sample_db(&live.join("contatti.sqlite3"), "vecchio@example.test");
        let db = Connection::open(source.join("contatti.sqlite3")).unwrap();
        let backup = source.join("backup.sqlite3.zst");
        export_database_backup_impl(&db, &source, backup.to_str().unwrap()).unwrap();
        let bytes = std::fs::read(&backup).unwrap();
        std::fs::write(&backup, &bytes[..bytes.len() - 8]).unwrap();

        assert!(import_database_backup_impl(&live, backup.to_str().unwrap()).is_err());
        assert_eq!(
            email_in(&live.join("contatti.sqlite3")),
            "vecchio@example.test"
        );
    }

    #[test]
    fn compressed_backup_carries_no_api_keys() {
        let source = work_dir("zst_secrets");
        let path = source.join("contatti.sqlite3");
        create_sample_db(&path, "a@example.test");
        let db = Connection::open(&path).unwrap();
        db.execute(
            "INSERT INTO app_settings(key,value,updated_at) VALUES(?1,'segreta',1)",
            [crate::ai_subq::SUBQ_SETTINGS_KEY],
        )
        .unwrap();
        let backup = source.join("backup.sqlite3.zst");
        export_database_backup_impl(&db, &source, backup.to_str().unwrap()).unwrap();
        let restored = source.join("restored.sqlite3");
        extract_database(&backup, &restored).unwrap();
        let keys: i64 = Connection::open(&restored)
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM app_settings WHERE key=?1",
                [crate::ai_subq::SUBQ_SETTINGS_KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(keys, 0);
    }

    #[test]
    fn backups_carry_no_api_keys_and_restore_keeps_the_live_ones() {
        let source = work_dir("secrets_source");
        let live = work_dir("secrets_live");
        for (dir, key) in [(&source, "chiave-sorgente"), (&live, "chiave-attiva")] {
            let path = dir.join("contatti.sqlite3");
            create_sample_db(&path, "a@example.test");
            Connection::open(&path)
                .unwrap()
                .execute(
                    "INSERT INTO app_settings(key,value,updated_at) VALUES(?1,?2,1)",
                    rusqlite::params![crate::ai_subq::SUBQ_SETTINGS_KEY, key],
                )
                .unwrap();
            Connection::open(&path)
                .unwrap()
                .execute(
                    "INSERT INTO app_settings(key,value,updated_at) VALUES(?1,?2,1)",
                    rusqlite::params![crate::ai_subq::LEGACY_TYPESAFE_SETTINGS_KEY, key],
                )
                .unwrap();
        }
        let db = Connection::open(source.join("contatti.sqlite3")).unwrap();
        let backup = source.join("backup.sqlite3");
        export_database_backup_impl(&db, &source, backup.to_str().unwrap()).unwrap();
        let in_backup: i64 = Connection::open(&backup)
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM app_settings WHERE key IN (?1, ?2)",
                [
                    crate::ai_subq::SUBQ_SETTINGS_KEY,
                    crate::ai_subq::LEGACY_TYPESAFE_SETTINGS_KEY,
                ],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(in_backup, 0);

        import_database_backup_impl(&live, backup.to_str().unwrap()).unwrap();
        let kept: String = Connection::open(live.join("contatti.sqlite3"))
            .unwrap()
            .query_row(
                "SELECT value FROM app_settings WHERE key=?1",
                [crate::ai_subq::SUBQ_SETTINGS_KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, "chiave-attiva");
    }

    #[test]
    fn nightmail_key_stays_out_of_backups_and_survives_restore() {
        let set_key = |dir: &Path, value: &str| {
            let path = dir.join("contatti.sqlite3");
            create_sample_db(&path, "a@example.test");
            let db = Connection::open(&path).unwrap();
            db.execute(
                "INSERT INTO app_settings(key,value,updated_at) VALUES('nightmail_api_key',?1,1)",
                [value],
            )
            .unwrap();
            db
        };
        let read_keys = |path: &Path| -> Vec<String> {
            Connection::open(path)
                .unwrap()
                .prepare("SELECT value FROM app_settings WHERE key='nightmail_api_key'")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let source = work_dir("nightmail_source");
        let db = set_key(&source, "chiave-sorgente");
        for name in ["backup.sqlite3", "backup.sqlite3.zst"] {
            let live = work_dir(&format!("nightmail_live_{name}"));
            drop(set_key(&live, "chiave-attiva"));
            let backup = source.join(name);
            export_database_backup_impl(&db, &source, backup.to_str().unwrap()).unwrap();
            let extracted = source.join(format!("{name}.extracted"));
            if name.ends_with(".zst") {
                extract_database(&backup, &extracted).unwrap();
            } else {
                std::fs::copy(&backup, &extracted).unwrap();
            }
            assert!(read_keys(&extracted).is_empty(), "{name}");

            import_database_backup_impl(&live, backup.to_str().unwrap()).unwrap();
            assert_eq!(
                read_keys(&live.join("contatti.sqlite3")),
                ["chiave-attiva"],
                "{name}"
            );
        }
    }

    #[test]
    fn corrupt_restore_leaves_live_database_untouched() {
        let live = work_dir("corrupt_live");
        create_sample_db(&live.join("contatti.sqlite3"), "vecchio@example.test");
        let fake = live.join("fake.sqlite3");
        std::fs::write(&fake, b"This is not a sqlite database file").expect("write fake");

        let error = import_database_backup_impl(&live, fake.to_str().unwrap()).unwrap_err();
        assert!(!error.is_empty());
        assert_eq!(
            email_in(&live.join("contatti.sqlite3")),
            "vecchio@example.test"
        );
        let leftovers: Vec<_> = std::fs::read_dir(&live)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("import_temp_"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn export_replaces_an_existing_backup_without_leftovers() {
        let dir = work_dir("export_replace");
        create_sample_db(&dir.join("contatti.sqlite3"), "a@example.test");
        let db = Connection::open(dir.join("contatti.sqlite3")).expect("open");
        let dest = dir.join("backup.sqlite3");
        std::fs::write(&dest, b"previous backup").expect("seed");
        export_database_backup_impl(&db, &dir, dest.to_str().unwrap()).expect("export");
        assert_eq!(email_in(&dest), "a@example.test");
        let temp: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp")
            })
            .collect();
        assert!(temp.is_empty());
    }
}
