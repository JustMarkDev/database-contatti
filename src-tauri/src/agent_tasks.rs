use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub(crate) const KIND_CONTACT_SEARCH: &str = "contact_search";
pub(crate) const KIND_AI_ENRICHMENT: &str = "ai_enrichment";
pub(crate) const KIND_IMPORT_CONTACTS: &str = "import_contacts";
const PREFS_KEY: &str = "automation_prefs";
const MAX_SITES_PER_RUN: usize = 500;
const MAX_EXPLORE_ROUNDS: usize = 50;
const TICK: Duration = Duration::from_secs(10);

#[derive(Debug, Deserialize)]
struct ImportTask {
    paths: Vec<String>,
    #[serde(default)]
    category: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct Task {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) label: String,
    pub(crate) request: String,
    pub(crate) reclassify_all: bool,
    pub(crate) status: String,
    pub(crate) queued_at: Option<String>,
    pub(crate) started_at: Option<String>,
    pub(crate) finished_at: Option<String>,
    pub(crate) result: Option<String>,
    pub(crate) created_by: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AutomationPrefs {
    pub(crate) ai_model: Option<String>,
    pub(crate) ai_effort: Option<String>,
    pub(crate) pages_per_site: Option<i64>,
    #[serde(alias = "schoolPdfs")]
    pub(crate) pdfs_per_site: Option<i64>,
}

fn iso(seconds: Option<i64>) -> Option<String> {
    seconds
        .and_then(|value| chrono::DateTime::from_timestamp(value, 0))
        .map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

fn task_from_row(row: &Row<'_>) -> rusqlite::Result<Task> {
    let running = row.get::<_, String>("status")? == "running";
    let queued: bool = row.get("enabled")?;
    let outcome: Option<String> = row.get("last_outcome")?;
    let status = if running {
        "running"
    } else if queued {
        "queued"
    } else if outcome.as_deref() == Some("ok") {
        "done"
    } else {
        "failed"
    };
    Ok(Task {
        id: row.get("id")?,
        kind: row.get("kind")?,
        label: row.get("label")?,
        request: row.get("request")?,
        reclassify_all: row.get("reclassify_all")?,
        status: status.to_owned(),
        queued_at: iso(row.get("created_at")?),
        started_at: iso(row.get("last_started_at")?),
        finished_at: iso(row.get("last_finished_at")?),
        result: row.get("last_summary")?,
        created_by: row.get("created_by")?,
    })
}

pub(crate) fn get_task(db: &Connection, id: &str) -> Result<Task, String> {
    db.query_row(
        "SELECT * FROM scheduled_jobs WHERE id=?1",
        params![id],
        task_from_row,
    )
    .optional()
    .map_err(|error| error.to_string())?
    .ok_or_else(|| format!("Attività non trovata: {id}"))
}

pub(crate) fn list_tasks(db: &Connection, limit: usize) -> Result<Vec<Task>, String> {
    let mut statement = db
        .prepare("SELECT * FROM scheduled_jobs ORDER BY created_at DESC, rowid DESC LIMIT ?1")
        .map_err(|error| error.to_string())?;
    statement
        .query_map(params![limit as i64], task_from_row)
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

pub(crate) fn queue_task(
    db: &Connection,
    kind: &str,
    request: &str,
    reclassify_all: bool,
    created_by: &str,
    now: i64,
) -> Result<Task, String> {
    let request = request.trim();
    let label = match kind {
        KIND_CONTACT_SEARCH if request.is_empty() => {
            return Err("Scrivi cosa cercare, per esempio «pro loco in Lombardia»".to_owned());
        }
        KIND_CONTACT_SEARCH => format!("Cerca contatti: {request}"),
        KIND_AI_ENRICHMENT if reclassify_all => "Riclassifica tutto il database".to_owned(),
        KIND_AI_ENRICHMENT => "Completa i dati dei contatti".to_owned(),
        KIND_IMPORT_CONTACTS => {
            let task: ImportTask = serde_json::from_str(request)
                .map_err(|_| "Elenco dei file da importare non valido".to_owned())?;
            if task.paths.is_empty() {
                return Err("Nessun file o cartella da importare".to_owned());
            }
            let count = task.paths.len();
            if count == 1 {
                "Importa 1 file o cartella".to_owned()
            } else {
                format!("Importa {count} file o cartelle")
            }
        }
        other => return Err(format!("Tipo di attività non valido: {other:?}")),
    };
    let id = crate::contacts::new_contact_id();
    db.execute(
        "INSERT INTO scheduled_jobs(id,kind,label,request,reclassify_all,every_minutes,enabled,
             next_run_at,status,created_by,created_at,updated_at)
         VALUES (?1,?2,?3,?4,?5,NULL,1,?6,'idle',?7,?6,?6)",
        params![id, kind, label, request, reclassify_all, now, created_by],
    )
    .map_err(|error| error.to_string())?;
    get_task(db, &id)
}

pub(crate) fn cancel_task(db: &Connection, id: &str) -> Result<(), String> {
    let task = get_task(db, id)?;
    if task.status != "queued" {
        return Err(format!(
            "L'attività è {}: si possono annullare solo quelle in coda",
            task.status
        ));
    }
    db.execute(
        "DELETE FROM scheduled_jobs WHERE id=?1 AND status='idle' AND enabled=1",
        params![id],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn claim_next_task(db: &Connection, now: i64) -> Result<Option<Task>, String> {
    db.query_row(
        "UPDATE scheduled_jobs SET status='running',last_started_at=?1,updated_at=?1
         WHERE id=(SELECT id FROM scheduled_jobs
                   WHERE enabled=1 AND status='idle' AND next_run_at IS NOT NULL AND next_run_at<=?1
                   ORDER BY next_run_at, created_at LIMIT 1)
         RETURNING *",
        params![now],
        task_from_row,
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub(crate) fn finish_task(
    db: &Connection,
    id: &str,
    outcome: Result<String, String>,
    now: i64,
) -> Result<(), String> {
    let (label, summary) = match outcome {
        Ok(summary) => ("ok", summary),
        Err(error) => ("error", error),
    };
    db.execute(
        "UPDATE scheduled_jobs SET status='idle',enabled=0,next_run_at=NULL,last_finished_at=?2,
             last_outcome=?3,last_summary=?4,run_count=run_count+1,updated_at=?2
         WHERE id=?1",
        params![id, now, label, summary],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn requeue_interrupted_tasks(db: &Connection, now: i64) -> Result<usize, String> {
    db.execute(
        "UPDATE scheduled_jobs SET status='idle',enabled=1,next_run_at=?1,updated_at=?1
         WHERE status='running'",
        params![now],
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn load_prefs(db: &Connection) -> Result<AutomationPrefs, String> {
    Ok(crate::ai_registry::load_setting(db, PREFS_KEY)?
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default())
}

pub(crate) fn save_prefs(db: &Connection, prefs: &AutomationPrefs) -> Result<(), String> {
    let value = serde_json::to_string(prefs).map_err(|error| error.to_string())?;
    crate::ai_registry::save_setting(db, PREFS_KEY, &value)
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn blocking<T: Send + 'static>(
    app: &tauri::AppHandle,
    work: impl FnOnce(&Connection) -> Result<T, String> + Send + 'static,
) -> impl std::future::Future<Output = Result<T, String>> {
    let app = app.clone();
    crate::database::blocking(move || work(&*crate::open_db(&app)?))
}

fn add(totals: (i64, i64), summary: &crate::SearchRunSummary) -> (i64, i64) {
    (totals.0 + summary.lead_count, totals.1 + summary.page_count)
}

fn add_pair(totals: (i64, i64), part: (i64, i64)) -> (i64, i64) {
    (totals.0 + part.0, totals.1 + part.1)
}

fn ai_stop(summary: &crate::SearchRunSummary) -> Option<String> {
    summary
        .errors
        .iter()
        .find(|error| error.starts_with(crate::lead_crawl::AI_LIMIT_STOP))
        .cloned()
}

async fn pending_sites(
    app: &tauri::AppHandle,
    category: &str,
    subcategory: &str,
    regione: Option<String>,
) -> Option<i64> {
    let rows = crate::lead_crawl::list_subcategory_coverage(app.clone(), regione)
        .await
        .ok()?;
    Some(
        rows.iter()
            .find(|row| row.category == category && row.subcategory == subcategory)
            .map_or(0, |row| row.pending),
    )
}

struct SearchScope {
    category: String,
    subcategory: String,
    regione: Option<String>,
    limit: usize,
    max_pages: i64,
    max_pdfs: i64,
    max_credits: u64,
    prefs: AutomationPrefs,
}

async fn read_all_sites(app: &tauri::AppHandle, scope: &SearchScope) -> Result<(i64, i64), String> {
    let mut totals = (0, 0);
    let mut left = i64::MAX;
    for _ in 0..MAX_EXPLORE_ROUNDS {
        if crate::lead_crawl::cancelled() {
            break;
        }
        let request = crate::lead_crawl::ExploreRequest {
            list_name: None,
            category: Some(scope.category.clone()),
            subcategory: Some(scope.subcategory.clone()),
            regione: scope.regione.clone(),
            limit: scope.limit,
            max_pages: scope.max_pages,
            max_pdfs: scope.max_pdfs,
            max_credits: scope.max_credits,
            ai_model: scope.prefs.ai_model.clone(),
            ai_effort: scope.prefs.ai_effort.clone(),
        };
        match crate::lead_crawl::explore_seeds(app.clone(), request).await {
            Ok(summary) => {
                if let Some(stop) = ai_stop(&summary) {
                    return Err(stop);
                }
                totals = add(totals, &summary);
            }
            Err(error) if error.contains("Nessun sito") => return Ok(totals),
            Err(error) => return Err(error),
        }
        let Some(now) = pending_sites(
            app,
            &scope.category,
            &scope.subcategory,
            scope.regione.clone(),
        )
        .await
        else {
            break;
        };
        if now == 0 || now >= left {
            break;
        }
        left = now;
    }
    Ok(totals)
}

pub(crate) async fn run_contact_search(
    app: &tauri::AppHandle,
    request: &str,
) -> Result<String, String> {
    let (prefs, settings) = blocking(app, |db| {
        Ok((load_prefs(db)?, crate::contextdev::load_settings(db)?))
    })
    .await?;
    let plan = crate::lead_crawl::plan_lead_request(
        app.clone(),
        request.to_owned(),
        prefs.ai_model.clone(),
        prefs.ai_effort.clone(),
        None,
    )
    .await?;
    let Some(category) = plan.category.clone() else {
        return Err(format!(
            "Non ho capito il tipo di ente in «{request}»: riscrivi la richiesta con il tipo di ente (per esempio «pro loco in Lombardia»)"
        ));
    };
    let mut targets = plan.subcategories.clone();
    if targets.is_empty()
        && let Some(subcategory) = plan.subcategory.clone()
    {
        targets.push(subcategory);
    }
    if targets.is_empty() {
        return Err(format!(
            "Non ho capito il tipo di ente in «{request}»: riscrivi la richiesta con il tipo di ente (per esempio «pro loco in Lombardia»)"
        ));
    }
    let max_pages = prefs
        .pages_per_site
        .unwrap_or(crate::discovery::DEFAULT_MAX_PAGES_PER_DOMAIN)
        .clamp(1, crate::discovery::MAX_PAGES_PER_DOMAIN);
    let max_pdfs = prefs
        .pdfs_per_site
        .unwrap_or(crate::discovery::DEFAULT_MAX_PDFS)
        .clamp(0, crate::discovery::MAX_PDF_LINKS);
    let per_site = (1 + max_pages) as u64;
    let cap = settings.max_credits_per_run;
    let limit = if cap > 0 {
        MAX_SITES_PER_RUN.min(((cap / per_site).max(1)) as usize)
    } else {
        MAX_SITES_PER_RUN
    };
    let regione = plan
        .regione
        .clone()
        .filter(|value| !value.trim().is_empty());
    let make_scope = |subcategory: &str| SearchScope {
        category: category.clone(),
        subcategory: subcategory.to_owned(),
        regione: regione.clone(),
        limit,
        max_pages,
        max_pdfs,
        max_credits: cap,
        prefs: prefs.clone(),
    };
    let scopes: Vec<SearchScope> = targets.iter().map(|target| make_scope(target)).collect();
    let mut notes = Vec::new();
    let mut totals = (0, 0);
    for scope in &scopes {
        if crate::lead_crawl::cancelled() {
            break;
        }
        totals = add_pair(totals, read_all_sites(app, scope).await?);
    }
    if totals.0 == 0 && !plan.source_ids.is_empty() {
        for source_id in &plan.source_ids {
            if crate::lead_crawl::cancelled() {
                break;
            }
            let request = crate::lead_crawl::DirectoryRequest {
                source_id: Some(source_id.clone()),
                ai_model: prefs.ai_model.clone(),
                ai_effort: prefs.ai_effort.clone(),
                ..crate::lead_crawl::DirectoryRequest::default()
            };
            match crate::lead_crawl::explore_directory(app.clone(), request).await {
                Ok(summary) => {
                    if let Some(stop) = ai_stop(&summary) {
                        return Err(stop);
                    }
                    totals = add(totals, &summary);
                }
                Err(error) => notes.push(format!("{source_id}: {error}")),
            }
        }
        for scope in &scopes {
            if crate::lead_crawl::cancelled() {
                break;
            }
            totals = add_pair(totals, read_all_sites(app, scope).await?);
        }
    }
    if totals.0 == 0 && !crate::lead_crawl::cancelled() {
        for scope in &scopes {
            if crate::lead_crawl::cancelled() {
                break;
            }
            let discovery = crate::lead_candidates::SearchDiscoveryRequest {
                query: Some(plan.web_query.trim().to_owned()).filter(|query| !query.is_empty()),
                category: Some(category.clone()),
                subcategory: Some(scope.subcategory.clone()),
                regione: scope.regione.clone(),
                max_credits: cap,
                ..crate::lead_candidates::SearchDiscoveryRequest::default()
            };
            if let Err(error) =
                crate::lead_candidates::discover_by_search(app.clone(), discovery).await
            {
                notes.push(format!("Ricerca web: {error}"));
            }
            if settings.maps_enabled {
                let maps = crate::lead_candidates::SearchDiscoveryRequest {
                    category: Some(category.clone()),
                    subcategory: Some(scope.subcategory.clone()),
                    regione: scope.regione.clone(),
                    max_credits: cap,
                    ..crate::lead_candidates::SearchDiscoveryRequest::default()
                };
                if let Err(error) =
                    crate::lead_candidates::discover_by_maps(app.clone(), maps).await
                {
                    notes.push(format!("Google Maps: {error}"));
                }
            }
        }
        for scope in &scopes {
            if crate::lead_crawl::cancelled() {
                break;
            }
            totals = add_pair(totals, read_all_sites(app, scope).await?);
        }
    }
    let place = regione
        .as_deref()
        .map(|regione| format!(", {regione}"))
        .unwrap_or_default();
    let mut summary = format!(
        "{} indirizzi nuovi da {} pagine ({category} / {}{place})",
        totals.0,
        totals.1,
        targets.join(", ")
    );
    if !notes.is_empty() {
        summary.push_str(&format!(". Avvisi: {}", notes.join("; ")));
    }
    Ok(summary)
}

pub(crate) async fn run_import_contacts(
    app: &tauri::AppHandle,
    request: &str,
) -> Result<String, String> {
    let task: ImportTask = serde_json::from_str(request)
        .map_err(|_| "Elenco dei file da importare non valido".to_owned())?;
    if task.paths.is_empty() {
        return Err("Nessun file o cartella da importare".to_owned());
    }
    let report =
        crate::imports::import_contact_paths(app.clone(), task.paths, task.category).await?;
    Ok(format!(
        "Importazione completata: {} nuovi contatti, {} aggiornati da {} file",
        report.new_canonical_contacts,
        report.existing_contacts_updated,
        report.files.len()
    ))
}

pub(crate) async fn run_ai_enrichment(
    app: &tauri::AppHandle,
    reclassify_all: bool,
) -> Result<String, String> {
    let prefs = blocking(app, load_prefs).await?;
    let mut request = serde_json::json!({
        "thinking": true,
        "contextSize": 4096,
        "timeoutSeconds": 600,
        "force": reclassify_all,
        "mode": "full",
        "provider": "cascade",
        "model": crate::ai_selection::SUBQ_DEFAULT_MODEL,
        "decisionModel": crate::ai_selection::SUBQ_DEFAULT_MODEL,
        "escalationProvider": "opencode",
    });
    if let Some(model) = prefs.ai_model.as_deref() {
        request["escalationModel"] = model.into();
    }
    if let Some(effort) = prefs.ai_effort.as_deref() {
        request["escalationEffort"] = effort.into();
    }
    let request: crate::AiClassificationRequest =
        serde_json::from_value(request).map_err(|error| error.to_string())?;
    crate::ai_commands::start_ai_classification(app.clone(), request).await?;
    Ok(if reclassify_all {
        "Riclassificazione completa avviata: segui l'avanzamento in Contatti → Completa i dati"
            .to_owned()
    } else {
        "Completamento avviato: segui l'avanzamento in Contatti → Completa i dati".to_owned()
    })
}

async fn execute(app: &tauri::AppHandle, job: &Task) -> Result<String, String> {
    match job.kind.as_str() {
        KIND_CONTACT_SEARCH => run_contact_search(app, &job.request).await,
        KIND_AI_ENRICHMENT => run_ai_enrichment(app, job.reclassify_all).await,
        KIND_IMPORT_CONTACTS => run_import_contacts(app, &job.request).await,
        other => Err(format!("Tipo di automazione sconosciuto: {other}")),
    }
}

async fn tick(app: &tauri::AppHandle) -> Result<(), String> {
    let claimed = blocking(app, |db| {
        if crate::lead_crawl::crawl_running()
            || crate::database_backup::operation_in_progress(db)?.is_some()
        {
            return Ok(None);
        }
        claim_next_task(db, now())
    })
    .await?;
    let Some(task) = claimed else {
        return Ok(());
    };
    println!("[tasks] avvio {} \"{}\"", task.id, task.label);
    let outcome = execute(app, &task).await;
    println!("[tasks] fine {} {:?}", task.id, outcome);
    let id = task.id.clone();
    blocking(app, move |db| finish_task(db, &id, outcome, now())).await
}

pub(crate) fn start(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Err(error) = blocking(&app, |db| requeue_interrupted_tasks(db, now())).await {
            eprintln!("[tasks] ripristino fallito: {error}");
        }
        loop {
            tokio::time::sleep(TICK).await;
            if let Err(error) = tick(&app).await {
                eprintln!("[tasks] {error}");
            }
        }
    });
}

#[tauri::command]
pub(crate) async fn sync_automation_prefs(
    app: tauri::AppHandle,
    prefs: AutomationPrefs,
) -> Result<(), String> {
    blocking(&app, move |db| save_prefs(db, &prefs)).await
}

#[tauri::command]
pub(crate) async fn get_automation_prefs(app: tauri::AppHandle) -> Result<AutomationPrefs, String> {
    blocking(&app, load_prefs).await
}

#[tauri::command]
pub(crate) async fn mcp_command() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    Ok(format!("\"{}\" --mcp", exe.display()))
}
