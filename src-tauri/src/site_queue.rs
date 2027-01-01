use crate::lead_crawl::{ExploreRequest, NO_NAMES_LEFT, NO_SITES_LEFT};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::time::Duration;
use tauri::Emitter;

const TICK: Duration = Duration::from_secs(10);
const QUIET_SECS: i64 = 30;
const RESUME_MARGIN_SECS: i64 = 120;
const RETRY_SECS: i64 = 3_600;
const SITES_PER_ROUND: usize = 50;
const NAMES_PER_ROUND: usize = 100;
const EVENT: &str = "site-queue-changed";

pub(crate) fn migrate_site_tasks(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS site_tasks (
            id INTEGER PRIMARY KEY,
            kind TEXT NOT NULL CHECK(kind IN ('find','read')),
            list_name TEXT NOT NULL DEFAULT '',
            running INTEGER NOT NULL DEFAULT 0 CHECK(running IN (0,1)),
            free_only INTEGER NOT NULL DEFAULT 0 CHECK(free_only IN (0,1)),
            found INTEGER NOT NULL DEFAULT 0,
            resume_at INTEGER NOT NULL,
            note TEXT,
            UNIQUE(kind, list_name)
        );",
    )
    .map_err(|error| error.to_string())
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct SiteTask {
    id: i64,
    kind: String,
    list_name: Option<String>,
    running: bool,
    #[serde(skip)]
    free_only: bool,
    #[serde(skip)]
    found: i64,
    resume_at: i64,
    note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Round {
    progressed: bool,
    found: i64,
}

#[derive(Debug, PartialEq)]
enum Step {
    Continue { found: i64 },
    Wait { until: i64, note: String },
    Done { found: i64 },
    Fail(String),
}

fn task_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SiteTask> {
    Ok(SiteTask {
        id: row.get("id")?,
        kind: row.get("kind")?,
        list_name: Some(row.get::<_, String>("list_name")?).filter(|name| !name.is_empty()),
        running: row.get("running")?,
        free_only: row.get("free_only")?,
        found: row.get("found")?,
        resume_at: row.get("resume_at")?,
        note: row.get("note")?,
    })
}

fn list(db: &Connection) -> Result<Vec<SiteTask>, String> {
    db.prepare("SELECT * FROM site_tasks ORDER BY id")
        .and_then(|mut statement| {
            statement
                .query_map([], task_from_row)?
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|error| error.to_string())
}

fn queue(db: &Connection, kind: &str, list_name: &str, now: i64) -> Result<(), String> {
    db.execute(
        "INSERT INTO site_tasks(kind, list_name, resume_at) VALUES(?1, ?2, ?3)
         ON CONFLICT(kind, list_name) DO NOTHING",
        params![kind, list_name.trim(), now],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn claim(db: &Connection, now: i64) -> Result<Option<SiteTask>, String> {
    db.query_row(
        "UPDATE site_tasks SET running=1, note=NULL
         WHERE id=(SELECT id FROM site_tasks WHERE running=0 AND resume_at<=?1
                   ORDER BY resume_at, id LIMIT 1)
         RETURNING *",
        params![now],
        task_from_row,
    )
    .optional()
    .map_err(|error| error.to_string())
}

fn next_step(
    db: &Connection,
    task: &SiteTask,
    outcome: Result<Round, String>,
    now: i64,
) -> Result<Step, String> {
    let message = match outcome {
        Ok(round) if round.progressed => {
            return Ok(if crate::contextdev::load_settings(db)?.keyless_first {
                Step::Continue { found: round.found }
            } else {
                Step::Done {
                    found: task.found + round.found,
                }
            });
        }
        Ok(_) => "Nessuna risposta".to_owned(),
        Err(message) => message,
    };
    if message == NO_NAMES_LEFT || message == NO_SITES_LEFT {
        return Ok(Step::Done { found: task.found });
    }
    if message.starts_with("Aggiungi la chiave") {
        return Ok(Step::Fail(message));
    }
    let until = crate::search_pause::resume_after(db, &message, now)?
        .map_or(now + RETRY_SECS, |(_, at)| at + RESUME_MARGIN_SECS);
    Ok(Step::Wait {
        until,
        note: message,
    })
}

fn apply(db: &Connection, task: &SiteTask, step: &Step, now: i64) -> Result<(), String> {
    match step {
        Step::Continue { found } => db.execute(
            "UPDATE site_tasks SET running=0, free_only=1, resume_at=?2, found=found+?3
             WHERE id=?1",
            params![task.id, now, found],
        ),
        Step::Wait { until, note } => db.execute(
            "UPDATE site_tasks SET running=0, free_only=1, resume_at=?2, note=?3 WHERE id=?1",
            params![task.id, until, note],
        ),
        Step::Done { .. } | Step::Fail(_) => {
            db.execute("DELETE FROM site_tasks WHERE id=?1", params![task.id])
        }
    }
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn blocking<T: Send + 'static>(
    app: &tauri::AppHandle,
    work: impl FnOnce(&Connection) -> Result<T, String> + Send + 'static,
) -> impl std::future::Future<Output = Result<T, String>> {
    let app = app.clone();
    crate::database::blocking(move || work(&*crate::open_db(&app)?))
}

fn sites_read_since(db: &Connection, since: &str) -> Result<bool, String> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM search_seeds WHERE crawled_at>=?1)",
        params![since],
        |row| row.get(0),
    )
    .map_err(|error| error.to_string())
}

async fn read_round(app: &tauri::AppHandle, task: &SiteTask) -> Result<Round, String> {
    let (prefs, settings) = blocking(app, |db| {
        Ok((
            crate::agent_tasks::load_prefs(db)?,
            crate::contextdev::load_settings(db)?,
        ))
    })
    .await?;
    let since = chrono::Utc::now().to_rfc3339();
    let defaults = ExploreRequest::default();
    let summary = crate::lead_crawl::explore_seeds(
        app.clone(),
        ExploreRequest {
            list_name: task.list_name.clone(),
            limit: SITES_PER_ROUND,
            max_pages: prefs.pages_per_site.unwrap_or(defaults.max_pages),
            max_pdfs: prefs.pdfs_per_site.unwrap_or(defaults.max_pdfs),
            max_credits: settings.max_credits_per_run,
            ai_model: prefs.ai_model,
            ai_effort: prefs.ai_effort,
            background: true,
            free_only: task.free_only,
            ..defaults
        },
    )
    .await?;
    if let Some(stop) = crate::agent_tasks::ai_stop(&summary) {
        return Err(stop);
    }
    Ok(Round {
        progressed: blocking(app, move |db| sites_read_since(db, &since)).await?,
        found: summary.new_count,
    })
}

async fn find_round(app: &tauri::AppHandle, task: &SiteTask) -> Result<Round, String> {
    let sites = crate::lead_crawl::find_seed_sites(
        app.clone(),
        task.list_name.clone(),
        NAMES_PER_ROUND,
        task.free_only,
    )
    .await?;
    Ok(Round {
        progressed: sites.checked > 0,
        found: sites.readable as i64,
    })
}

fn summary(task: &SiteTask, step: &Step) -> Option<String> {
    let name = task.list_name.as_deref().unwrap_or("Siti in coda");
    match step {
        Step::Done { found } if task.kind == "find" => {
            Some(format!("{name}: {found} siti trovati"))
        }
        Step::Done { found } => Some(format!("{name}: {found} indirizzi nuovi")),
        Step::Fail(error) => Some(error.clone()),
        _ => None,
    }
}

async fn tick(app: &tauri::AppHandle) -> Result<(), String> {
    if !crate::lead_crawl::quiet_for(QUIET_SECS) {
        return Ok(());
    }
    let claimed = blocking(app, |db| {
        if crate::database_backup::operation_in_progress(db)?.is_some() {
            return Ok(None);
        }
        claim(db, chrono::Utc::now().timestamp())
    })
    .await?;
    let Some(task) = claimed else {
        return Ok(());
    };
    let _ = app.emit(EVENT, None::<String>);
    let outcome = if task.kind == "find" {
        find_round(app, &task).await
    } else {
        read_round(app, &task).await
    };
    let message = blocking(app, move |db| {
        let now = chrono::Utc::now().timestamp();
        let step = if crate::lead_crawl::cancelled() {
            Step::Continue {
                found: outcome.map_or(0, |round| round.found),
            }
        } else {
            next_step(db, &task, outcome, now)?
        };
        apply(db, &task, &step, now)?;
        Ok(summary(&task, &step))
    })
    .await?;
    let _ = app.emit(EVENT, message);
    Ok(())
}

pub(crate) async fn watch_site_tasks(app: tauri::AppHandle) {
    let restored = blocking(&app, |db| {
        db.execute("UPDATE site_tasks SET running=0", [])
            .map(|_| ())
            .map_err(|error| error.to_string())
    })
    .await;
    if let Err(error) = restored {
        eprintln!("[sites] ripristino fallito: {error}");
    }
    loop {
        tokio::time::sleep(TICK).await;
        if let Err(error) = tick(&app).await {
            eprintln!("[sites] {error}");
        }
    }
}

#[tauri::command]
pub(crate) async fn list_site_tasks(app: tauri::AppHandle) -> Result<Vec<SiteTask>, String> {
    blocking(&app, list).await
}

#[tauri::command]
pub(crate) async fn queue_site_task(
    app: tauri::AppHandle,
    kind: String,
    list_name: Option<String>,
) -> Result<Vec<SiteTask>, String> {
    blocking(&app, move |db| {
        queue(
            db,
            &kind,
            list_name.as_deref().unwrap_or_default(),
            chrono::Utc::now().timestamp(),
        )?;
        list(db)
    })
    .await
}

#[tauri::command]
pub(crate) async fn remove_site_task(
    app: tauri::AppHandle,
    id: i64,
) -> Result<Vec<SiteTask>, String> {
    blocking(&app, move |db| {
        let running = db
            .query_row(
                "DELETE FROM site_tasks WHERE id=?1 RETURNING running",
                params![id],
                |row| row.get::<_, bool>(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        if running == Some(true) {
            crate::lead_crawl::cancel_lead_crawl();
        }
        list(db)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_700_000_000;
    const FREE_OUT: &str = "Ricerca fermata: letture gratuite di oggi esaurite";

    fn claimed(db: &Connection) -> SiteTask {
        queue(db, "read", "Scuole", NOW).unwrap();
        claim(db, NOW).unwrap().unwrap()
    }

    #[test]
    fn a_list_is_queued_once_and_lists_take_turns() {
        let db = crate::test_support::migrated_db();
        queue(&db, "read", "A", NOW).unwrap();
        queue(&db, "read", "A", NOW).unwrap();
        queue(&db, "find", "A", NOW).unwrap();
        assert_eq!(list(&db).unwrap().len(), 2);
        let first = claim(&db, NOW).unwrap().unwrap();
        assert_eq!(first.kind, "read");
        apply(&db, &first, &Step::Continue { found: 3 }, NOW + 5).unwrap();
        assert_eq!(claim(&db, NOW + 5).unwrap().unwrap().kind, "find");
        let again = claim(&db, NOW + 5).unwrap().unwrap();
        assert_eq!((again.found, again.free_only), (3, true));
        assert_eq!(claim(&db, NOW + 5).unwrap(), None);
    }

    #[test]
    fn finished_free_reads_keep_the_list_queued_until_the_next_day() {
        let db = crate::test_support::migrated_db();
        let task = claimed(&db);
        let midnight = crate::contextdev::next_utc_midnight(NOW);
        for message in [
            FREE_OUT,
            "Ricerca dei siti fermata: crediti context.dev esauriti: ricarica",
        ] {
            let step = next_step(&db, &task, Err(message.to_owned()), NOW).unwrap();
            let Step::Wait { until, .. } = &step else {
                panic!("{step:?}");
            };
            assert!((midnight..midnight + 600).contains(until));
            apply(&db, &task, &step, NOW).unwrap();
            assert_eq!(claim(&db, NOW + 60).unwrap(), None);
            let resumed = claim(&db, *until).unwrap().unwrap();
            assert!(resumed.free_only);
        }
    }

    #[test]
    fn a_list_leaves_the_queue_only_when_nothing_is_left() {
        let db = crate::test_support::migrated_db();
        let task = claimed(&db);
        let round = |progressed| {
            Ok(Round {
                progressed,
                found: 2,
            })
        };
        assert_eq!(
            next_step(&db, &task, round(true), NOW).unwrap(),
            Step::Continue { found: 2 }
        );
        crate::ai_registry::save_setting(&db, "contextdev_keyless_first", "0").unwrap();
        assert_eq!(
            next_step(&db, &task, round(true), NOW).unwrap(),
            Step::Done { found: 2 },
            "without free reads one click pays for one round only"
        );
        crate::ai_registry::save_setting(&db, "contextdev_keyless_first", "1").unwrap();
        assert!(matches!(
            next_step(&db, &task, round(false), NOW).unwrap(),
            Step::Wait { until, .. } if until == NOW + RETRY_SECS
        ));
        assert!(matches!(
            next_step(&db, &task, Err("rete assente".to_owned()), NOW).unwrap(),
            Step::Wait { .. }
        ));
        let step = next_step(&db, &task, Err(NO_SITES_LEFT.to_owned()), NOW).unwrap();
        assert_eq!(step, Step::Done { found: 0 });
        apply(&db, &task, &step, NOW).unwrap();
        assert!(list(&db).unwrap().is_empty());
    }

    #[test]
    fn a_list_removed_while_running_does_not_come_back() {
        let db = crate::test_support::migrated_db();
        let task = claimed(&db);
        db.execute("DELETE FROM site_tasks", []).unwrap();
        apply(&db, &task, &Step::Continue { found: 1 }, NOW).unwrap();
        assert!(list(&db).unwrap().is_empty());
    }
}
