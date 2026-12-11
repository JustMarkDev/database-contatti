use crate::contextdev::{ContextDev, ContextError};
use crate::lead_directories::{DIRECTORIES, LeadDirectory};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

const APP_TAG: &str = "database-contatti";
const OVERRIDES_KEY: &str = "contextdev_monitor_overrides";
const MAX_MONITORS: usize = 8;
const FREE_SLOTS_LEFT: i64 = 2;
const MIN_HOURS: i64 = 24;
const MAX_HOURS: i64 = 14 * 24;
const QUIET_RUNS_BEFORE_SLOWING: i64 = 4;
const EXCLUDE_SELECTORS: [&str; 6] = [
    "header",
    "footer",
    "nav",
    "script",
    "style",
    "[class*=cookie]",
];

struct Candidate {
    directory_id: &'static str,
    churn: f64,
    hours: i64,
}

const CANDIDATES: [Candidate; 12] = [
    Candidate {
        directory_id: "dir-unpli-territorio",
        churn: 1.0,
        hours: 72,
    },
    Candidate {
        directory_id: "dir-arci",
        churn: 0.95,
        hours: 72,
    },
    Candidate {
        directory_id: "dir-avis-sedi-nazionali",
        churn: 0.85,
        hours: 168,
    },
    Candidate {
        directory_id: "dir-anpas",
        churn: 0.8,
        hours: 168,
    },
    Candidate {
        directory_id: "dir-cai",
        churn: 0.7,
        hours: 168,
    },
    Candidate {
        directory_id: "dir-azione-cattolica",
        churn: 0.6,
        hours: 168,
    },
    Candidate {
        directory_id: "dir-csvnet",
        churn: 0.55,
        hours: 168,
    },
    Candidate {
        directory_id: "dir-legacoop-bologna",
        churn: 0.55,
        hours: 168,
    },
    Candidate {
        directory_id: "dir-agis-associazioni",
        churn: 0.5,
        hours: 168,
    },
    Candidate {
        directory_id: "dir-caritas",
        churn: 0.45,
        hours: 168,
    },
    Candidate {
        directory_id: "dir-unitalsi",
        churn: 0.45,
        hours: 168,
    },
    Candidate {
        directory_id: "dir-musei-italiani",
        churn: 0.4,
        hours: 168,
    },
];

fn directory(id: &str) -> Option<&'static LeadDirectory> {
    DIRECTORIES.iter().find(|entry| entry.id == id)
}

fn monitored_url(entry: &LeadDirectory) -> &'static str {
    entry.data_url.unwrap_or(entry.landing_url)
}

#[derive(Debug, Clone, Default)]
struct Stats {
    imported: i64,
    credits: i64,
}

#[derive(Debug, Clone)]
struct Stored {
    monitor_id: String,
    frequency_hours: i64,
    created_at: String,
    checked_at: Option<String>,
    last_change_at: Option<String>,
    last_change_id: Option<String>,
    change_count: i64,
    pending: Vec<String>,
    pending_summary: Option<String>,
    status: String,
    last_error: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub(crate) struct MonitorView {
    pub(crate) directory_id: String,
    pub(crate) name: String,
    pub(crate) url: String,
    pub(crate) score: f64,
    pub(crate) yield_per_credit: Option<f64>,
    pub(crate) changes_per_week: Option<f64>,
    pub(crate) recommended: bool,
    pub(crate) enabled: bool,
    pub(crate) override_enabled: Option<bool>,
    pub(crate) monitor_id: Option<String>,
    pub(crate) frequency_hours: Option<i64>,
    pub(crate) checked_at: Option<String>,
    pub(crate) last_change_at: Option<String>,
    pub(crate) change_count: i64,
    pub(crate) pending_pages: usize,
    pub(crate) pending_summary: Option<String>,
    pub(crate) status: Option<String>,
    pub(crate) last_error: Option<String>,
    pub(crate) monthly_credits: f64,
}

#[derive(Debug, Serialize)]
pub(crate) struct MonitorsView {
    pub(crate) monitors: Vec<MonitorView>,
    pub(crate) limit: Option<i64>,
    pub(crate) used: Option<i64>,
    pub(crate) monthly_credits: f64,
    pub(crate) problem: Option<String>,
}

fn load_overrides(db: &Connection) -> Result<HashMap<String, bool>, String> {
    Ok(crate::ai_registry::load_setting(db, OVERRIDES_KEY)?
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default())
}

fn save_overrides(db: &Connection, overrides: &HashMap<String, bool>) -> Result<(), String> {
    let value = serde_json::to_string(overrides).map_err(|error| error.to_string())?;
    crate::ai_registry::save_setting(db, OVERRIDES_KEY, &value)
}

fn load_stats(db: &Connection) -> Result<HashMap<String, Stats>, String> {
    let mut stats: HashMap<String, Stats> = crate::lead_crawl::source_statuses_for(db)?
        .into_iter()
        .map(|status| {
            (
                status.source_id,
                Stats {
                    imported: status.imported,
                    credits: 0,
                },
            )
        })
        .collect();
    let mut statement = db
        .prepare(
            "SELECT source_id, SUM(credits_used) FROM search_runs
             WHERE source_id IS NOT NULL GROUP BY source_id",
        )
        .map_err(|error| error.to_string())?;
    for row in statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })
        .map_err(|error| error.to_string())?
    {
        let (source_id, credits) = row.map_err(|error| error.to_string())?;
        stats.entry(source_id).or_default().credits = credits;
    }
    Ok(stats)
}

fn load_stored(db: &Connection) -> Result<HashMap<String, Stored>, String> {
    let mut statement = db
        .prepare(
            "SELECT directory_id, monitor_id, frequency_hours, created_at, checked_at,
                    last_change_at, last_change_id, change_count, pending_urls_json,
                    pending_summary, status, last_error
             FROM contextdev_monitors",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Stored {
                    monitor_id: row.get(1)?,
                    frequency_hours: row.get(2)?,
                    created_at: row.get(3)?,
                    checked_at: row.get(4)?,
                    last_change_at: row.get(5)?,
                    last_change_id: row.get(6)?,
                    change_count: row.get(7)?,
                    pending: serde_json::from_str(&row.get::<_, String>(8)?).unwrap_or_default(),
                    pending_summary: row.get(9)?,
                    status: row.get(10)?,
                    last_error: row.get(11)?,
                },
            ))
        })
        .map_err(|error| error.to_string())?;
    rows.collect::<Result<HashMap<_, _>, _>>()
        .map_err(|error| error.to_string())
}

fn weeks_since(timestamp: &str) -> Option<f64> {
    let created = chrono::DateTime::parse_from_rfc3339(timestamp).ok()?;
    let days = (chrono::Utc::now() - created.with_timezone(&chrono::Utc)).num_hours() as f64 / 24.0;
    (days >= 7.0).then_some(days / 7.0)
}

fn yield_per_credit(stats: Option<&Stats>) -> Option<f64> {
    stats
        .filter(|stats| stats.credits > 0)
        .map(|stats| stats.imported as f64 / stats.credits as f64)
}

fn changes_per_week(stored: Option<&Stored>) -> Option<f64> {
    let stored = stored?;
    Some(stored.change_count as f64 / weeks_since(&stored.created_at)?)
}

fn score(candidate: &Candidate, stats: Option<&Stats>, stored: Option<&Stored>) -> f64 {
    let yield_bonus = yield_per_credit(stats).map_or(0.0, |value| (1.0 + value).ln());
    let churn = changes_per_week(stored).map_or(candidate.churn, |rate| {
        0.5 * candidate.churn + 0.5 * rate.min(2.0)
    });
    ((churn + yield_bonus) * 100.0).round() / 100.0
}

fn plan(
    stats: &HashMap<String, Stats>,
    stored: &HashMap<String, Stored>,
    overrides: &HashMap<String, bool>,
    slots: usize,
) -> Vec<(&'static Candidate, f64, bool, bool)> {
    let mut ranked: Vec<(&'static Candidate, f64)> = CANDIDATES
        .iter()
        .filter(|candidate| directory(candidate.directory_id).is_some())
        .map(|candidate| {
            (
                candidate,
                score(
                    candidate,
                    stats.get(candidate.directory_id),
                    stored.get(candidate.directory_id),
                ),
            )
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut chosen = 0;
    let forced = overrides.values().filter(|enabled| **enabled).count();
    let mut automatic = slots.saturating_sub(forced);
    ranked
        .into_iter()
        .map(|(candidate, score)| {
            let recommended = chosen < slots.min(MAX_MONITORS);
            chosen += 1;
            let enabled = match overrides.get(candidate.directory_id) {
                Some(enabled) => *enabled,
                None if automatic > 0 && recommended => {
                    automatic -= 1;
                    true
                }
                None => false,
            };
            (candidate, score, recommended, enabled)
        })
        .collect()
}

fn monthly_credits(hours: i64) -> f64 {
    ((30.0 * 24.0 / hours.max(1) as f64) * 10.0).round() / 10.0
}

fn build_view(
    db: &Connection,
    limit: Option<i64>,
    used: Option<i64>,
    problem: Option<String>,
) -> Result<MonitorsView, String> {
    let stats = load_stats(db)?;
    let stored = load_stored(db)?;
    let overrides = load_overrides(db)?;
    let slots = slots_for(limit, used, &stored);
    let monitors: Vec<MonitorView> = plan(&stats, &stored, &overrides, slots)
        .into_iter()
        .filter_map(|(candidate, score, recommended, enabled)| {
            let entry = directory(candidate.directory_id)?;
            let saved = stored.get(candidate.directory_id);
            let hours = saved.map_or(candidate.hours, |saved| saved.frequency_hours);
            Some(MonitorView {
                directory_id: entry.id.to_owned(),
                name: entry.name.to_owned(),
                url: monitored_url(entry).to_owned(),
                score,
                yield_per_credit: yield_per_credit(stats.get(entry.id))
                    .map(|value| (value * 100.0).round() / 100.0),
                changes_per_week: changes_per_week(saved)
                    .map(|value| (value * 100.0).round() / 100.0),
                recommended,
                enabled,
                override_enabled: overrides.get(entry.id).copied(),
                monitor_id: saved.map(|saved| saved.monitor_id.clone()),
                frequency_hours: saved.map(|saved| saved.frequency_hours),
                checked_at: saved.and_then(|saved| saved.checked_at.clone()),
                last_change_at: saved.and_then(|saved| saved.last_change_at.clone()),
                change_count: saved.map_or(0, |saved| saved.change_count),
                pending_pages: saved.map_or(0, |saved| saved.pending.len()),
                pending_summary: saved.and_then(|saved| saved.pending_summary.clone()),
                status: saved.map(|saved| saved.status.clone()),
                last_error: saved.and_then(|saved| saved.last_error.clone()),
                monthly_credits: if enabled { monthly_credits(hours) } else { 0.0 },
            })
        })
        .collect();
    let total = monitors
        .iter()
        .map(|monitor| monitor.monthly_credits)
        .sum::<f64>();
    Ok(MonitorsView {
        monitors,
        limit,
        used,
        monthly_credits: (total * 10.0).round() / 10.0,
        problem,
    })
}

fn slots_for(limit: Option<i64>, used: Option<i64>, stored: &HashMap<String, Stored>) -> usize {
    let ours = stored.len() as i64;
    match (limit, used) {
        (Some(limit), Some(used)) => {
            let others = (used - ours).max(0);
            (limit - others - FREE_SLOTS_LEFT).clamp(0, MAX_MONITORS as i64) as usize
        }
        _ => MAX_MONITORS,
    }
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
    drop(statement);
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
    title: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    detected_at: Option<String>,
    #[serde(default)]
    added_urls: Vec<String>,
    #[serde(default)]
    added_url_count: Option<i64>,
}

fn new_changes(changes: Vec<Change>, last_seen: Option<&str>) -> Vec<Change> {
    let mut fresh = Vec::new();
    for change in changes {
        if Some(change.id.as_str()) == last_seen {
            break;
        }
        fresh.push(change);
    }
    fresh
}

fn changed_urls(entry: &LeadDirectory, changes: &[Change]) -> Vec<String> {
    let mut urls = Vec::new();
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
    if entry.data_url.is_some() && !urls.iter().any(|url| url == entry.landing_url) {
        urls.push(entry.landing_url.to_owned());
    }
    urls
}

fn change_summary(changes: &[Change]) -> Option<String> {
    let first = changes.first()?;
    let added: i64 = changes
        .iter()
        .map(|change| {
            change
                .added_url_count
                .unwrap_or(change.added_urls.len() as i64)
        })
        .sum();
    Some(if added > 0 {
        format!("{added} pagine nuove")
    } else if changes.len() == 1 {
        first.title.clone()
    } else {
        format!("{} modifiche, l'ultima: {}", changes.len(), first.title)
    })
}

fn next_frequency(current: i64, fresh_changes: usize, quiet_runs: i64) -> i64 {
    if fresh_changes > 0 {
        (current / 2).max(MIN_HOURS)
    } else if quiet_runs >= QUIET_RUNS_BEFORE_SLOWING {
        (current * 2).min(MAX_HOURS)
    } else {
        current
    }
}

async fn open_client(app: &tauri::AppHandle) -> Result<ContextDev, String> {
    let auth = crate::database::blocking({
        let app = app.clone();
        move || {
            let db = crate::open_db(&app)?;
            crate::contextdev::resolve_key(&db)
        }
    })
    .await?
    .ok_or_else(|| {
        "Aggiungi la chiave API context.dev nelle Impostazioni per usare i monitor.".to_owned()
    })?;
    Ok(ContextDev::new(Some(auth), 2, None)?.with_tags(&[APP_TAG, "monitors"]))
}

async fn limits(client: &ContextDev) -> Result<(i64, i64), ContextError> {
    let value = client
        .management(reqwest::Method::GET, "/monitors/limits", &[], None)
        .await?;
    Ok((
        value["monitors_limit"].as_i64().unwrap_or(10),
        value["monitors_used"].as_i64().unwrap_or(0),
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

struct Polled {
    changes: Vec<Change>,
    status: String,
    last_error: Option<String>,
    quiet_runs: i64,
}

async fn poll_monitor(
    client: &ContextDev,
    monitor_id: &str,
    last_seen: Option<&str>,
) -> Result<Polled, ContextError> {
    let monitor = client
        .management(
            reqwest::Method::GET,
            &format!("/monitors/{monitor_id}"),
            &[],
            None,
        )
        .await?;
    let changes = client
        .management(
            reqwest::Method::GET,
            &format!("/monitors/{monitor_id}/changes"),
            &[("limit", "20".to_owned())],
            None,
        )
        .await?;
    let runs = client
        .management(
            reqwest::Method::GET,
            &format!("/monitors/{monitor_id}/runs"),
            &[("limit", "10".to_owned())],
            None,
        )
        .await?;
    let changes: Vec<Change> = serde_json::from_value(changes["data"].clone()).unwrap_or_default();
    let quiet_runs = runs["data"]
        .as_array()
        .map(|runs| {
            runs.iter()
                .take_while(|run| {
                    run["status"].as_str() == Some("completed")
                        && run["change_detected"].as_bool() != Some(true)
                })
                .count() as i64
        })
        .unwrap_or(0);
    Ok(Polled {
        changes: new_changes(changes, last_seen),
        status: monitor["status"].as_str().unwrap_or("active").to_owned(),
        last_error: monitor["last_error"]["message"].as_str().map(str::to_owned),
        quiet_runs,
    })
}

async fn reschedule(client: &ContextDev, monitor_id: &str, hours: i64) -> Result<(), ContextError> {
    client
        .management(
            reqwest::Method::PATCH,
            &format!("/monitors/{monitor_id}"),
            &[],
            Some(
                json!({ "schedule": { "type": "interval", "frequency": hours, "unit": "hours" } }),
            ),
        )
        .await
        .map(|_| ())
}

async fn poll_all(app: &tauri::AppHandle, client: &ContextDev) -> Result<Vec<String>, String> {
    let stored = crate::database::blocking({
        let app = app.clone();
        move || load_stored(&*crate::open_db(&app)?)
    })
    .await?;
    let mut problems = Vec::new();
    for (directory_id, saved) in stored {
        let Some(entry) = directory(&directory_id) else {
            continue;
        };
        let polled =
            match poll_monitor(client, &saved.monitor_id, saved.last_change_id.as_deref()).await {
                Ok(polled) => polled,
                Err(ContextError::NotFound) => {
                    let app = app.clone();
                    crate::database::blocking(move || {
                        crate::open_db(&app)?
                            .execute(
                                "DELETE FROM contextdev_monitors WHERE directory_id=?1",
                                params![directory_id],
                            )
                            .map(|_| ())
                            .map_err(|error| error.to_string())
                    })
                    .await?;
                    continue;
                }
                Err(error) => {
                    problems.push(format!("{}: {error}", entry.name));
                    continue;
                }
            };
        let hours = next_frequency(
            saved.frequency_hours,
            polled.changes.len(),
            polled.quiet_runs,
        );
        if hours != saved.frequency_hours
            && let Err(error) = reschedule(client, &saved.monitor_id, hours).await
        {
            problems.push(format!("{}: {error}", entry.name));
        }
        let urls = changed_urls(entry, &polled.changes);
        let summary = change_summary(&polled.changes);
        let newest = polled.changes.first().map(|change| change.id.clone());
        let detected = polled
            .changes
            .first()
            .and_then(|change| change.detected_at.clone());
        let fresh = polled.changes.len() as i64;
        let app = app.clone();
        crate::database::blocking(move || {
            let db = crate::open_db(&app)?;
            let now = chrono::Utc::now().to_rfc3339();
            if fresh > 0 {
                reopen_directory(&db, &directory_id, &urls)?;
                let mut pending = saved.pending.clone();
                for url in urls {
                    if !pending.contains(&url) {
                        pending.push(url);
                    }
                }
                db.execute(
                    "UPDATE contextdev_monitors
                     SET last_change_id=?2, last_change_at=coalesce(?3, ?4), change_count=change_count+?5,
                         pending_urls_json=?6, pending_summary=?7
                     WHERE directory_id=?1",
                    params![
                        directory_id,
                        newest,
                        detected,
                        now,
                        fresh,
                        serde_json::to_string(&pending).map_err(|error| error.to_string())?,
                        summary
                    ],
                )
                .map_err(|error| error.to_string())?;
            }
            db.execute(
                "UPDATE contextdev_monitors
                 SET checked_at=?2, status=?3, last_error=?4, frequency_hours=?5
                 WHERE directory_id=?1",
                params![directory_id, now, polled.status, polled.last_error, hours],
            )
            .map(|_| ())
            .map_err(|error| error.to_string())
        })
        .await?;
    }
    Ok(problems)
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

async fn view_after(
    app: &tauri::AppHandle,
    limits: Option<(i64, i64)>,
    problems: Vec<String>,
) -> Result<MonitorsView, String> {
    let app = app.clone();
    crate::database::blocking(move || {
        build_view(
            &*crate::open_db(&app)?,
            limits.map(|(limit, _)| limit),
            limits.map(|(_, used)| used),
            (!problems.is_empty()).then(|| problems.join("; ")),
        )
    })
    .await
}

#[tauri::command]
pub(crate) async fn get_contextdev_monitors(app: tauri::AppHandle) -> Result<MonitorsView, String> {
    crate::database::blocking(move || build_view(&*crate::open_db(&app)?, None, None, None)).await
}

#[tauri::command]
pub(crate) async fn read_monitor_updates(app: tauri::AppHandle) -> Result<MonitorsView, String> {
    let client = match open_client(&app).await {
        Ok(client) => client,
        Err(problem) => return view_after(&app, None, vec![problem]).await,
    };
    let problems = poll_all(&app, &client).await?;
    view_after(&app, None, problems).await
}

#[tauri::command]
pub(crate) async fn sync_contextdev_monitors(
    app: tauri::AppHandle,
) -> Result<MonitorsView, String> {
    let client = open_client(&app).await?;
    let (limit, used) = limits(&client).await.map_err(|error| error.to_string())?;
    let (desired, stored) = crate::database::blocking({
        let app = app.clone();
        move || {
            let db = crate::open_db(&app)?;
            let stats = load_stats(&db)?;
            let stored = load_stored(&db)?;
            let overrides = load_overrides(&db)?;
            let slots = slots_for(Some(limit), Some(used), &stored);
            let desired: Vec<(String, i64)> = plan(&stats, &stored, &overrides, slots)
                .into_iter()
                .filter(|(_, _, _, enabled)| *enabled)
                .take(slots)
                .map(|(candidate, _, _, _)| (candidate.directory_id.to_owned(), candidate.hours))
                .collect();
            Ok((desired, stored))
        }
    })
    .await?;
    let mut problems = Vec::new();
    for (directory_id, saved) in &stored {
        if desired.iter().any(|(wanted, _)| wanted == directory_id) {
            continue;
        }
        match delete_monitor(&client, &saved.monitor_id).await {
            Ok(()) => {
                let (app, directory_id) = (app.clone(), directory_id.clone());
                crate::database::blocking(move || {
                    crate::open_db(&app)?
                        .execute(
                            "DELETE FROM contextdev_monitors WHERE directory_id=?1",
                            params![directory_id],
                        )
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                })
                .await?;
            }
            Err(error) => problems.push(format!("{directory_id}: {error}")),
        }
    }
    for (directory_id, hours) in &desired {
        if stored.contains_key(directory_id) {
            continue;
        }
        let Some(entry) = directory(directory_id) else {
            continue;
        };
        match create_monitor(&client, entry, *hours).await {
            Ok(monitor_id) => {
                let (app, directory_id, hours) = (app.clone(), directory_id.clone(), *hours);
                let url = monitored_url(entry).to_owned();
                crate::database::blocking(move || {
                    crate::open_db(&app)?
                        .execute(
                            "INSERT OR REPLACE INTO contextdev_monitors(
                                directory_id, monitor_id, target_type, target_url,
                                frequency_hours, created_at
                             ) VALUES(?1,?2,'page',?3,?4,?5)",
                            params![
                                directory_id,
                                monitor_id,
                                url,
                                hours,
                                chrono::Utc::now().to_rfc3339()
                            ],
                        )
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                })
                .await?;
            }
            Err(error) => problems.push(format!("{}: {error}", entry.name)),
        }
    }
    problems.extend(poll_all(&app, &client).await?);
    let limits = limits(&client).await.ok();
    view_after(&app, limits, problems).await
}

#[tauri::command]
pub(crate) async fn set_contextdev_monitor(
    app: tauri::AppHandle,
    directory_id: String,
    enabled: Option<bool>,
) -> Result<MonitorsView, String> {
    if directory(&directory_id).is_none() {
        return Err(format!("Elenco sconosciuto: {directory_id}"));
    }
    crate::database::blocking({
        let app = app.clone();
        move || {
            let db = crate::open_db(&app)?;
            let mut overrides = load_overrides(&db)?;
            match enabled {
                Some(enabled) => overrides.insert(directory_id, enabled),
                None => overrides.remove(&directory_id),
            };
            save_overrides(&db, &overrides)
        }
    })
    .await?;
    sync_contextdev_monitors(app).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        crate::schema::migrate_database(&mut db, None, false).unwrap();
        db
    }

    #[test]
    fn monitor_candidates_exist_and_fit_the_free_plan_budget() {
        for candidate in &CANDIDATES {
            assert!(
                directory(candidate.directory_id).is_some(),
                "{}",
                candidate.directory_id
            );
            assert!((MIN_HOURS..=MAX_HOURS).contains(&candidate.hours));
        }
        let db = db();
        let view = build_view(&db, Some(10), Some(0), None).unwrap();
        let enabled: Vec<_> = view.monitors.iter().filter(|m| m.enabled).collect();
        assert_eq!(enabled.len(), MAX_MONITORS);
        assert_eq!(enabled[0].directory_id, "dir-unpli-territorio");
        assert!(view.monthly_credits < 60.0, "{}", view.monthly_credits);
    }

    #[test]
    fn monitor_ranking_rewards_yield_and_respects_overrides_and_other_monitors() {
        let mut stats = HashMap::new();
        stats.insert(
            "dir-musei-italiani".to_owned(),
            Stats {
                imported: 400,
                credits: 40,
            },
        );
        let stored = HashMap::new();
        let mut overrides = HashMap::new();
        overrides.insert("dir-arci".to_owned(), false);
        let planned = plan(&stats, &stored, &overrides, 3);
        let enabled: Vec<_> = planned
            .iter()
            .filter(|(_, _, _, enabled)| *enabled)
            .map(|(candidate, _, _, _)| candidate.directory_id)
            .collect();
        assert_eq!(enabled[0], "dir-musei-italiani");
        assert!(!enabled.contains(&"dir-arci"));
        assert_eq!(
            enabled.len(),
            2,
            "arci is switched off, so its slot stays empty"
        );
        assert_eq!(slots_for(Some(10), Some(9), &HashMap::new()), 0);
        assert_eq!(slots_for(Some(10), Some(3), &HashMap::new()), 5);
    }

    #[test]
    fn monitor_changes_reopen_only_the_changed_directory_pages() {
        let db = db();
        let entry = directory("dir-unpli-territorio").unwrap();
        let host = crate::discovery::url_host(entry.landing_url).unwrap();
        db.execute(
            "INSERT INTO directory_crawl_state(source_id,host,prefix,queue_json,visited_json,updated_at,completed_at)
             VALUES(?1,?2,'',  '[]', ?3, '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
            params![
                entry.id,
                host,
                serde_json::to_string(&[entry.landing_url, "https://www.unpli.info/altra/"]).unwrap()
            ],
        )
        .unwrap();
        let changes = vec![Change {
            id: "chg_2".to_owned(),
            title: "pagina cambiata".to_owned(),
            url: Some(entry.landing_url.to_owned()),
            detected_at: None,
            added_urls: vec![],
            added_url_count: None,
        }];
        let urls = changed_urls(entry, &changes);
        assert_eq!(urls, vec![entry.landing_url.to_owned()]);
        assert_eq!(reopen_directory(&db, entry.id, &urls).unwrap(), 1);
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
    }

    #[test]
    fn monitor_polling_keeps_only_unseen_changes_and_adapts_the_interval() {
        let change = |id: &str| Change {
            id: id.to_owned(),
            title: format!("{id} changed"),
            url: None,
            detected_at: None,
            added_urls: vec![],
            added_url_count: None,
        };
        let fresh = new_changes(vec![change("c3"), change("c2"), change("c1")], Some("c2"));
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].id, "c3");
        assert_eq!(new_changes(vec![change("c1")], None).len(), 1);
        assert_eq!(change_summary(&fresh).as_deref(), Some("c3 changed"));
        assert_eq!(next_frequency(168, 1, 0), 84);
        assert_eq!(next_frequency(30, 2, 0), MIN_HOURS);
        assert_eq!(next_frequency(168, 0, 4), 336);
        assert_eq!(next_frequency(336, 0, 9), MAX_HOURS);
        assert_eq!(next_frequency(168, 0, 1), 168);
        let avis = directory("dir-avis-sedi-nazionali").unwrap();
        let urls = changed_urls(avis, &[change("c")]);
        assert_eq!(
            urls,
            vec![monitored_url(avis).to_owned(), avis.landing_url.to_owned()]
        );
        let body = monitor_body(avis, 168);
        assert_eq!(body["target"]["url"], monitored_url(avis));
        assert_eq!(body["schedule"]["unit"], "hours");
        assert_eq!(body["tags"][1], "dir-avis-sedi-nazionali");
    }
}
