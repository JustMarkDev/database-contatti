use crate::ai_runs::run_deterministic_catalog_pass;
use crate::{
    AI_LEASE_SECONDS, APP_SESSION_ID, AiClassificationRequest, AiEnrichmentReport, AiProgress,
    load_ai_candidate_ids, new_contact_id, normalize_orphaned_ai_runs, open_db, process_ai_run,
};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use tauri::Emitter;

pub(crate) fn empty_run_report() -> AiEnrichmentReport {
    AiEnrichmentReport {
        processed: 0,
        updated: 0,
        skipped: 0,
        errors: Vec::new(),
        misclassified: Vec::new(),
    }
}

fn mark_ai_run_failed(app: &tauri::AppHandle, run_id: &str, error: &str) {
    if let Ok(db) = open_db(app) {
        let _ = db.execute(
            "UPDATE ai_classification_runs
             SET status='failed', interruption_reason=?1,
                 owner_session=NULL, lease_expires_at=NULL
             WHERE id=?2 AND status IN ('running','pausing')",
            params![error, run_id],
        );
    }
    let _ = app.emit(
        "ai-progress",
        AiProgress {
            phase: "failed".to_owned(),
            processed: 0,
            total: 0,
            updated: 0,
            skipped: 0,
            error: Some(error.to_owned()),
            message: Some("Arricchimento fallito".to_owned()),
        },
    );
}

const MAX_BUSY_RETRIES: u32 = 20;
const BUSY_RETRY_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

fn is_transient_database_busy(error: &str) -> bool {
    error.starts_with("Database occupato")
        || error.contains("database is locked")
        || error.contains("database is busy")
}

pub(crate) fn spawn_ai_run(
    app: tauri::AppHandle,
    run_id: String,
    mut request: AiClassificationRequest,
) {
    tauri::async_runtime::spawn(async move {
        match prepare_selection(&app, request.selection.clone()).await {
            Ok(selection) => {
                request.selection = selection;
                let model = request.selection.run_model_label();
                if let Ok(db) = open_db(&app) {
                    let _ = db.execute(
                        "UPDATE ai_classification_runs SET model=?1 WHERE id=?2",
                        params![model, run_id],
                    );
                }
                let mut busy_retries = 0;
                loop {
                    match process_ai_run(
                        app.clone(),
                        run_id.clone(),
                        request.clone(),
                        model.clone(),
                    )
                    .await
                    {
                        Err(error)
                            if is_transient_database_busy(&error)
                                && busy_retries < MAX_BUSY_RETRIES =>
                        {
                            busy_retries += 1;
                            tokio::time::sleep(BUSY_RETRY_WAIT).await;
                        }
                        Err(error) => {
                            mark_ai_run_failed(&app, &run_id, &error);
                            break;
                        }
                        Ok(_) => break,
                    }
                }
            }
            Err(error) => mark_ai_run_failed(&app, &run_id, &error),
        }
    });
}

pub(crate) async fn prepare_selection(
    app: &tauri::AppHandle,
    mut selection: crate::ai_selection::ProviderSelection,
) -> Result<crate::ai_selection::ProviderSelection, String> {
    selection = selection.normalize()?;
    match selection.provider.as_str() {
        crate::ai_selection::PROVIDER_OPENCODE => {
            let status = crate::ai_opencode::detect_opencode().await?;
            if !status.available {
                return Err(format!(
                    "OpenCode non disponibile: {}",
                    status.error.unwrap_or_default()
                ));
            }
            let model = crate::ai_selection::strip_provider_prefix(
                crate::ai_selection::PROVIDER_OPENCODE,
                &selection.model,
            );
            if model.is_empty() {
                selection.model = status.selected_model;
            } else {
                selection.model = model;
            }
            if selection.effort.is_none() {
                selection.effort = status.selected_effort;
            }
        }
        crate::ai_selection::PROVIDER_CASCADE => {
            let (app_check, selection_check) = (app.clone(), selection.clone());
            crate::database::blocking(move || {
                let db = open_db(&app_check)?;
                crate::ai_registry::build_subq_client(&db, &selection_check, 60).map(|_| ())
            })
            .await?;
            let mut escalation = crate::ai_selection::ProviderSelection {
                provider: selection
                    .escalation_provider
                    .clone()
                    .unwrap_or_else(|| crate::ai_selection::PROVIDER_OPENCODE.to_owned()),
                model: selection.escalation_model.clone().unwrap_or_default(),
                effort: selection.escalation_effort.clone(),
                ..crate::ai_selection::ProviderSelection::default()
            };
            escalation = Box::pin(prepare_selection(app, escalation)).await?;
            selection.escalation_provider = Some(escalation.provider);
            selection.escalation_model = Some(escalation.model);
            selection.escalation_effort = escalation.effort;
        }
        _ => {}
    }
    selection.normalize()
}

fn create_ai_run(
    app: &tauri::AppHandle,
    run_id: &str,
    request: &AiClassificationRequest,
    provider: &str,
    model: &str,
) -> Result<usize, String> {
    let candidates = {
        let db = open_db(app)?;
        load_ai_candidate_ids(&db, &request.mode)?
    };
    if matches!(request.mode.as_str(), "follow_up" | "deterministic_audit") && candidates.is_empty()
    {
        return Err(if request.mode == "follow_up" {
            "Nessun contatto deterministico irrisolto da processare".to_owned()
        } else {
            "Nessun risultato deterministico da verificare con IA".to_owned()
        });
    }
    {
        let mut db = open_db(app)?;
        let now = chrono::Utc::now().timestamp();
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        normalize_orphaned_ai_runs(&tx, now)?;
        let active: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM ai_classification_runs
                 WHERE status IN ('running','pausing') AND lease_expires_at>=?1",
                params![now],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if active != 0 {
            return Err("È già attiva una classificazione IA".to_owned());
        }
        let paused: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM ai_classification_runs WHERE status='paused'",
                [],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if paused != 0 {
            return Err(
                "Esiste una classificazione in pausa: riprendila o annullarla prima di avviarne una nuova"
                    .to_owned(),
            );
        }
        let prompt_version = if request.mode == "geography" {
            "geography-v2"
        } else if provider == crate::ai_selection::PROVIDER_CASCADE {
            "cascade-snap-v1"
        } else {
            "taxonomy-v8-batch"
        };
        let deterministic_catalog_id: Option<String> = tx
            .query_row(
                "SELECT id FROM deterministic_rule_catalogs WHERE status='active'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| error.to_string())?;
        tx.execute(
            "INSERT INTO ai_classification_runs(
                id,model,profile,prompt_version,status,total,started_at,request_json,owner_session,lease_expires_at,provider,deterministic_catalog_id
             ) VALUES (?1,?2,?3,?4,'running',?5,?6,?7,?8,?9,?10,?11)",
            params![run_id, model, crate::ai_runs::AI_PROFILE_LABEL, prompt_version, candidates.len() as i64, chrono::Utc::now().to_rfc3339(),
                serde_json::to_string(&request).map_err(|e| e.to_string())?,
                APP_SESSION_ID.as_str(), now + AI_LEASE_SECONDS, provider, deterministic_catalog_id],
        ).map_err(|e| e.to_string())?;
        for (ordinal, contact_id) in candidates.iter().enumerate() {
            tx.execute(
                "INSERT INTO ai_run_candidates(run_id,contact_id,ordinal) VALUES (?1,?2,?3)",
                params![run_id, contact_id, ordinal as i64],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
    }
    Ok(candidates.len())
}

#[tauri::command]
pub(crate) async fn start_ai_classification(
    app: tauri::AppHandle,
    mut request: AiClassificationRequest,
) -> Result<AiEnrichmentReport, String> {
    request.thinking = true;
    request.timeout_seconds = request.timeout_seconds.max(600);
    let needs_default_escalation = request
        .selection
        .provider
        .trim()
        .eq_ignore_ascii_case(crate::ai_selection::PROVIDER_CASCADE)
        && request
            .selection
            .escalation_model
            .as_deref()
            .is_none_or(|model| model.trim().is_empty());
    if needs_default_escalation {
        let status = crate::ai_opencode::detect_opencode().await?;
        if !status.selected_model.is_empty() {
            request.selection.escalation_model = Some(status.selected_model);
        }
    }
    request.selection = request.selection.normalize()?;
    let provider = request.selection.provider.clone();
    let model = request.selection.run_model_label();
    if provider == crate::ai_selection::PROVIDER_CASCADE {
        let app = app.clone();
        let selection = request.selection.clone();
        crate::database::blocking(move || {
            let db = open_db(&app)?;
            crate::ai_registry::build_subq_client(&db, &selection, 60).map(|_| ())
        })
        .await?;
    } else {
        request.selection = prepare_selection(&app, request.selection).await?;
    }
    let run_id = new_contact_id();
    let queued = {
        let app = app.clone();
        let run_id = run_id.clone();
        let request = request.clone();
        crate::database::blocking(move || create_ai_run(&app, &run_id, &request, &provider, &model))
            .await?
    };
    let _ = app.emit(
        "ai-progress",
        AiProgress {
            phase: "ai".to_owned(),
            processed: 0,
            total: queued,
            updated: 0,
            skipped: 0,
            error: None,
            message: Some(format!("Arricchimento avviato · {queued} contatti in coda")),
        },
    );
    spawn_ai_run(app, run_id, request);
    Ok(empty_run_report())
}

pub(crate) fn process_deterministic_only_run(
    app: &tauri::AppHandle,
    run_id: &str,
) -> Result<AiEnrichmentReport, String> {
    let (total, mut report, model) = {
        let db = open_db(app)?;
        db.query_row(
            "SELECT total,processed,updated,skipped,model
             FROM ai_classification_runs WHERE id=?1",
            params![run_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)? as usize,
                    AiEnrichmentReport {
                        processed: row.get::<_, i64>(1)? as usize,
                        updated: row.get::<_, i64>(2)? as usize,
                        skipped: row.get::<_, i64>(3)? as usize,
                        errors: Vec::new(),
                        misclassified: Vec::new(),
                    },
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .map_err(|error| error.to_string())?
    };
    run_deterministic_catalog_pass(app, run_id, &mut report, total)?;

    let mut db = open_db(app)?;
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    let pending: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM ai_run_candidates WHERE run_id=?1 AND status='pending'",
            params![run_id],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if pending > 0 {
        tx.execute(
            "UPDATE ai_run_candidates SET status='skipped',processed_at=?1
             WHERE run_id=?2 AND status='pending'",
            params![chrono::Utc::now().to_rfc3339(), run_id],
        )
        .map_err(|error| error.to_string())?;
    }
    tx.execute(
        "UPDATE ai_classification_runs
         SET status='completed',finished_at=?1,
             owner_session=NULL,lease_expires_at=NULL
         WHERE id=?2",
        params![chrono::Utc::now().to_rfc3339(), run_id],
    )
    .map_err(|error| error.to_string())?;
    tx.commit().map_err(|error| error.to_string())?;
    let _ = app.emit(
        "ai-progress",
        crate::AiProgress {
            phase: "completed".to_owned(),
            processed: report.processed,
            total,
            updated: report.updated,
            skipped: report.skipped,
            error: None,
            message: Some(format!(
                "Passo 1 completato · {} aggiornati · {} saltati · catalogo {}",
                report.updated, report.skipped, model
            )),
        },
    );
    Ok(report)
}

#[cfg(test)]
mod busy_retry_tests {
    #[test]
    fn only_pool_and_lock_contention_is_retried() {
        assert!(super::is_transient_database_busy(
            "Database occupato da altre operazioni: riprovare tra poco"
        ));
        assert!(super::is_transient_database_busy("database is locked"));
        assert!(!super::is_transient_database_busy(
            "no such table: taxonomy_change_candidate_contacts"
        ));
        assert!(!super::is_transient_database_busy(
            "Controllo dell'esecuzione IA perso; elaborazione arrestata"
        ));
    }
}
