use crate::ai_typesafe::TypeSafeKeyView;
use serde::Deserialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

pub(crate) const SETTINGS_KEY: &str = "contextdev_api_key";
const ENV_KEY: &str = "CONTEXT_DEV_API_KEY";
const BASE_URL: &str = "https://api.context.dev/v1";
const SCRAPE_TIMEOUT_MS: u64 = 60_000;
const MAP_TIMEOUT_MS: u64 = 30_000;
const SEARCH_TIMEOUT_MS: u64 = 30_000;
const HTTP_TIMEOUT: Duration = Duration::from_secs(90);
const MAP_MAX_LINKS: &str = "1000";
const MAP_EXCLUDE_URL_REGEX: &str = r"(?i)(?:/feed/?$|/rss/?$|/wp-login(?:[-_.\/?#]|$)|/login(?:[-_.\/?#]|$)|/privacy(?:[-_.\/?#]|$)|/cookie(?:[-_.\/?#]|$)|/tag/|/author/|/page/\d+|/search(?:[-_.\/?#]|$))";
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
pub(crate) const EXCLUDED_DOMAINS: [&str; 15] = [
    "facebook.com",
    "instagram.com",
    "youtube.com",
    "linkedin.com",
    "x.com",
    "twitter.com",
    "wikipedia.org",
    "tripadvisor.it",
    "booking.com",
    "airbnb.com",
    "airbnb.it",
    "subito.it",
    "kijiji.it",
    "amazon.it",
    "ebay.it",
];

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ContextError {
    UsageExceeded,
    BudgetReached,
    RateLimited(Duration),
    Transient(String),
    Blocked,
    NotFound,
    BadRequest(String),
    Unauthorized(String),
    Failed(String),
}

impl ContextError {
    pub(crate) fn is_access_error(&self) -> bool {
        matches!(self, Self::Failed(message) if message.starts_with("WEBSITE_ACCESS_ERROR"))
    }

    pub(crate) fn is_site_failure(&self) -> bool {
        match self {
            Self::Blocked | Self::NotFound => true,
            Self::Failed(message) => {
                self.is_access_error()
                    || message.starts_with("indirizzo non pubblico")
                    || message.starts_with("URL non http")
                    || message.starts_with("PDF_IMAGES_ONLY")
                    || message.contains("HTTP 404")
                    || message.contains("HTTP 410")
            }
            _ => false,
        }
    }
}

impl std::fmt::Display for ContextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UsageExceeded => write!(
                f,
                "crediti context.dev esauriti: ricarica o attendi il rinnovo, poi rilancia la ricerca"
            ),
            Self::BudgetReached => write!(f, "tetto di crediti della ricerca raggiunto"),
            Self::RateLimited(_) => write!(f, "troppe richieste context.dev in parallelo"),
            Self::Transient(message) => write!(f, "context.dev non disponibile: {message}"),
            Self::Blocked => write!(f, "pagina bloccata dal sito"),
            Self::NotFound => write!(f, "pagina non trovata"),
            Self::BadRequest(message) => write!(f, "richiesta context.dev non valida: {message}"),
            Self::Unauthorized(message) => {
                write!(
                    f,
                    "chiave context.dev non valida o senza permessi: {message}"
                )
            }
            Self::Failed(message) => write!(f, "{message}"),
        }
    }
}

fn retry_delay(error: &ContextError, attempt: u32) -> Option<Duration> {
    match error {
        ContextError::RateLimited(wait) if attempt < 2 => Some(*wait),
        ContextError::Transient(_) if attempt < 2 => Some(Duration::from_secs(1 << attempt)),
        ContextError::Blocked if attempt < 1 => Some(Duration::from_secs(1)),
        _ => None,
    }
}

#[derive(Deserialize, Default)]
struct ErrorBody {
    message: Option<String>,
    error_data: Option<serde_json::Value>,
}

fn api_error(status: u16, body: &str, retry_after: Option<u64>) -> ContextError {
    let error: ErrorBody = serde_json::from_str(body).unwrap_or_default();
    let message = error.message.unwrap_or_else(|| format!("HTTP {status}"));
    match status {
        402 => ContextError::UsageExceeded,
        429 => {
            let seconds = retry_after
                .or_else(|| error.error_data?.get("retry_after_seconds")?.as_u64())
                .unwrap_or(5);
            ContextError::RateLimited(Duration::from_secs(seconds).min(MAX_RETRY_AFTER))
        }
        400 => ContextError::BadRequest(message),
        401 | 403 => ContextError::Unauthorized(message),
        404 | 410 => ContextError::NotFound,
        408 | 500..=599 => ContextError::Transient(message),
        _ => ContextError::Failed(message),
    }
}

fn key_metadata(body: &str) -> (u64, Option<i64>) {
    let value: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let metadata = &value["key_metadata"];
    (
        metadata["credits_consumed"].as_u64().unwrap_or(0),
        metadata["credits_remaining"].as_i64(),
    )
}

fn check_public_host(host: &str) -> Result<(), ContextError> {
    if host.is_empty() || crate::discovery::is_internal_host(host) {
        return Err(ContextError::Failed(format!(
            "indirizzo non pubblico: {host}"
        )));
    }
    Ok(())
}

fn check_public_url(url: &str) -> Result<(), ContextError> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(ContextError::Failed(format!("URL non http: {url}")));
    }
    check_public_host(&crate::discovery::url_host(url).unwrap_or_default())
}

#[derive(Deserialize)]
struct ScrapeOutput {
    success: Option<bool>,
    data: Option<String>,
    error_code: Option<String>,
    message: Option<String>,
}

#[derive(Deserialize)]
struct ScrapeResponse {
    url: String,
    html: Option<ScrapeOutput>,
    markdown: Option<ScrapeOutput>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ScrapedPage {
    pub(crate) final_url: String,
    pub(crate) content: String,
}

fn scraped(body: &str, markdown: bool) -> Result<ScrapedPage, ContextError> {
    let response: ScrapeResponse = serde_json::from_str(body).map_err(|error| {
        ContextError::Failed(format!("risposta context.dev Scrape non valida: {error}"))
    })?;
    let output = if markdown {
        response.markdown
    } else {
        response.html
    }
    .ok_or_else(|| ContextError::Failed("formato mancante nella risposta".to_owned()))?;
    if let (Some(true), Some(content)) = (output.success, output.data) {
        return Ok(ScrapedPage {
            final_url: response.url,
            content,
        });
    }
    let code = output.error_code.unwrap_or_default();
    let message = output.message.unwrap_or_else(|| code.clone());
    Err(match code.as_str() {
        "WEBSITE_BLOCKED" => ContextError::Blocked,
        "NOT_FOUND" => ContextError::NotFound,
        "INTERNAL_ERROR" | "REQUEST_TIMEOUT" => ContextError::Transient(message),
        _ => ContextError::Failed(format!("{code}: {message}")),
    })
}

#[derive(Debug, Deserialize, PartialEq)]
pub(crate) struct MappedUrl {
    pub(crate) url: String,
    #[serde(default)]
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) description: String,
}

#[derive(Deserialize)]
struct MapResponse {
    urls: Vec<MappedUrl>,
}

fn mapped(body: &str) -> Result<Vec<MappedUrl>, ContextError> {
    serde_json::from_str::<MapResponse>(body)
        .map(|response| response.urls)
        .map_err(|error| {
            ContextError::Failed(format!("risposta context.dev Map non valida: {error}"))
        })
}

#[derive(Debug, Deserialize, PartialEq)]
pub(crate) struct SearchHit {
    pub(crate) url: String,
    #[serde(default)]
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) description: String,
}

#[derive(Deserialize)]
struct SearchResponse {
    results: Vec<SearchHit>,
}

fn searched(body: &str) -> Result<Vec<SearchHit>, ContextError> {
    serde_json::from_str::<SearchResponse>(body)
        .map(|response| response.results)
        .map_err(|error| {
            ContextError::Failed(format!("risposta context.dev Search non valida: {error}"))
        })
}

#[derive(Debug, Default, Deserialize, PartialEq)]
pub(crate) struct MapsPlace {
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) website: Option<String>,
    #[serde(default)]
    pub(crate) google_category: Vec<String>,
    #[serde(default)]
    pub(crate) city: Option<String>,
    #[serde(default)]
    pub(crate) address: Option<String>,
    #[serde(default)]
    pub(crate) postal_code: Option<String>,
    #[serde(default)]
    pub(crate) open_status: Option<String>,
}

#[derive(Deserialize)]
struct MapsData {
    #[serde(default)]
    results: Vec<MapsPlace>,
}

#[derive(Deserialize)]
struct MapsOutput {
    success: Option<bool>,
    data: Option<MapsData>,
    error_code: Option<String>,
    message: Option<String>,
}

#[derive(Deserialize)]
struct MapsResponse {
    parsed: MapsOutput,
}

fn maps_places(body: &str) -> Result<Vec<MapsPlace>, ContextError> {
    let response: MapsResponse = serde_json::from_str(body).map_err(|error| {
        ContextError::Failed(format!("risposta context.dev Maps non valida: {error}"))
    })?;
    let parsed = response.parsed;
    match (parsed.success, parsed.data) {
        (Some(true), Some(data)) => Ok(data
            .results
            .into_iter()
            .filter(|place| place.open_status.as_deref() != Some("PERMANENTLY_CLOSED"))
            .collect()),
        _ => Err(ContextError::Failed(format!(
            "{}: {}",
            parsed.error_code.unwrap_or_default(),
            parsed.message.unwrap_or_default()
        ))),
    }
}

fn maps_search_url(query: &str) -> String {
    let words: Vec<String> = query
        .split_whitespace()
        .map(|word| {
            word.bytes()
                .map(|byte| match byte {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                        (byte as char).to_string()
                    }
                    _ => format!("%{byte:02X}"),
                })
                .collect()
        })
        .collect();
    format!("https://www.google.com/maps/search/{}/", words.join("+"))
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub(crate) struct Refill {
    pub(crate) at: String,
    pub(crate) credits: i64,
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub(crate) struct AutoTopup {
    pub(crate) enabled: bool,
    pub(crate) monthly_budget_credits: Option<i64>,
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub(crate) struct Plan {
    pub(crate) name: String,
    pub(crate) concurrent_requests: Option<usize>,
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub(crate) struct Usage {
    pub(crate) credits_remaining: i64,
    pub(crate) next_refill: Option<Refill>,
    pub(crate) auto_topup: AutoTopup,
    #[serde(default)]
    pub(crate) plan: Option<Plan>,
}

impl Usage {
    pub(crate) fn concurrency(&self) -> Option<usize> {
        self.plan
            .as_ref()
            .and_then(|plan| plan.concurrent_requests)
            .filter(|limit| *limit > 0)
            .map(|limit| limit.min(MAX_CONCURRENCY))
    }

    pub(crate) fn spend_guard(&self) -> Result<(), String> {
        if self.auto_topup.enabled && self.auto_topup.monthly_budget_credits.is_none() {
            return Err("Auto-Topup di context.dev è attivo senza budget mensile: disattivalo o imposta un budget nel pannello context.dev prima di avviare la ricerca.".to_owned());
        }
        Ok(())
    }

    pub(crate) fn budget(
        &self,
        settings: &ContextDevSettings,
        request_cap: u64,
    ) -> Result<u64, String> {
        self.spend_guard()?;
        let available = self.credits_remaining - settings.reserve as i64;
        if available <= 0 {
            return Err(format!(
                "Crediti context.dev insufficienti: {} rimasti, riserva {}.{}",
                self.credits_remaining,
                settings.reserve,
                self.next_refill
                    .as_ref()
                    .map(|refill| format!(" Rinnovo il {}.", refill.at))
                    .unwrap_or_default()
            ));
        }
        Ok([settings.max_credits_per_run, request_cap]
            .into_iter()
            .filter(|cap| *cap > 0)
            .fold(available as u64, u64::min))
    }
}

pub(crate) struct ContextDev {
    http: reqwest::Client,
    key: String,
    slots: tokio::sync::Semaphore,
    concurrency: usize,
    credits_used: AtomicU64,
    credits_remaining: AtomicI64,
    budget: Option<u64>,
    halted: Mutex<Option<ContextError>>,
    bad_requests_in_a_row: AtomicU64,
    #[cfg(test)]
    pub(crate) log: Mutex<Vec<CallLog>>,
}

#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct CallLog {
    pub(crate) kind: &'static str,
    pub(crate) target: String,
    pub(crate) millis: u128,
    pub(crate) credits: u64,
    pub(crate) status: u16,
    pub(crate) items: Option<usize>,
}

const MAX_BAD_REQUESTS_IN_A_ROW: u64 = 3;

impl ContextDev {
    pub(crate) fn new(
        key: String,
        concurrency: usize,
        budget: Option<u64>,
    ) -> Result<Self, String> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(HTTP_TIMEOUT)
                .build()
                .map_err(|error| error.to_string())?,
            key,
            slots: tokio::sync::Semaphore::new(concurrency.max(1)),
            concurrency: concurrency.max(1),
            credits_used: AtomicU64::new(0),
            credits_remaining: AtomicI64::new(-1),
            budget,
            halted: Mutex::new(None),
            bad_requests_in_a_row: AtomicU64::new(0),
            #[cfg(test)]
            log: Mutex::new(Vec::new()),
        })
    }

    pub(crate) fn concurrency(&self) -> usize {
        self.concurrency
    }

    pub(crate) fn credits_used(&self) -> u64 {
        self.credits_used.load(Ordering::Relaxed)
    }

    pub(crate) fn credits_remaining(&self) -> Option<i64> {
        Some(self.credits_remaining.load(Ordering::Relaxed)).filter(|credits| *credits >= 0)
    }

    fn refusal(&self, cost: u64) -> Option<ContextError> {
        if let Some(error) = self.halted.lock().ok()?.clone() {
            return Some(error);
        }
        self.budget
            .is_some_and(|budget| self.credits_used() + cost > budget)
            .then_some(ContextError::BudgetReached)
    }

    pub(crate) fn stop_reason(&self) -> Option<ContextError> {
        self.refusal(1)
    }

    fn note_status(&self, status: u16, error: Option<&ContextError>) {
        let halt = match (status, error) {
            (400, _) => {
                let streak = self.bad_requests_in_a_row.fetch_add(1, Ordering::Relaxed) + 1;
                (streak >= MAX_BAD_REQUESTS_IN_A_ROW).then(|| {
                    ContextError::BadRequest(format!(
                        "{streak} richieste rifiutate di fila, ricerca fermata"
                    ))
                })
            }
            (_, Some(error @ (ContextError::UsageExceeded | ContextError::Unauthorized(_)))) => {
                Some(error.clone())
            }
            _ => {
                self.bad_requests_in_a_row.store(0, Ordering::Relaxed);
                None
            }
        };
        if let (Some(halt), Ok(mut halted)) = (halt, self.halted.lock()) {
            halted.get_or_insert(halt);
        }
    }

    async fn send_once(&self, request: reqwest::RequestBuilder) -> Result<String, ContextError> {
        let _slot = self
            .slots
            .acquire()
            .await
            .map_err(|error| ContextError::Transient(error.to_string()))?;
        #[cfg(test)]
        let (started, probe) = (std::time::Instant::now(), request.try_clone());
        let response = request
            .bearer_auth(&self.key)
            .send()
            .await
            .map_err(|error| ContextError::Transient(error.to_string()))?;
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok()?.trim().parse().ok());
        let body = response
            .text()
            .await
            .map_err(|error| ContextError::Transient(error.to_string()))?;
        let (consumed, remaining) = key_metadata(&body);
        #[cfg(test)]
        if let Some(Ok(built)) = probe.map(|probe| probe.build()) {
            let path = built.url().path().to_owned();
            let sent: serde_json::Value = built
                .body()
                .and_then(|body| body.as_bytes())
                .and_then(|bytes| serde_json::from_slice(bytes).ok())
                .unwrap_or_default();
            let kind = match path.as_str() {
                "/v1/web/urls" => "map",
                "/v1/web/scrape" => "scrape",
                "/v1/web/search" => "search",
                _ => "other",
            };
            let target = sent["url"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| {
                    built
                        .url()
                        .query_pairs()
                        .find(|(key, _)| key == "domain")
                        .map(|(_, value)| value.into_owned())
                })
                .unwrap_or(path);
            let items = (kind == "map")
                .then(|| {
                    serde_json::from_str::<serde_json::Value>(&body)
                        .ok()
                        .and_then(|value| Some(value["urls"].as_array()?.len()))
                })
                .flatten();
            if let Ok(mut log) = self.log.lock() {
                log.push(CallLog {
                    kind,
                    target,
                    millis: started.elapsed().as_millis(),
                    credits: consumed,
                    status,
                    items,
                });
            }
        }
        self.credits_used.fetch_add(consumed, Ordering::Relaxed);
        if let Some(remaining) = remaining {
            self.credits_remaining.store(remaining, Ordering::Relaxed);
        }
        let result = if (200..300).contains(&status) {
            Ok(body)
        } else {
            Err(api_error(status, &body, retry_after))
        };
        self.note_status(status, result.as_ref().err());
        result
    }

    async fn call<T>(
        &self,
        cost: u64,
        retry_transient: bool,
        request: impl Fn(&reqwest::Client) -> reqwest::RequestBuilder,
        parse: impl Fn(&str) -> Result<T, ContextError>,
    ) -> Result<T, ContextError> {
        let mut attempt = 0;
        loop {
            if let Some(error) = self.refusal(cost) {
                return Err(error);
            }
            let error = match self.send_once(request(&self.http)).await {
                Ok(body) => match parse(&body) {
                    Ok(value) => return Ok(value),
                    Err(error) => error,
                },
                Err(error) => error,
            };
            let delay = retry_delay(&error, attempt)
                .filter(|_| retry_transient || !matches!(error, ContextError::Transient(_)))
                .ok_or(error)?;
            attempt += 1;
            tokio::time::sleep(delay).await;
        }
    }

    async fn scrape(&self, url: &str, markdown: bool) -> Result<ScrapedPage, ContextError> {
        check_public_url(url)?;
        let mut shared = serde_json::json!({ "country": "it", "mainContentOnly": false });
        if markdown {
            shared["parsers"] = serde_json::json!({ "pdf": { "ocr": "off" } });
        }
        let body = serde_json::json!({
            "url": url,
            "formats": { "html": !markdown, "markdown": markdown },
            "sharedParams": shared,
            "timeoutOpts": { "milliseconds": SCRAPE_TIMEOUT_MS, "behavior": "fail" },
        });
        self.call(
            1,
            true,
            |http| http.post(format!("{BASE_URL}/web/scrape")).json(&body),
            |response| scraped(response, markdown),
        )
        .await
    }

    pub(crate) async fn scrape_html(&self, url: &str) -> Result<ScrapedPage, ContextError> {
        self.scrape(url, false).await
    }

    pub(crate) async fn scrape_markdown(&self, url: &str) -> Result<ScrapedPage, ContextError> {
        self.scrape(url, true).await
    }

    pub(crate) async fn map(
        &self,
        domain: &str,
        url_regex: Option<&str>,
        search: Option<&str>,
        directory: bool,
    ) -> Result<Vec<MappedUrl>, ContextError> {
        check_public_host(domain)?;
        let timeout = MAP_TIMEOUT_MS.to_string();
        let mut query = vec![
            ("domain", domain),
            ("maxLinks", MAP_MAX_LINKS),
            ("timeoutOpts[milliseconds]", timeout.as_str()),
            ("timeoutOpts[behavior]", "fail"),
        ];
        if directory {
            query.push(("excludeUrlRegex", MAP_EXCLUDE_URL_REGEX));
        }
        query.extend(url_regex.map(|regex| ("urlRegex", regex)));
        query.extend(search.map(|text| ("search", text)));
        self.call(
            if search.is_some() { 2 } else { 1 },
            false,
            |http| http.get(format!("{BASE_URL}/web/urls")).query(&query),
            mapped,
        )
        .await
    }

    pub(crate) async fn search(&self, query: &str) -> Result<Vec<SearchHit>, ContextError> {
        let body = serde_json::json!({
            "query": query,
            "numResults": 10,
            "country": "it",
            "languages": ["it"],
            "excludeDomains": EXCLUDED_DOMAINS,
            "timeoutOpts": { "milliseconds": SEARCH_TIMEOUT_MS, "behavior": "fail" },
        });
        self.call(
            1,
            true,
            |http| http.post(format!("{BASE_URL}/web/search")).json(&body),
            searched,
        )
        .await
    }

    pub(crate) async fn scrape_maps(&self, query: &str) -> Result<Vec<MapsPlace>, ContextError> {
        let body = serde_json::json!({
            "url": maps_search_url(query),
            "formats": { "parse": true },
            "parseParams": { "type": "prebuilt", "parser": "google-maps" },
            "timeoutOpts": { "milliseconds": SCRAPE_TIMEOUT_MS, "behavior": "fail" },
        });
        self.call(
            1,
            true,
            |http| http.post(format!("{BASE_URL}/web/scrape")).json(&body),
            maps_places,
        )
        .await
    }

    pub(crate) async fn usage(&self) -> Result<Usage, ContextError> {
        self.call(
            0,
            true,
            |http| http.get(format!("{BASE_URL}/org/usage")),
            |body| {
                serde_json::from_str(body).map_err(|error| {
                    ContextError::Failed(format!("risposta context.dev Usage non valida: {error}"))
                })
            },
        )
        .await
    }
}

pub(crate) fn maps_enabled(db: &rusqlite::Connection) -> Result<bool, String> {
    Ok(crate::ai_registry::load_setting(db, MAPS_KEY)?.as_deref() == Some("1"))
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, Deserialize)]
pub(crate) struct ContextDevSettings {
    pub(crate) concurrency: usize,
    pub(crate) maps_enabled: bool,
    pub(crate) reserve: u64,
    pub(crate) max_credits_per_run: u64,
}

fn number_setting(db: &rusqlite::Connection, key: &str, default: u64) -> Result<u64, String> {
    Ok(crate::ai_registry::load_setting(db, key)?
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(default))
}

pub(crate) fn load_settings(db: &rusqlite::Connection) -> Result<ContextDevSettings, String> {
    Ok(ContextDevSettings {
        concurrency: concurrency(db)?,
        maps_enabled: maps_enabled(db)?,
        reserve: number_setting(db, RESERVE_KEY, DEFAULT_RESERVE)?,
        max_credits_per_run: number_setting(db, RUN_CAP_KEY, DEFAULT_MAX_CREDITS_PER_RUN)?,
    })
}

#[tauri::command]
pub(crate) async fn get_contextdev_settings(
    app: tauri::AppHandle,
) -> Result<ContextDevSettings, String> {
    crate::database::blocking(move || load_settings(&*crate::open_db(&app)?)).await
}

#[tauri::command]
pub(crate) async fn set_contextdev_settings(
    app: tauri::AppHandle,
    settings: ContextDevSettings,
) -> Result<ContextDevSettings, String> {
    crate::database::blocking(move || {
        let db = crate::open_db(&app)?;
        let concurrency = settings.concurrency.clamp(1, MAX_CONCURRENCY).to_string();
        crate::ai_registry::save_setting(&db, CONCURRENCY_KEY, &concurrency)?;
        crate::ai_registry::save_setting(
            &db,
            MAPS_KEY,
            if settings.maps_enabled { "1" } else { "0" },
        )?;
        crate::ai_registry::save_setting(&db, RESERVE_KEY, &settings.reserve.to_string())?;
        crate::ai_registry::save_setting(
            &db,
            RUN_CAP_KEY,
            &settings.max_credits_per_run.to_string(),
        )?;
        load_settings(&db)
    })
    .await
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct UsageView {
    pub(crate) usage: Usage,
    pub(crate) problem: Option<String>,
}

#[tauri::command]
pub(crate) async fn get_contextdev_usage(app: tauri::AppHandle) -> Result<UsageView, String> {
    let (key, settings) = crate::database::blocking({
        let app = app.clone();
        move || {
            let db = crate::open_db(&app)?;
            Ok((resolve_key(&db)?, load_settings(&db)?))
        }
    })
    .await?;
    let key = key.ok_or_else(|| "Chiave context.dev mancante".to_owned())?;
    let usage = ContextDev::new(key, 1, None)?
        .usage()
        .await
        .map_err(|error| error.to_string())?;
    if let Some(detected) = usage.concurrency() {
        crate::database::blocking(move || remember_concurrency(&*crate::open_db(&app)?, detected))
            .await?;
    }
    let problem = usage.budget(&settings, 0).err();
    Ok(UsageView { usage, problem })
}

fn env_key() -> Option<String> {
    std::env::var(ENV_KEY)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

const CONCURRENCY_KEY: &str = "contextdev_concurrency";
const MAPS_KEY: &str = "contextdev_maps_enabled";
const RESERVE_KEY: &str = "contextdev_reserve";
const RUN_CAP_KEY: &str = "contextdev_max_credits_per_run";
const DEFAULT_RESERVE: u64 = 100;
const DEFAULT_MAX_CREDITS_PER_RUN: u64 = 500;
const DEFAULT_CONCURRENCY: usize = 2;
const MAX_CONCURRENCY: usize = 500;

pub(crate) fn remember_concurrency(db: &rusqlite::Connection, value: usize) -> Result<(), String> {
    crate::ai_registry::save_setting(
        db,
        CONCURRENCY_KEY,
        &value.clamp(1, MAX_CONCURRENCY).to_string(),
    )
}

pub(crate) fn concurrency(db: &rusqlite::Connection) -> Result<usize, String> {
    Ok(crate::ai_registry::load_setting(db, CONCURRENCY_KEY)?
        .and_then(|value| value.trim().parse::<usize>().ok())
        .map_or(DEFAULT_CONCURRENCY, |value| value.clamp(1, MAX_CONCURRENCY)))
}

pub(crate) fn resolve_key(db: &rusqlite::Connection) -> Result<Option<String>, String> {
    if let Some(key) = env_key() {
        return Ok(Some(key));
    }
    Ok(crate::ai_registry::load_setting(db, SETTINGS_KEY)?
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty()))
}

fn key_view(app: &tauri::AppHandle) -> Result<TypeSafeKeyView, String> {
    if env_key().is_some() {
        return Ok(TypeSafeKeyView {
            configured: true,
            from_env: true,
        });
    }
    let db = crate::open_db(app)?;
    Ok(TypeSafeKeyView {
        configured: resolve_key(&db)?.is_some(),
        from_env: false,
    })
}

#[tauri::command]
pub(crate) async fn get_contextdev_api_key(
    app: tauri::AppHandle,
) -> Result<TypeSafeKeyView, String> {
    crate::database::blocking(move || key_view(&app)).await
}

#[tauri::command]
pub(crate) async fn set_contextdev_api_key(
    app: tauri::AppHandle,
    api_key: String,
) -> Result<TypeSafeKeyView, String> {
    crate::database::blocking(move || {
        let trimmed = api_key.trim();
        let db = crate::open_db(&app)?;
        if trimmed.is_empty() {
            db.execute(
                "DELETE FROM app_settings WHERE key=?1",
                rusqlite::params![SETTINGS_KEY],
            )
            .map_err(|error| error.to_string())?;
        } else {
            crate::ai_registry::save_setting(&db, SETTINGS_KEY, trimmed)?;
        }
        key_view(&app)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_exclude_regex_is_short_and_matches_privacy_variants() {
        assert!(MAP_EXCLUDE_URL_REGEX.len() <= 256);
        let regex = regex::Regex::new(MAP_EXCLUDE_URL_REGEX).expect("valid RE2");
        for url in [
            "https://example.test/privacy-policy",
            "https://example.test/cookie-policy",
            "https://example.test/wp-login.php",
            "https://example.test/login",
        ] {
            assert!(regex.is_match(url), "{url}");
        }
        assert!(!regex.is_match("https://example.test/contatti"));
    }

    #[test]
    fn contextdev_scrape_returns_final_url_and_html_or_the_output_error() {
        let ok = r#"{"url":"https://www.scuola.example.test/contatti","request_id":"r",
            "html":{"requested":true,"success":true,"data":"<a href=\"mailto:utente@example.test\">x</a>"},
            "markdown":{"requested":false,"success":null,"data":null},
            "key_metadata":{"credits_consumed":1,"credits_remaining":999}}"#;
        assert_eq!(
            scraped(ok, false).unwrap(),
            ScrapedPage {
                final_url: "https://www.scuola.example.test/contatti".to_owned(),
                content: "<a href=\"mailto:utente@example.test\">x</a>".to_owned(),
            }
        );
        let failed = |code: &str| {
            scraped(
                &format!(
                    r#"{{"url":"https://a.example.test/","html":{{"requested":true,"success":false,"data":null,"error_code":"{code}","message":"m"}}}}"#
                ),
                false,
            )
            .unwrap_err()
        };
        assert_eq!(failed("WEBSITE_BLOCKED"), ContextError::Blocked);
        assert_eq!(failed("NOT_FOUND"), ContextError::NotFound);
        assert_eq!(
            failed("INTERNAL_ERROR"),
            ContextError::Transient("m".to_owned())
        );
        assert_eq!(
            failed("REQUEST_TIMEOUT"),
            ContextError::Transient("m".to_owned())
        );
        assert_eq!(
            failed("PDF_IMAGES_ONLY"),
            ContextError::Failed("PDF_IMAGES_ONLY: m".to_owned())
        );
        assert!(matches!(
            scraped("<html>", false),
            Err(ContextError::Failed(_))
        ));
    }

    #[test]
    fn contextdev_http_errors_map_to_the_retry_policy() {
        assert_eq!(api_error(402, "{}", None), ContextError::UsageExceeded);
        assert_eq!(
            api_error(429, "{}", Some(7)),
            ContextError::RateLimited(Duration::from_secs(7))
        );
        assert_eq!(
            api_error(429, r#"{"error_data":{"retry_after_seconds":3}}"#, None),
            ContextError::RateLimited(Duration::from_secs(3))
        );
        assert_eq!(
            api_error(429, "", Some(600)),
            ContextError::RateLimited(MAX_RETRY_AFTER)
        );
        assert_eq!(
            api_error(400, r#"{"message":"bad url"}"#, None),
            ContextError::BadRequest("bad url".to_owned())
        );
        assert!(matches!(
            api_error(503, "", None),
            ContextError::Transient(_)
        ));
        assert!(matches!(
            api_error(401, "", None),
            ContextError::Unauthorized(_)
        ));
        assert_eq!(api_error(404, "{}", None), ContextError::NotFound);
        assert_eq!(api_error(410, "{}", None), ContextError::NotFound);

        let rate = ContextError::RateLimited(Duration::from_secs(4));
        assert_eq!(retry_delay(&rate, 1), Some(Duration::from_secs(4)));
        assert_eq!(retry_delay(&rate, 2), None);
        let transient = ContextError::Transient(String::new());
        assert_eq!(retry_delay(&transient, 0), Some(Duration::from_secs(1)));
        assert_eq!(retry_delay(&transient, 1), Some(Duration::from_secs(2)));
        assert_eq!(retry_delay(&transient, 2), None);
        assert!(retry_delay(&ContextError::Blocked, 0).is_some());
        assert_eq!(retry_delay(&ContextError::Blocked, 1), None);
        for never in [
            ContextError::UsageExceeded,
            ContextError::NotFound,
            ContextError::BadRequest(String::new()),
        ] {
            assert_eq!(retry_delay(&never, 0), None);
        }

        let failed = |code: &str| ContextError::Failed(format!("{code}: m"));
        assert!(failed("WEBSITE_ACCESS_ERROR").is_access_error());
        assert!(!ContextError::Blocked.is_access_error());
        assert!(!failed("PDF_IMAGES_ONLY").is_access_error());
        assert!(ContextError::NotFound.is_site_failure());
        assert!(ContextError::Blocked.is_site_failure());
        assert!(!ContextError::BadRequest(String::new()).is_site_failure());
        assert!(!ContextError::Unauthorized(String::new()).is_site_failure());
        assert!(failed("WEBSITE_ACCESS_ERROR").is_site_failure());
        assert!(failed("HTTP 404").is_site_failure());
        assert!(failed("HTTP 410").is_site_failure());
        assert!(failed("indirizzo non pubblico: x").is_site_failure());
        assert!(failed("URL non http: ftp://x").is_site_failure());
        assert!(failed("PDF_IMAGES_ONLY: scanned").is_site_failure());
        assert!(!failed("risposta context.dev Map non valida").is_site_failure());
        assert!(!failed("INVALID_RESPONSE").is_site_failure());
        assert!(!transient.is_site_failure());
    }

    #[test]
    fn contextdev_counts_credits_and_parses_map_search_and_usage() {
        assert_eq!(
            key_metadata(r#"{"key_metadata":{"credits_consumed":2,"credits_remaining":5}}"#),
            (2, Some(5))
        );
        assert_eq!(key_metadata("not json"), (0, None));

        let urls = mapped(
            r#"{"success":true,"domain":"a.example.test","request_id":"r","urls":[
            {"url":"https://a.example.test/referente-bullismo","title":"Referente bullismo"},
            {"url":"https://a.example.test/"}]}"#,
        )
        .unwrap();
        assert_eq!(urls[0].title, "Referente bullismo");
        assert_eq!(urls[1].description, "");

        let hits = searched(
            r#"{"query":"q","request_id":"r","cache_metadata":{"status":"miss","age_ms":0},"results":[
            {"url":"https://prolocox.example.test/","title":"Pro Loco X","description":"d","relevance":"high",
             "markdown":{"markdown":null,"code":"NOT_REQUESTED"},"highlights":{"highlights":null,"code":"NOT_REQUESTED"}}]}"#,
        )
        .unwrap();
        assert_eq!(hits[0].title, "Pro Loco X");

        let usage = |topup: &str| -> Usage {
            serde_json::from_str(&format!(
                r#"{{"credits_remaining":900,"period":null,"next_refill":{{"at":"2026-11-01T00:00:00Z","credits":1000}},"auto_topup":{topup},"request_id":"r"}}"#
            ))
            .unwrap()
        };
        let unbounded =
            usage(r#"{"enabled":true,"credits_used_this_period":0,"monthly_budget_credits":null}"#);
        assert!(unbounded.spend_guard().is_err());
        assert!(
            usage(r#"{"enabled":true,"credits_used_this_period":0,"monthly_budget_credits":5000}"#)
                .spend_guard()
                .is_ok()
        );
        let off = usage(
            r#"{"enabled":false,"credits_used_this_period":0,"monthly_budget_credits":null}"#,
        );
        assert!(off.spend_guard().is_ok());
        let settings = |reserve, max_credits_per_run| ContextDevSettings {
            concurrency: 2,
            maps_enabled: false,
            reserve,
            max_credits_per_run,
        };
        assert_eq!(off.budget(&settings(100, 0), 0), Ok(800));
        assert_eq!(off.budget(&settings(100, 500), 0), Ok(500));
        assert_eq!(off.budget(&settings(100, 500), 40), Ok(40));
        assert!(
            off.budget(&settings(900, 500), 0)
                .unwrap_err()
                .contains("insufficienti")
        );
        assert!(unbounded.budget(&settings(0, 0), 0).is_err());
        assert_eq!(off.concurrency(), None);
        assert_eq!(off.next_refill.unwrap().credits, 1000);

        let with_plan = |plan: &str| -> Usage {
            serde_json::from_str(&format!(
                r#"{{"credits_remaining":900,"next_refill":null,"auto_topup":{{"enabled":false,"monthly_budget_credits":null}},"plan":{plan}}}"#
            ))
            .unwrap()
        };
        let pro =
            with_plan(r#"{"name":"Pro","concurrent_requests":100,"requests_per_minute":null}"#);
        assert_eq!(pro.concurrency(), Some(100));
        assert_eq!(pro.plan.as_ref().unwrap().name, "Pro");
        assert_eq!(
            with_plan(r#"{"name":"Scale","concurrent_requests":500,"requests_per_minute":null}"#)
                .concurrency(),
            Some(500)
        );
        assert_eq!(
            with_plan(
                r#"{"name":"Enterprise","concurrent_requests":5000,"requests_per_minute":null}"#
            )
            .concurrency(),
            Some(MAX_CONCURRENCY)
        );
        assert_eq!(
            with_plan(r#"{"name":"Free","concurrent_requests":null,"requests_per_minute":30}"#)
                .concurrency(),
            None
        );
        assert_eq!(with_plan("null").concurrency(), None);
    }

    #[test]
    fn contextdev_client_stops_on_credits_key_bad_requests_and_its_cap() {
        let client = ContextDev::new("k".to_owned(), 2, Some(10)).unwrap();
        assert_eq!(client.stop_reason(), None);
        client.credits_used.store(9, Ordering::Relaxed);
        assert_eq!(client.refusal(1), None);
        assert_eq!(client.refusal(2), Some(ContextError::BudgetReached));
        client.credits_used.store(10, Ordering::Relaxed);
        assert_eq!(client.stop_reason(), Some(ContextError::BudgetReached));

        let client = ContextDev::new("k".to_owned(), 2, None).unwrap();
        client.note_status(400, None);
        client.note_status(400, None);
        client.note_status(200, None);
        client.note_status(400, None);
        client.note_status(400, None);
        assert_eq!(client.stop_reason(), None, "a success resets the streak");
        client.note_status(400, None);
        assert!(matches!(
            client.stop_reason(),
            Some(ContextError::BadRequest(_))
        ));

        let client = ContextDev::new("k".to_owned(), 2, None).unwrap();
        client.note_status(402, Some(&ContextError::UsageExceeded));
        client.note_status(401, Some(&ContextError::Unauthorized(String::new())));
        assert_eq!(client.stop_reason(), Some(ContextError::UsageExceeded));
        assert_eq!(client.refusal(0), Some(ContextError::UsageExceeded));
    }

    #[test]
    fn contextdev_maps_parser_keeps_open_businesses_and_encodes_the_search() {
        let body = r#"{"url":"u","parsed":{"type":"google-maps","requested":true,"success":true,
            "data":{"results":[
              {"place_id":"a","name":"Pro Loco Clusone","website":"https://prolococlusone.example.test/",
               "google_category":["Associazione"],"city":"Clusone","postal_code":"24023","open_status":null},
              {"place_id":"b","name":"Chiusa","website":null,"google_category":[],"city":"Clusone",
               "open_status":"PERMANENTLY_CLOSED"}]}}}"#;
        let places = maps_places(body).unwrap();
        assert_eq!(places.len(), 1);
        assert_eq!(places[0].city.as_deref(), Some("Clusone"));
        assert_eq!(places[0].google_category, ["Associazione"]);
        let failed = r#"{"parsed":{"type":"google-maps","requested":true,"success":false,"data":null,
            "error_code":"WEBSITE_BLOCKED","message":"m"}}"#;
        assert!(matches!(maps_places(failed), Err(ContextError::Failed(_))));
        assert_eq!(
            maps_search_url("Pro Loco Sant'Omobono"),
            "https://www.google.com/maps/search/Pro+Loco+Sant%27Omobono/"
        );
    }

    #[test]
    fn contextdev_never_sends_internal_or_non_http_addresses() {
        for url in [
            "http://localhost:8080/contatti",
            "https://192.168.1.10/",
            "https://intranet.local/",
            "ftp://a.example.test/",
            "https:///percorso",
        ] {
            assert!(
                matches!(check_public_url(url), Err(ContextError::Failed(_))),
                "{url}"
            );
        }
        assert!(check_public_url("https://www.comune.example.test/uffici").is_ok());
        assert!(check_public_host("127.0.0.1").is_err());
    }
}
