use rusqlite::{Connection, OpenFlags};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

const TEMPLATE_PREFIX: &str = "database-contatti-schema-template-";

enum Template {
    File(PathBuf),
    Memory(Mutex<Connection>),
}

fn build_migrated_connection() -> Connection {
    let mut db = Connection::open_in_memory().expect("template database");
    crate::schema::migrate_database(&mut db, None, false).expect("template schema");
    db
}

fn copy_into(source: &Connection, destination: &mut Connection) {
    let backup = rusqlite::backup::Backup::new(source, destination).expect("template backup");
    backup
        .run_to_completion(4096, Duration::from_millis(1), None)
        .expect("template backup");
}

fn template_path() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let metadata = std::fs::metadata(&executable).ok()?;
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let mut hasher = DefaultHasher::new();
    executable.hash(&mut hasher);
    Some(std::env::temp_dir().join(format!(
        "{TEMPLATE_PREFIX}{modified:x}-{:x}-{:x}.sqlite3",
        metadata.len(),
        hasher.finish()
    )))
}

fn write_template(path: &Path) {
    let provisional = path.with_extension(format!("building-{}", std::process::id()));
    let _ = std::fs::remove_file(&provisional);
    let source = build_migrated_connection();
    let Ok(mut destination) = Connection::open(&provisional) else {
        return;
    };
    copy_into(&source, &mut destination);
    drop(destination);
    if std::fs::rename(&provisional, path).is_err() {
        let _ = std::fs::remove_file(&provisional);
    }
}

fn cleanup_templates(current: &Path) {
    let Some(directory) = current.parent() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let stale_before = SystemTime::now()
        .checked_sub(Duration::from_secs(24 * 60 * 60))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        if !name.starts_with(TEMPLATE_PREFIX) || !name.ends_with(".sqlite3") || path == current {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        if modified < stale_before {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn publish_template(path: &Path) -> bool {
    if path.exists() {
        return true;
    }
    let lock = path.with_extension("lock");
    match std::fs::create_dir(&lock) {
        Ok(()) => {
            write_template(path);
            let _ = std::fs::remove_dir(&lock);
            if path.exists() {
                cleanup_templates(path);
            }
        }
        Err(_) => {
            let deadline = Instant::now() + Duration::from_secs(30);
            while Instant::now() < deadline && !path.exists() && lock.exists() {
                std::thread::sleep(Duration::from_millis(20));
            }
            if !path.exists() {
                write_template(path);
                let _ = std::fs::remove_dir(&lock);
            }
        }
    }
    path.exists()
}

fn template() -> &'static Template {
    static TEMPLATE: OnceLock<Template> = OnceLock::new();
    TEMPLATE.get_or_init(|| match template_path() {
        Some(path) if publish_template(&path) => Template::File(path),
        _ => Template::Memory(Mutex::new(build_migrated_connection())),
    })
}

fn clone_template(destination: &mut Connection) {
    match template() {
        Template::File(path) => {
            let source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                .expect("template database");
            copy_into(&source, destination);
        }
        Template::Memory(memory) => {
            let guard = memory.lock().expect("template lock");
            copy_into(&guard, destination);
        }
    }
}

pub(crate) fn migrated_db() -> Connection {
    let mut db = Connection::open_in_memory().expect("in-memory db");
    clone_template(&mut db);
    db.execute_batch("PRAGMA foreign_keys=ON;")
        .expect("foreign keys");
    db
}

pub(crate) fn migrated_db_at(path: &Path) -> Connection {
    let mut db = Connection::open(path).expect("file db");
    clone_template(&mut db);
    db.execute_batch("PRAGMA foreign_keys=ON;")
        .expect("foreign keys");
    db
}
