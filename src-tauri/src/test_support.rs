use rusqlite::Connection;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

fn template() -> &'static Mutex<Connection> {
    static TEMPLATE: OnceLock<Mutex<Connection>> = OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let mut db = Connection::open_in_memory().expect("template database");
        crate::schema::migrate_database(&mut db, None, false).expect("template schema");
        Mutex::new(db)
    })
}

fn clone_template(destination: &mut Connection) {
    let source = template().lock().expect("template lock");
    let backup = rusqlite::backup::Backup::new(&source, destination).expect("template backup");
    backup
        .run_to_completion(4096, Duration::from_millis(1), None)
        .expect("template backup");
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
