use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub(crate) const KIND_CONTACT_SEARCH: &str = "contact_search";
pub(crate) const KIND_AI_ENRICHMENT: &str = "ai_enrichment";
const PREFS_KEY: &str = "automation_prefs";
const MIN_EVERY_MINUTES: i64 = 60;
const MAX_SITES_PER_RUN: usize = 500;
const MAX_EXPLORE_ROUNDS: usize = 50;
const TICK: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct ScheduledJob {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) label: String,
    pub(crate) request: String,
    pub(crate) reclassify_all: bool,
    pub(crate) every_minutes: Option<i64>,
    pub(crate) enabled: bool,
    pub(crate) next_run_at: Option<String>,
    pub(crate) status: String,
    pub(crate) last_started_at: Option<String>,
    pub(crate) last_finished_at: Option<String>,
    pub(crate) last_outcome: Option<String>,
    pub(crate) last_summary: Option<String>,
    pub(crate) run_count: i64,
    pub(crate) created_by: String,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct NewJob {
    pub(crate) kind: String,
    pub(crate) label: Option<String>,
    pub(crate) request: Option<String>,
    pub(crate) reclassify_all: bool,
    pub(crate) every_minutes: Option<i64>,
    pub(crate) start_in_minutes: Option<i64>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct JobPatch {
    pub(crate) label: Option<String>,
    pub(crate) request: Option<String>,
    pub(crate) reclassify_all: Option<bool>,
    pub(crate) every_minutes: Option<i64>,
    pub(crate) enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AutomationPrefs {
    pub(crate) ai_model: Option<String>,
    pub(crate) ai_effort: Option<String>,
    pub(crate) pages_per_site: Option<i64>,
    pub(crate) school_pdfs: Option<i64>,
}

fn iso(seconds: Option<i64>) -> Option<String> {
    seconds
        .and_then(|value| chrono::DateTime::from_timestamp(value, 0))
        .map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

fn job_from_row(row: &Row<'_>) -> rusqlite::Result<ScheduledJob> {
    Ok(ScheduledJob {
        id: row.get("id")?,
        kind: row.get("kind")?,
        label: row.get("label")?,
        request: row.get("request")?,
        reclassify_all: row.get("reclassify_all")?,
        every_minutes: row.get("every_minutes")?,
        enabled: row.get("enabled")?,
        next_run_at: iso(row.get("next_run_at")?),
        status: row.get("status")?,
        last_started_at: iso(row.get("last_started_at")?),
        last_finished_at: iso(row.get("last_finished_at")?),
        last_outcome: row.get("last_outcome")?,
        last_summary: row.get("last_summary")?,
        run_count: row.get("run_count")?,
        created_by: row.get("created_by")?,
    })
}

fn clean(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn validate_every(every_minutes: Option<i64>) -> Result<Option<i64>, String> {
    match every_minutes {
        None | Some(0) => Ok(None),
        Some(minutes) if minutes >= MIN_EVERY_MINUTES => Ok(Some(minutes)),
        Some(_) => Err(format!(
            "La ripetizione minima è ogni {MIN_EVERY_MINUTES} minuti"
        )),
    }
}

fn default_label(kind: &str, request: &str, reclassify_all: bool) -> String {
    match kind {
        KIND_CONTACT_SEARCH => format!("Cerca contatti: {request}"),
        _ if reclassify_all => "Riclassifica tutto il database".to_owned(),
        _ => "Arricchisci database".to_owned(),
    }
}

pub(crate) fn get_job(db: &Connection, id: &str) -> Result<ScheduledJob, String> {
    db.query_row(
        "SELECT * FROM scheduled_jobs WHERE id=?1",
        params![id],
        job_from_row,
    )
    .optional()
    .map_err(|error| error.to_string())?
    .ok_or_else(|| format!("Automazione non trovata: {id}"))
}

pub(crate) fn list_jobs(db: &Connection) -> Result<Vec<ScheduledJob>, String> {
    let mut statement = db
        .prepare(
            "SELECT * FROM scheduled_jobs
             ORDER BY enabled DESC, coalesce(next_run_at, 9223372036854775807), created_at",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map([], job_from_row)
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

pub(crate) fn create_job(
    db: &Connection,
    job: &NewJob,
    created_by: &str,
    now: i64,
) -> Result<ScheduledJob, String> {
    let kind = job.kind.trim();
    if kind != KIND_CONTACT_SEARCH && kind != KIND_AI_ENRICHMENT {
        return Err(format!(
            "Tipo di automazione non valido: {kind:?} (usa {KIND_CONTACT_SEARCH} o {KIND_AI_ENRICHMENT})"
        ));
    }
    let request = clean(job.request.as_deref()).unwrap_or_default();
    if kind == KIND_CONTACT_SEARCH && request.is_empty() {
        return Err("Scrivi cosa cercare, per esempio «pro loco in Lombardia»".to_owned());
    }
    let reclassify_all = kind == KIND_AI_ENRICHMENT && job.reclassify_all;
    let every = validate_every(job.every_minutes)?;
    let start = now + job.start_in_minutes.unwrap_or(0).max(0) * 60;
    let label = clean(job.label.as_deref())
        .unwrap_or_else(|| default_label(kind, &request, reclassify_all));
    let id = crate::contacts::new_contact_id();
    db.execute(
        "INSERT INTO scheduled_jobs(id,kind,label,request,reclassify_all,every_minutes,enabled,
             next_run_at,status,created_by,created_at,updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,1,?7,'idle',?8,?9,?9)",
        params![
            id,
            kind,
            label,
            request,
            reclassify_all,
            every,
            start,
            created_by,
            now
        ],
    )
    .map_err(|error| error.to_string())?;
    get_job(db, &id)
}

pub(crate) fn update_job(
    db: &Connection,
    id: &str,
    patch: &JobPatch,
    now: i64,
) -> Result<ScheduledJob, String> {
    let current = get_job(db, id)?;
    let request = match patch.request.as_deref() {
        Some(value) => clean(Some(value)).unwrap_or_default(),
        None => current.request.clone(),
    };
    if current.kind == KIND_CONTACT_SEARCH && request.is_empty() {
        return Err("La richiesta di ricerca non può essere vuota".to_owned());
    }
    let every = match patch.every_minutes {
        Some(value) => validate_every(Some(value))?,
        None => current.every_minutes,
    };
    let enabled = patch.enabled.unwrap_or(current.enabled);
    let reclassify_all = current.kind == KIND_AI_ENRICHMENT
        && patch.reclassify_all.unwrap_or(current.reclassify_all);
    let label = clean(patch.label.as_deref()).unwrap_or(current.label);
    let resume = enabled && !current.enabled;
    db.execute(
        "UPDATE scheduled_jobs SET label=?2,request=?3,reclassify_all=?4,every_minutes=?5,enabled=?6,
             next_run_at=CASE WHEN ?7 THEN ?8 WHEN next_run_at IS NULL AND ?6 THEN ?8 ELSE next_run_at END,
             updated_at=?8
         WHERE id=?1",
        params![id, label, request, reclassify_all, every, enabled, resume, now],
    )
    .map_err(|error| error.to_string())?;
    get_job(db, id)
}

pub(crate) fn delete_job(db: &Connection, id: &str) -> Result<(), String> {
    let deleted = db
        .execute("DELETE FROM scheduled_jobs WHERE id=?1", params![id])
        .map_err(|error| error.to_string())?;
    if deleted == 0 {
        return Err(format!("Automazione non trovata: {id}"));
    }
    Ok(())
}

pub(crate) fn run_job_now(db: &Connection, id: &str, now: i64) -> Result<ScheduledJob, String> {
    let changed = db
        .execute(
            "UPDATE scheduled_jobs SET enabled=1,next_run_at=?2,updated_at=?2 WHERE id=?1",
            params![id, now],
        )
        .map_err(|error| error.to_string())?;
    if changed == 0 {
        return Err(format!("Automazione non trovata: {id}"));
    }
    get_job(db, id)
}

pub(crate) fn claim_due_job(db: &Connection, now: i64) -> Result<Option<ScheduledJob>, String> {
    db.query_row(
        "UPDATE scheduled_jobs SET status='running',last_started_at=?1,updated_at=?1
         WHERE id=(SELECT id FROM scheduled_jobs
                   WHERE enabled=1 AND status='idle' AND next_run_at IS NOT NULL AND next_run_at<=?1
                   ORDER BY next_run_at, created_at LIMIT 1)
         RETURNING *",
        params![now],
        job_from_row,
    )
    .optional()
    .map_err(|error| error.to_string())
}

pub(crate) fn finish_job(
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
        "UPDATE scheduled_jobs SET status='idle',last_finished_at=?2,last_outcome=?3,last_summary=?4,
             run_count=run_count+1,
             next_run_at=CASE WHEN every_minutes IS NULL THEN NULL ELSE ?2+every_minutes*60 END,
             enabled=CASE WHEN every_minutes IS NULL THEN 0 ELSE enabled END,
             updated_at=?2
         WHERE id=?1",
        params![id, now, label, summary],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn release_interrupted_jobs(db: &Connection, now: i64) -> Result<usize, String> {
    db.execute(
        "UPDATE scheduled_jobs SET status='idle',last_outcome='error',
             last_summary='Interrotta dalla chiusura dell''app: riprovo alla prossima occasione',
             next_run_at=coalesce(next_run_at,?1),enabled=1,updated_at=?1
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
    )
    .await?;
    let (Some(category), Some(subcategory)) = (plan.category.clone(), plan.subcategory.clone())
    else {
        return Err(format!(
            "Non ho capito il tipo di ente in «{request}»: riscrivi la richiesta con il tipo di ente (per esempio «pro loco in Lombardia»)"
        ));
    };
    let max_pages = prefs.pages_per_site.unwrap_or(3).clamp(1, 6);
    let max_pdfs = if category == "Istruzione" {
        prefs.school_pdfs.unwrap_or(0).clamp(0, 2)
    } else {
        0
    };
    let per_site = (1 + max_pages + max_pdfs) as u64;
    let cap = settings.max_credits_per_run;
    let limit = if cap > 0 {
        MAX_SITES_PER_RUN.min(((cap / per_site).max(1)) as usize)
    } else {
        MAX_SITES_PER_RUN
    };
    let scope = SearchScope {
        category: category.clone(),
        subcategory: subcategory.clone(),
        regione: plan
            .regione
            .clone()
            .filter(|value| !value.trim().is_empty()),
        limit,
        max_pages,
        max_pdfs,
        max_credits: cap,
        prefs,
    };
    let mut notes = Vec::new();
    let mut totals = read_all_sites(app, &scope).await?;
    if totals.0 == 0 && !plan.source_ids.is_empty() {
        for source_id in &plan.source_ids {
            if crate::lead_crawl::cancelled() {
                break;
            }
            let request = crate::lead_crawl::DirectoryRequest {
                source_id: Some(source_id.clone()),
                ai_model: scope.prefs.ai_model.clone(),
                ai_effort: scope.prefs.ai_effort.clone(),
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
        let again = read_all_sites(app, &scope).await?;
        totals = (totals.0 + again.0, totals.1 + again.1);
    }
    if totals.0 == 0 && !crate::lead_crawl::cancelled() {
        let discovery = crate::lead_candidates::SearchDiscoveryRequest {
            query: Some(plan.web_query.trim().to_owned()).filter(|query| !query.is_empty()),
            category: Some(category.clone()),
            subcategory: Some(subcategory.clone()),
            regione: scope.regione.clone(),
            max_credits: cap,
            ..crate::lead_candidates::SearchDiscoveryRequest::default()
        };
        if let Err(error) = crate::lead_candidates::discover_by_search(app.clone(), discovery).await
        {
            notes.push(format!("Ricerca web: {error}"));
        }
        if settings.maps_enabled {
            let maps = crate::lead_candidates::SearchDiscoveryRequest {
                category: Some(category.clone()),
                subcategory: Some(subcategory.clone()),
                regione: scope.regione.clone(),
                max_credits: cap,
                ..crate::lead_candidates::SearchDiscoveryRequest::default()
            };
            if let Err(error) = crate::lead_candidates::discover_by_maps(app.clone(), maps).await {
                notes.push(format!("Google Maps: {error}"));
            }
        }
        let again = read_all_sites(app, &scope).await?;
        totals = (totals.0 + again.0, totals.1 + again.1);
    }
    let place = scope
        .regione
        .as_deref()
        .map(|regione| format!(", {regione}"))
        .unwrap_or_default();
    let mut summary = format!(
        "{} indirizzi nuovi da {} pagine ({category} / {subcategory}{place})",
        totals.0, totals.1
    );
    if !notes.is_empty() {
        summary.push_str(&format!(". Avvisi: {}", notes.join("; ")));
    }
    Ok(summary)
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
        "Riclassificazione completa avviata: segui l'avanzamento in Classificazione IA".to_owned()
    } else {
        "Arricchimento avviato: segui l'avanzamento in Classificazione IA".to_owned()
    })
}

async fn execute(app: &tauri::AppHandle, job: &ScheduledJob) -> Result<String, String> {
    match job.kind.as_str() {
        KIND_CONTACT_SEARCH => run_contact_search(app, &job.request).await,
        KIND_AI_ENRICHMENT => run_ai_enrichment(app, job.reclassify_all).await,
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
        claim_due_job(db, now())
    })
    .await?;
    let Some(job) = claimed else {
        return Ok(());
    };
    println!("[automations] avvio {} \"{}\"", job.id, job.label);
    let outcome = execute(app, &job).await;
    println!("[automations] fine {} {:?}", job.id, outcome);
    let id = job.id.clone();
    blocking(app, move |db| finish_job(db, &id, outcome, now())).await?;
    use tauri::Emitter;
    let _ = app.emit("automations-changed", ());
    Ok(())
}

pub(crate) fn start(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Err(error) = blocking(&app, |db| release_interrupted_jobs(db, now())).await {
            eprintln!("[automations] ripristino fallito: {error}");
        }
        loop {
            tokio::time::sleep(TICK).await;
            if let Err(error) = tick(&app).await {
                eprintln!("[automations] {error}");
            }
        }
    });
}

#[tauri::command]
pub(crate) async fn list_automations(app: tauri::AppHandle) -> Result<Vec<ScheduledJob>, String> {
    blocking(&app, list_jobs).await
}

#[tauri::command]
pub(crate) async fn create_automation(
    app: tauri::AppHandle,
    job: NewJob,
) -> Result<ScheduledJob, String> {
    blocking(&app, move |db| create_job(db, &job, "app", now())).await
}

#[tauri::command]
pub(crate) async fn update_automation(
    app: tauri::AppHandle,
    id: String,
    patch: JobPatch,
) -> Result<ScheduledJob, String> {
    blocking(&app, move |db| update_job(db, &id, &patch, now())).await
}

#[tauri::command]
pub(crate) async fn delete_automation(app: tauri::AppHandle, id: String) -> Result<(), String> {
    blocking(&app, move |db| delete_job(db, &id)).await
}

#[tauri::command]
pub(crate) async fn run_automation_now(
    app: tauri::AppHandle,
    id: String,
) -> Result<ScheduledJob, String> {
    blocking(&app, move |db| run_job_now(db, &id, now())).await
}

#[tauri::command]
pub(crate) async fn sync_automation_prefs(
    app: tauri::AppHandle,
    prefs: AutomationPrefs,
) -> Result<(), String> {
    blocking(&app, move |db| save_prefs(db, &prefs)).await
}

#[tauri::command]
pub(crate) async fn mcp_command() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    Ok(format!("\"{}\" --mcp", exe.display()))
}
