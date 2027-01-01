use crate::contextdev::{ContextDev, ContextError};
use crate::lead_directories::{DIRECTORIES, LeadDirectory};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

const APP_TAG: &str = "database-contatti";
const RETIRED_KEY: &str = "contextdev_monitors_retired";
const RETIRED_BEFORE: &str = "2027-01-01T00:00:00Z";
const RETIRE_RETRY: Duration = Duration::from_secs(1_800);
const EXCLUDE_SELECTORS: [&str; 6] = [
    "header",
    "footer",
    "nav",
    "script",
    "style",
    "[class*=cookie]",
];

const CANDIDATES: [(&str, i64); 12] = [
    ("dir-unpli-territorio", 72),
    ("dir-arci", 72),
    ("dir-avis-sedi-nazionali", 168),
    ("dir-anpas", 168),
    ("dir-cai", 168),
    ("dir-azione-cattolica", 168),
    ("dir-csvnet", 168),
    ("dir-legacoop-bologna", 168),
    ("dir-agis-associazioni", 168),
    ("dir-caritas", 168),
    ("dir-unitalsi", 168),
    ("dir-musei-italiani", 168),
];

fn candidate(id: &str) -> Option<(&'static LeadDirectory, i64)> {
    let (_, hours) = CANDIDATES.iter().find(|(known, _)| *known == id)?;
    Some((DIRECTORIES.iter().find(|entry| entry.id == id)?, *hours))
}

fn monitored_url(entry: &LeadDirectory) -> &'static str {
    entry.data_url.unwrap_or(entry.landing_url)
}

#[derive(Debug, Clone)]
struct Stored {
    monitor_id: String,
    frequency_hours: i64,
    last_change_id: Option<String>,
    pending: Vec<String>,
    last_error: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub(crate) struct MonitorView {
    pub(crate) directory_id: String,
    pub(crate) name: String,
    pub(crate) enabled: bool,
    pub(crate) pending_pages: usize,
    pub(crate) monthly_credits: i64,
    pub(crate) last_error: Option<String>,
}

fn load_stored(db: &Connection) -> Result<HashMap<String, Stored>, String> {
    let mut statement = db
        .prepare(
            "SELECT directory_id, monitor_id, frequency_hours, last_change_id,
                    pending_urls_json, last_error
             FROM contextdev_monitors",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Stored {
                    monitor_id: row.get(1)?,
                    frequency_hours: row.get(2)?,
                    last_change_id: row.get(3)?,
                    pending: serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default(),
                    last_error: row.get(5)?,
                },
            ))
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(|error| error.to_string())
}

fn build_view(db: &Connection) -> Result<Vec<MonitorView>, String> {
    let stored = load_stored(db)?;
    Ok(CANDIDATES
        .iter()
        .filter_map(|(id, _)| {
            let (entry, hours) = candidate(id)?;
            let saved = stored.get(*id);
            let hours = saved.map_or(hours, |saved| saved.frequency_hours).max(1);
            Some(MonitorView {
                directory_id: entry.id.to_owned(),
                name: entry.name.to_owned(),
                enabled: saved.is_some(),
                pending_pages: saved.map_or(0, |saved| saved.pending.len()),
                monthly_credits: (30 * 24 + hours - 1) / hours,
                last_error: saved.and_then(|saved| saved.last_error.clone()),
            })
        })
        .collect())
}

fn forget(db: &Connection, directory_id: &str) -> Result<(), String> {
    db.execute(
        "DELETE FROM contextdev_monitors WHERE directory_id=?1",
        params![directory_id],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn reopen_directory(db: &Connection, source_id: &str, urls: &[String]) -> Result<usize, String> {
    let mut statement = db
        .prepare(
            "SELECT host, queue_json, visited_json FROM directory_crawl_state WHERE source_id=?1",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![source_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    let now = chrono::Utc::now().to_rfc3339();
    let mut reopened = 0;
    for (host, queue_json, visited_json) in rows {
        let mine: Vec<&String> = urls
            .iter()
            .filter(|url| crate::discovery::url_host(url).as_deref() == Some(host.as_str()))
            .collect();
        if mine.is_empty() {
            continue;
        }
        let mut queue: Vec<String> = serde_json::from_str(&queue_json).unwrap_or_default();
        let mut visited: Vec<String> = serde_json::from_str(&visited_json).unwrap_or_default();
        for url in mine.into_iter().rev() {
            visited.retain(|seen| seen.trim_end_matches('/') != url.trim_end_matches('/'));
            queue.retain(|queued| queued != url);
            queue.insert(0, url.clone());
            reopened += 1;
        }
        db.execute(
            "UPDATE directory_crawl_state
             SET queue_json=?3, visited_json=?4, completed_at=NULL, updated_at=?5
             WHERE source_id=?1 AND host=?2",
            params![
                source_id,
                host,
                serde_json::to_string(&queue).map_err(|error| error.to_string())?,
                serde_json::to_string(&visited).map_err(|error| error.to_string())?,
                now
            ],
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(reopened)
}

#[derive(Debug, Deserialize)]
struct Change {
    id: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    added_urls: Vec<String>,
}

fn new_changes(changes: Vec<Change>, last_seen: Option<&str>) -> Vec<Change> {
    changes
        .into_iter()
        .take_while(|change| Some(change.id.as_str()) != last_seen)
        .collect()
}

fn changed_urls(entry: &LeadDirectory, changes: &[Change]) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for change in changes {
        let candidates = if change.added_urls.is_empty() {
            vec![
                change
                    .url
                    .clone()
                    .unwrap_or_else(|| monitored_url(entry).to_owned()),
            ]
        } else {
            change.added_urls.clone()
        };
        for url in candidates {
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
    }
    if !changes.is_empty()
        && entry.data_url.is_some()
        && !urls.iter().any(|url| url == entry.landing_url)
    {
        urls.push(entry.landing_url.to_owned());
    }
    urls
}

fn blocking<T: Send + 'static>(
    app: &tauri::AppHandle,
    work: impl FnOnce(&Connection) -> Result<T, String> + Send + 'static,
) -> impl std::future::Future<Output = Result<T, String>> {
    let app = app.clone();
    crate::database::blocking(move || work(&*crate::open_db(&app)?))
}

async fn open_client(app: &tauri::AppHandle) -> Result<Option<ContextDev>, String> {
    let Some(auth) = blocking(app, crate::contextdev::resolve_key).await? else {
        return Ok(None);
    };
    Ok(Some(
        ContextDev::new(Some(auth), 2, None)?.with_tags(&[APP_TAG, "monitors"]),
    ))
}

fn monitor_body(entry: &LeadDirectory, hours: i64) -> Value {
    json!({
        "name": format!("Database contatti: {}", entry.name),
        "target": {
            "type": "page",
            "url": monitored_url(entry),
            "exclude_selectors": EXCLUDE_SELECTORS,
        },
        "schedule": { "type": "interval", "frequency": hours, "unit": "hours" },
        "tags": [APP_TAG, entry.id],
    })
}

async fn create_monitor(
    client: &ContextDev,
    entry: &LeadDirectory,
    hours: i64,
) -> Result<String, ContextError> {
    let value = client
        .management(
            reqwest::Method::POST,
            "/monitors",
            &[],
            Some(monitor_body(entry, hours)),
        )
        .await?;
    value["id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| ContextError::Failed("monitor creato senza id".to_owned()))
}

async fn delete_monitor(client: &ContextDev, monitor_id: &str) -> Result<(), ContextError> {
    match client
        .management(
            reqwest::Method::DELETE,
            &format!("/monitors/{monitor_id}"),
            &[],
            None,
        )
        .await
    {
        Ok(_) | Err(ContextError::NotFound) => Ok(()),
        Err(error) => Err(error),
    }
}

fn automatic_monitors(page: &Value) -> Vec<String> {
    let cutoff = chrono::DateTime::parse_from_rfc3339(RETIRED_BEFORE).ok();
    page["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|monitor| {
            monitor["tags"]
                .as_array()
                .is_some_and(|tags| tags.iter().any(|tag| tag == APP_TAG))
        })
        .filter(|monitor| {
            monitor["created_at"]
                .as_str()
                .and_then(|created| chrono::DateTime::parse_from_rfc3339(created).ok())
                .is_some_and(|created| Some(created) < cutoff)
        })
        .filter_map(|monitor| monitor["id"].as_str().map(str::to_owned))
        .collect()
}

async fn delete_automatic_monitors(
    client: &ContextDev,
    stored: Vec<String>,
) -> Result<(), ContextError> {
    let mut doomed = stored;
    let mut cursor: Option<String> = None;
    loop {
        let mut query = vec![("tags", APP_TAG.to_owned()), ("limit", "100".to_owned())];
        query.extend(cursor.take().map(|cursor| ("cursor", cursor)));
        let page = client
            .management(reqwest::Method::GET, "/monitors", &query, None)
            .await?;
        doomed.extend(automatic_monitors(&page));
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    doomed.sort();
    doomed.dedup();
    for monitor_id in doomed {
        delete_monitor(client, &monitor_id).await?;
    }
    Ok(())
}

async fn retire_automatic(app: &tauri::AppHandle, client: &ContextDev) -> Result<(), String> {
    let stored = blocking(app, |db| {
        if crate::ai_registry::load_setting(db, RETIRED_KEY)?.is_some() {
            return Ok(None);
        }
        Ok(Some(load_stored(db)?))
    })
    .await?;
    let Some(stored) = stored else {
        return Ok(());
    };
    let ids = stored.into_values().map(|saved| saved.monitor_id).collect();
    delete_automatic_monitors(client, ids)
        .await
        .map_err(|error| error.to_string())?;
    blocking(app, |db| {
        db.execute("DELETE FROM contextdev_monitors", [])
            .map_err(|error| error.to_string())?;
        crate::ai_registry::save_setting(db, RETIRED_KEY, "1")
    })
    .await
}

pub(crate) async fn switch_off_automatic(app: tauri::AppHandle) {
    loop {
        let outcome = match open_client(&app).await {
            Ok(Some(client)) => retire_automatic(&app, &client).await,
            Ok(None) => Err("chiave context.dev assente".to_owned()),
            Err(error) => Err(error),
        };
        match outcome {
            Ok(()) => return,
            Err(error) => eprintln!("[monitors] spegnimento rimandato: {error}"),
        }
        tokio::time::sleep(RETIRE_RETRY).await;
    }
}

struct Polled {
    changes: Vec<Change>,
    last_error: Option<String>,
}

async fn poll_monitor(
    client: &ContextDev,
    monitor_id: &str,
    last_seen: Option<&str>,
) -> Result<Polled, ContextError> {
    let monitor_path = format!("/monitors/{monitor_id}");
    let changes_path = format!("/monitors/{monitor_id}/changes");
    let limit = [("limit", "20".to_owned())];
    let (monitor, changes) = futures::try_join!(
        client.management(reqwest::Method::GET, &monitor_path, &[], None),
        client.management(reqwest::Method::GET, &changes_path, &limit, None),
    )?;
    let changes: Vec<Change> = serde_json::from_value(changes["data"].clone()).unwrap_or_default();
    Ok(Polled {
        changes: new_changes(changes, last_seen),
        last_error: monitor["last_error"]["message"].as_str().map(str::to_owned),
    })
}

fn store_poll(
    db: &Connection,
    entry: &LeadDirectory,
    saved: &Stored,
    polled: &Polled,
) -> Result<(), String> {
    let now = chrono::Utc::now().to_rfc3339();
    if let Some(newest) = polled.changes.first() {
        let urls = changed_urls(entry, &polled.changes);
        reopen_directory(db, entry.id, &urls)?;
        let mut pending = saved.pending.clone();
        for url in urls {
            if !pending.contains(&url) {
                pending.push(url);
            }
        }
        db.execute(
            "UPDATE contextdev_monitors
             SET last_change_id=?2, last_change_at=?3, change_count=change_count+?4,
                 pending_urls_json=?5
             WHERE directory_id=?1",
            params![
                entry.id,
                newest.id,
                now,
                polled.changes.len() as i64,
                serde_json::to_string(&pending).map_err(|error| error.to_string())?,
            ],
        )
        .map_err(|error| error.to_string())?;
    }
    db.execute(
        "UPDATE contextdev_monitors SET checked_at=?2, last_error=?3 WHERE directory_id=?1",
        params![entry.id, now, polled.last_error],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

pub(crate) fn clear_pending(db: &Connection, source_id: &str) -> Result<(), String> {
    db.execute(
        "UPDATE contextdev_monitors SET pending_urls_json='[]', pending_summary=NULL
         WHERE directory_id=?1",
        params![source_id],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub(crate) async fn get_contextdev_monitors(
    app: tauri::AppHandle,
) -> Result<Vec<MonitorView>, String> {
    blocking(&app, build_view).await
}

#[tauri::command]
pub(crate) async fn read_monitor_updates(
    app: tauri::AppHandle,
) -> Result<Vec<MonitorView>, String> {
    let stored = blocking(&app, load_stored).await?;
    if !stored.is_empty()
        && let Some(client) = open_client(&app).await?
    {
        retire_automatic(&app, &client).await?;
        for (directory_id, saved) in blocking(&app, load_stored).await? {
            let Some((entry, _)) = candidate(&directory_id) else {
                continue;
            };
            match poll_monitor(&client, &saved.monitor_id, saved.last_change_id.as_deref()).await {
                Ok(polled) => {
                    blocking(&app, move |db| store_poll(db, entry, &saved, &polled)).await?;
                }
                Err(ContextError::NotFound) => {
                    blocking(&app, move |db| forget(db, &directory_id)).await?;
                }
                Err(error) => return Err(format!("{}: {error}", entry.name)),
            }
        }
    }
    blocking(&app, build_view).await
}

#[tauri::command]
pub(crate) async fn set_contextdev_monitor(
    app: tauri::AppHandle,
    directory_id: String,
    enabled: bool,
) -> Result<Vec<MonitorView>, String> {
    let (entry, hours) =
        candidate(&directory_id).ok_or_else(|| format!("Elenco sconosciuto: {directory_id}"))?;
    let client = open_client(&app).await?.ok_or_else(|| {
        "Aggiungi la chiave API context.dev nelle Impostazioni per usare i monitor.".to_owned()
    })?;
    retire_automatic(&app, &client).await?;
    let saved = blocking(&app, load_stored).await?.remove(&directory_id);
    match (saved, enabled) {
        (Some(saved), false) => {
            delete_monitor(&client, &saved.monitor_id)
                .await
                .map_err(|error| error.to_string())?;
            blocking(&app, move |db| forget(db, &directory_id)).await?;
        }
        (None, true) => {
            let monitor_id = create_monitor(&client, entry, hours)
                .await
                .map_err(|error| error.to_string())?;
            blocking(&app, move |db| {
                db.execute(
                    "INSERT OR REPLACE INTO contextdev_monitors(
                        directory_id, monitor_id, target_type, target_url,
                        frequency_hours, created_at
                     ) VALUES(?1,?2,'page',?3,?4,?5)",
                    params![
                        directory_id,
                        monitor_id,
                        monitored_url(entry),
                        hours,
                        chrono::Utc::now().to_rfc3339()
                    ],
                )
                .map(|_| ())
                .map_err(|error| error.to_string())
            })
            .await?;
        }
        _ => {}
    }
    blocking(&app, build_view).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn save_monitor(db: &Connection, directory_id: &str) {
        db.execute(
            "INSERT INTO contextdev_monitors(
                directory_id, monitor_id, target_type, target_url, frequency_hours, created_at
             ) VALUES(?1, 'mon_' || ?1, 'page', 'https://x.test/', 168, '2026-12-01T00:00:00Z')",
            params![directory_id],
        )
        .unwrap();
    }

    fn change(id: &str) -> Change {
        Change {
            id: id.to_owned(),
            url: None,
            added_urls: vec![],
        }
    }

    #[test]
    fn monitors_start_switched_off_and_show_their_cost() {
        let db = crate::test_support::migrated_db();
        let view = build_view(&db).unwrap();
        assert_eq!(view.len(), CANDIDATES.len());
        assert!(view.iter().all(|monitor| !monitor.enabled));
        assert_eq!(view[0].monthly_credits, 10);
        save_monitor(&db, "dir-cai");
        let on: Vec<_> = build_view(&db)
            .unwrap()
            .into_iter()
            .filter(|monitor| monitor.enabled)
            .map(|monitor| (monitor.directory_id, monitor.monthly_credits))
            .collect();
        assert_eq!(on, vec![("dir-cai".to_owned(), 5)]);
        forget(&db, "dir-cai").unwrap();
        assert!(
            build_view(&db)
                .unwrap()
                .iter()
                .all(|monitor| !monitor.enabled)
        );
    }

    #[test]
    fn monitors_switched_on_by_the_old_versions_are_the_only_ones_retired() {
        let page = json!({ "data": [
            { "id": "old", "tags": [APP_TAG, "dir-cai"], "created_at": "2026-12-10T08:00:00Z" },
            { "id": "chosen", "tags": [APP_TAG, "dir-arci"], "created_at": "2027-02-01T08:00:00Z" },
            { "id": "foreign", "tags": ["altro"], "created_at": "2026-12-10T08:00:00Z" },
            { "id": "undated", "tags": [APP_TAG] }
        ]});
        assert_eq!(automatic_monitors(&page), vec!["old".to_owned()]);
    }

    #[test]
    fn monitor_changes_reopen_only_the_changed_directory_pages() {
        let db = crate::test_support::migrated_db();
        let (entry, _) = candidate("dir-unpli-territorio").unwrap();
        save_monitor(&db, entry.id);
        db.execute(
            "INSERT INTO directory_crawl_state(source_id,host,prefix,queue_json,visited_json,updated_at,completed_at)
             VALUES(?1,?2,'','[]',?3,'2026-12-01T00:00:00Z','2026-12-01T00:00:00Z')",
            params![
                entry.id,
                crate::discovery::url_host(entry.landing_url).unwrap(),
                serde_json::to_string(&[entry.landing_url, "https://www.unpli.info/altra/"]).unwrap()
            ],
        )
        .unwrap();
        let saved = load_stored(&db).unwrap().remove(entry.id).unwrap();
        let polled = Polled {
            changes: vec![Change {
                url: Some(entry.landing_url.to_owned()),
                ..change("chg_2")
            }],
            last_error: None,
        };
        store_poll(&db, entry, &saved, &polled).unwrap();
        let (queue, visited, completed): (String, String, Option<String>) = db
            .query_row(
                "SELECT queue_json, visited_json, completed_at FROM directory_crawl_state WHERE source_id=?1",
                params![entry.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(completed, None);
        assert_eq!(queue, serde_json::to_string(&[entry.landing_url]).unwrap());
        assert_eq!(visited, r#"["https://www.unpli.info/altra/"]"#);
        let pending = |db: &Connection| {
            build_view(db)
                .unwrap()
                .into_iter()
                .find(|monitor| monitor.directory_id == entry.id)
                .unwrap()
                .pending_pages
        };
        assert_eq!(pending(&db), 1);
        clear_pending(&db, entry.id).unwrap();
        assert_eq!(pending(&db), 0);
    }

    #[test]
    fn monitor_polling_keeps_only_unseen_changes() {
        let fresh = new_changes(vec![change("c3"), change("c2"), change("c1")], Some("c2"));
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].id, "c3");
        assert_eq!(new_changes(vec![change("c1")], None).len(), 1);
        let (avis, hours) = candidate("dir-avis-sedi-nazionali").unwrap();
        assert!(changed_urls(avis, &[]).is_empty());
        assert_eq!(
            changed_urls(avis, &[change("c")]),
            vec![monitored_url(avis).to_owned(), avis.landing_url.to_owned()]
        );
        let body = monitor_body(avis, hours);
        assert_eq!(body["target"]["url"], monitored_url(avis));
        assert_eq!(body["tags"][1], "dir-avis-sedi-nazionali");
    }

    #[test]
    fn monitor_lists_exist_in_the_catalog() {
        for (id, _) in CANDIDATES {
            assert!(candidate(id).is_some(), "{id}");
        }
    }
}
