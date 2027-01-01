use crate::lead_ai::LeadPlan;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

const KEY: &str = "paused_search";
const RESUME_MARGIN_SECS: i64 = 30;
const AI_RETRY_SECS: i64 = 3_600;
const CREDITS_RETRY_SECS: i64 = 6 * 3_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PauseReason {
    FreeReads,
    Credits,
    AiLimit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PausedSearch {
    pub(crate) query: String,
    pub(crate) plan: LeadPlan,
    pub(crate) reason: PauseReason,
    pub(crate) resume_at: i64,
    pub(crate) paused_at: i64,
}

pub(crate) fn classify(message: &str) -> Option<PauseReason> {
    let lower = message.to_lowercase();
    if message.starts_with(crate::lead_crawl::AI_LIMIT_STOP) {
        Some(PauseReason::AiLimit)
    } else if lower.contains("letture gratuite di oggi esaurite") {
        Some(PauseReason::FreeReads)
    } else if lower.contains("crediti context.dev esauriti")
        || lower.contains("crediti context.dev insufficienti")
    {
        Some(PauseReason::Credits)
    } else {
        None
    }
}

fn resume_time(reason: PauseReason, quota_reset: Option<i64>, now: i64) -> i64 {
    match reason {
        PauseReason::FreeReads => {
            quota_reset
                .filter(|reset| *reset > now)
                .unwrap_or_else(|| crate::contextdev::next_utc_midnight(now))
                + RESUME_MARGIN_SECS
        }
        PauseReason::AiLimit => now + AI_RETRY_SECS,
        PauseReason::Credits => now + CREDITS_RETRY_SECS,
    }
}

pub(crate) fn pause(
    db: &Connection,
    query: &str,
    plan: LeadPlan,
    message: &str,
    now: i64,
) -> Result<Option<PausedSearch>, String> {
    let Some((reason, resume_at)) = resume_after(db, message, now)? else {
        return Ok(None);
    };
    let paused = PausedSearch {
        query: query.trim().to_owned(),
        plan,
        reason,
        resume_at,
        paused_at: now,
    };
    crate::ai_registry::save_json_setting(db, KEY, &paused)?;
    Ok(Some(paused))
}

pub(crate) fn resume_after(
    db: &Connection,
    message: &str,
    now: i64,
) -> Result<Option<(PauseReason, i64)>, String> {
    let Some(reason) = classify(message) else {
        return Ok(None);
    };
    let quota_reset = crate::contextdev::load_keyless_quota(db)?.reset_at;
    let waits_for = match reason {
        PauseReason::Credits if crate::contextdev::load_settings(db)?.keyless_first => {
            PauseReason::FreeReads
        }
        other => other,
    };
    Ok(Some((reason, resume_time(waits_for, quota_reset, now))))
}

pub(crate) fn load(db: &Connection) -> Result<Option<PausedSearch>, String> {
    crate::ai_registry::load_json_setting(db, KEY)
}

pub(crate) fn clear(db: &Connection) -> Result<(), String> {
    db.execute("DELETE FROM app_settings WHERE key=?1", params![KEY])
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub(crate) async fn pause_search(
    app: tauri::AppHandle,
    query: String,
    plan: LeadPlan,
    message: String,
) -> Result<Option<PausedSearch>, String> {
    crate::database::blocking(move || {
        pause(
            &*crate::open_db(&app)?,
            &query,
            plan,
            &message,
            chrono::Utc::now().timestamp(),
        )
    })
    .await
}

#[tauri::command]
pub(crate) async fn get_paused_search(
    app: tauri::AppHandle,
) -> Result<Option<PausedSearch>, String> {
    crate::database::blocking(move || load(&*crate::open_db(&app)?)).await
}

#[tauri::command]
pub(crate) async fn clear_paused_search(app: tauri::AppHandle) -> Result<(), String> {
    crate::database::blocking(move || clear(&*crate::open_db(&app)?)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> LeadPlan {
        LeadPlan {
            category: Some("Enti religiosi".to_owned()),
            subcategory: Some("Parrocchia".to_owned()),
            web_query: "parrocchie".to_owned(),
            ..LeadPlan::default()
        }
    }

    #[test]
    fn search_pause_recognises_the_stops_that_come_back_on_their_own() {
        assert_eq!(
            classify(
                "Ricerca fermata: letture gratuite di oggi esaurite (si azzerano a mezzanotte UTC): aggiungi la chiave"
            ),
            Some(PauseReason::FreeReads)
        );
        assert_eq!(
            classify(&format!("{}: limite", crate::lead_crawl::AI_LIMIT_STOP)),
            Some(PauseReason::AiLimit)
        );
        assert_eq!(
            classify("Ricerca fermata: crediti context.dev esauriti: ricarica"),
            Some(PauseReason::Credits)
        );
        assert_eq!(classify("chiave context.dev non valida"), None);
        assert_eq!(classify("Nessun sito da esplorare"), None);
    }

    #[test]
    fn search_pause_waits_for_the_free_reads_reset_or_the_next_utc_midnight() {
        let now = 1_700_000_000;
        let midnight = (now / 86_400 + 1) * 86_400;
        assert_eq!(
            resume_time(PauseReason::FreeReads, None, now),
            midnight + RESUME_MARGIN_SECS
        );
        assert_eq!(
            resume_time(PauseReason::FreeReads, Some(now - 5), now),
            midnight + RESUME_MARGIN_SECS
        );
        assert_eq!(
            resume_time(PauseReason::FreeReads, Some(now + 600), now),
            now + 600 + RESUME_MARGIN_SECS
        );
        assert_eq!(
            resume_time(PauseReason::AiLimit, None, now),
            now + AI_RETRY_SECS
        );
    }

    #[test]
    fn search_pause_for_empty_credits_waits_for_the_free_reads_when_they_are_on() {
        let db = crate::test_support::migrated_db();
        let now = 1_700_000_000;
        let midnight = (now / 86_400 + 1) * 86_400;
        let message =
            "Ricerca fermata: crediti context.dev esauriti: ricarica o attendi il rinnovo";
        let saved = pause(&db, "scuole", plan(), message, now).unwrap().unwrap();
        assert_eq!(saved.reason, PauseReason::Credits);
        assert_eq!(saved.resume_at, midnight + RESUME_MARGIN_SECS);
        crate::ai_registry::save_setting(&db, "contextdev_keyless_first", "0").unwrap();
        let saved = pause(&db, "scuole", plan(), message, now).unwrap().unwrap();
        assert_eq!(saved.resume_at, now + CREDITS_RETRY_SECS);
    }

    #[test]
    fn search_pause_survives_a_restart_and_clears() {
        let db = crate::test_support::migrated_db();
        assert_eq!(load(&db).unwrap(), None);
        assert_eq!(
            pause(&db, "parrocchie", plan(), "errore qualunque", 10).unwrap(),
            None
        );
        assert_eq!(load(&db).unwrap(), None);
        let saved = pause(
            &db,
            "  parrocchie  ",
            plan(),
            "Ricerca fermata: letture gratuite di oggi esaurite",
            1_700_000_000,
        )
        .unwrap()
        .unwrap();
        assert_eq!(saved.reason, PauseReason::FreeReads);
        assert_eq!(saved.query, "parrocchie");
        assert_eq!(load(&db).unwrap(), Some(saved));
        clear(&db).unwrap();
        assert_eq!(load(&db).unwrap(), None);
    }
}
