use crate::ai_subq::ApiKeyView;
use serde::Deserialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};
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
const SCRAPE_MAX_AGE_MS: u64 = 14 * 24 * 60 * 60 * 1000;
const KEYLESS_CONCURRENCY: usize = 2;
pub(crate) const KEYLESS_DAILY_LIMIT: i64 = 200;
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
    NoAccount,
    FreeLimitReached,
    RateLimited(Duration),
    Transient(String),
    Blocked,
    NotFound,
    BadRequest(String),
    Unauthorized(String),
    Failed(String),
}

impl ContextError {
    pub(crate) fn is_spend_stop(&self) -> bool {
        matches!(
            self,
            Self::BudgetReached | Self::UsageExceeded | Self::NoAccount | Self::FreeLimitReached
        )
    }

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
            Self::NoAccount => write!(
                f,
                "serve la chiave API context.dev (Impostazioni) per questa lettura"
            ),
            Self::FreeLimitReached => write!(
                f,
                "letture gratuite di oggi esaurite (si azzerano a mezzanotte UTC): aggiungi la chiave API context.dev per continuare"
            ),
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
        ContextError::RateLimited(wait) if attempt < 4 => Some(*wait),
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
    pub(crate) credits: u64,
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
            credits: 0,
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
pub(crate) struct Period {
    pub(crate) start: String,
    #[serde(default)]
    pub(crate) credits_used: i64,
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub(crate) struct Usage {
    pub(crate) credits_remaining: i64,
    #[serde(default)]
    pub(crate) period: Option<Period>,
    pub(crate) next_refill: Option<Refill>,
    pub(crate) auto_topup: AutoTopup,
    #[serde(default)]
    pub(crate) plan: Option<Plan>,
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub(crate) struct UsageGroup {
    pub(crate) value: String,
    #[serde(default)]
    pub(crate) credits_used: i64,
    #[serde(default)]
    pub(crate) request_count: i64,
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub(crate) struct UsageBucket {
    pub(crate) start: String,
    #[serde(default)]
    pub(crate) credits_used: i64,
    #[serde(default)]
    pub(crate) request_count: i64,
    #[serde(default)]
    pub(crate) groups: Vec<UsageGroup>,
}

#[derive(Debug, Deserialize, serde::Serialize)]
pub(crate) struct UsageHistory {
    #[serde(default)]
    pub(crate) data: Vec<UsageBucket>,
    #[serde(default)]
    pub(crate) total_credits_used: i64,
    #[serde(default)]
    pub(crate) total_request_count: i64,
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
pub(crate) struct KeylessQuota {
    pub(crate) remaining: Option<i64>,
    pub(crate) reset_at: Option<i64>,
}

impl KeylessQuota {
    pub(crate) fn available_at(&self, now: i64) -> i64 {
        match (self.remaining, self.reset_at) {
            (_, Some(reset)) if now >= reset => KEYLESS_DAILY_LIMIT,
            (Some(remaining), _) => remaining.clamp(0, KEYLESS_DAILY_LIMIT),
            _ => KEYLESS_DAILY_LIMIT,
        }
    }
}

pub(crate) fn next_utc_midnight(now: i64) -> i64 {
    (now.div_euclid(86_400) + 1) * 86_400
}

struct Keyless {
    slots: tokio::sync::Semaphore,
    remaining: AtomicI64,
    reset_at: AtomicI64,
    used: AtomicU64,
}

impl Keyless {
    fn new(quota: KeylessQuota) -> Self {
        let now = chrono::Utc::now().timestamp();
        Self {
            slots: tokio::sync::Semaphore::new(KEYLESS_CONCURRENCY),
            remaining: AtomicI64::new(quota.available_at(now)),
            reset_at: AtomicI64::new(quota.reset_at.filter(|reset| *reset > now).unwrap_or(0)),
            used: AtomicU64::new(0),
        }
    }

    fn open(&self) -> bool {
        let now = chrono::Utc::now().timestamp();
        let reset = self.reset_at.load(Ordering::Relaxed);
        if reset > 0 && now >= reset {
            self.remaining.store(KEYLESS_DAILY_LIMIT, Ordering::Relaxed);
            self.reset_at.store(0, Ordering::Relaxed);
        }
        self.remaining.load(Ordering::Relaxed) > 0
    }

    fn observe(&self, reply: &Reply) {
        if reply.concurrency_mode {
            return;
        }
        if reply.status == 429 {
            self.remaining.store(0, Ordering::Relaxed);
            let now = chrono::Utc::now().timestamp();
            self.reset_at.store(
                reply.reset.unwrap_or_else(|| next_utc_midnight(now)),
                Ordering::Relaxed,
            );
            return;
        }
        if let Some(remaining) = reply.remaining {
            self.remaining.store(remaining.max(0), Ordering::Relaxed);
        }
        if let Some(reset) = reply.reset {
            self.reset_at.store(reset, Ordering::Relaxed);
        }
    }

    fn quota(&self) -> KeylessQuota {
        KeylessQuota {
            remaining: Some(self.remaining.load(Ordering::Relaxed)),
            reset_at: Some(self.reset_at.load(Ordering::Relaxed)).filter(|reset| *reset > 0),
        }
    }
}

struct Reply {
    status: u16,
    retry_after: Option<u64>,
    remaining: Option<i64>,
    reset: Option<i64>,
    concurrency_mode: bool,
    body: String,
}

type Builder<'a> = &'a (dyn Fn(&reqwest::Client) -> reqwest::RequestBuilder + Send + Sync);

pub(crate) struct ContextDev {
    http: reqwest::Client,
    base_url: String,
    key: Option<String>,
    slots: tokio::sync::Semaphore,
    concurrency: AtomicUsize,
    credits_used: AtomicU64,
    credits_remaining: AtomicI64,
    budget: Option<u64>,
    account_limited: bool,
    halted: Mutex<Option<ContextError>>,
    bad_requests_in_a_row: AtomicU64,
    keyless: Option<Keyless>,
    tags: Vec<String>,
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
const MAX_KEYLESS_WAITS: u32 = 4;

fn jitter() -> Duration {
    Duration::from_millis((uuid::Uuid::new_v4().as_u128() % 400) as u64)
}

fn keyless_error(reply: &Reply) -> ContextError {
    if reply.status == 429 {
        return if reply.concurrency_mode {
            ContextError::RateLimited(
                Duration::from_secs(reply.retry_after.unwrap_or(1)).min(MAX_RETRY_AFTER),
            )
        } else {
            ContextError::FreeLimitReached
        };
    }
    api_error(reply.status, &reply.body, reply.retry_after)
}

fn falls_back_to_account(error: &ContextError) -> bool {
    match error {
        ContextError::NotFound => false,
        ContextError::Failed(message) => {
            !(message.starts_with("PDF_IMAGES_ONLY")
                || message.starts_with("indirizzo non pubblico")
                || message.starts_with("URL non http"))
        }
        _ => true,
    }
}

fn concurrency_limit(body: &str) -> Option<usize> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let data = &value["error_data"];
    (data["limit_type"].as_str() == Some("concurrency"))
        .then(|| data["limit"].as_u64())
        .flatten()
        .map(|limit| (limit as usize).clamp(1, MAX_CONCURRENCY))
}

fn sanitize_tags(tags: &[&str]) -> Vec<String> {
    tags.iter()
        .map(|tag| {
            tag.chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
                .take(50)
                .collect::<String>()
        })
        .filter(|tag| !tag.is_empty())
        .take(20)
        .collect()
}

impl ContextDev {
    pub(crate) fn new(
        key: Option<String>,
        concurrency: usize,
        budget: Option<u64>,
    ) -> Result<Self, String> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(HTTP_TIMEOUT)
                .build()
                .map_err(|error| error.to_string())?,
            base_url: BASE_URL.to_owned(),
            key,
            slots: tokio::sync::Semaphore::new(concurrency.max(1)),
            concurrency: AtomicUsize::new(concurrency.max(1)),
            credits_used: AtomicU64::new(0),
            credits_remaining: AtomicI64::new(-1),
            budget,
            account_limited: false,
            halted: Mutex::new(None),
            bad_requests_in_a_row: AtomicU64::new(0),
            keyless: None,
            tags: Vec::new(),
            #[cfg(test)]
            log: Mutex::new(Vec::new()),
        })
    }

    #[cfg(test)]
    pub(crate) fn with_key(
        key: String,
        concurrency: usize,
        budget: Option<u64>,
    ) -> Result<Self, String> {
        Self::new(Some(key), concurrency, budget)
    }

    pub(crate) fn with_account_limit(mut self, limited: bool) -> Self {
        self.account_limited = limited;
        self
    }

    pub(crate) fn with_keyless(mut self, quota: KeylessQuota) -> Self {
        self.keyless = Some(Keyless::new(quota));
        self
    }

    pub(crate) fn with_tags(mut self, tags: &[&str]) -> Self {
        self.tags = sanitize_tags(tags);
        self
    }

    pub(crate) fn into_key(self) -> Option<String> {
        self.key
    }

    pub(crate) fn has_account(&self) -> bool {
        self.key.is_some()
    }

    pub(crate) fn concurrency(&self) -> usize {
        self.concurrency.load(Ordering::Relaxed)
            + self.keyless.as_ref().map_or(0, |_| KEYLESS_CONCURRENCY)
    }

    pub(crate) fn credits_used(&self) -> u64 {
        self.credits_used.load(Ordering::Relaxed)
    }

    pub(crate) fn credits_remaining(&self) -> Option<i64> {
        Some(self.credits_remaining.load(Ordering::Relaxed)).filter(|credits| *credits >= 0)
    }

    pub(crate) fn keyless_used(&self) -> u64 {
        self.keyless
            .as_ref()
            .map_or(0, |keyless| keyless.used.load(Ordering::Relaxed))
    }

    pub(crate) fn keyless_quota(&self) -> Option<KeylessQuota> {
        self.keyless.as_ref().map(Keyless::quota)
    }

    fn keyless_open(&self) -> bool {
        self.keyless.as_ref().is_some_and(Keyless::open)
            && !matches!(
                self.halted.lock().ok().and_then(|halted| halted.clone()),
                Some(ContextError::BadRequest(_))
            )
    }

    fn refusal(&self, cost: u64) -> Option<ContextError> {
        if let Some(error) = self.halted.lock().ok()?.clone() {
            return Some(error);
        }
        if self.key.is_none() {
            return Some(ContextError::NoAccount);
        }
        self.budget
            .is_some_and(|budget| self.credits_used() + cost > budget)
            .then_some(if self.account_limited {
                ContextError::UsageExceeded
            } else {
                ContextError::BudgetReached
            })
    }

    pub(crate) fn can_spend(&self) -> bool {
        self.refusal(1).is_none()
    }

    pub(crate) fn stop_reason(&self) -> Option<ContextError> {
        match self.refusal(1)? {
            error @ ContextError::BadRequest(_) => Some(error),
            _ if self.keyless_open() => None,
            ContextError::NoAccount if self.keyless.is_some() => {
                Some(ContextError::FreeLimitReached)
            }
            error => Some(error),
        }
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

    fn shrink_concurrency(&self, limit: usize) {
        let current = self.concurrency.load(Ordering::Relaxed);
        if limit < current
            && self
                .concurrency
                .compare_exchange(current, limit, Ordering::SeqCst, Ordering::Relaxed)
                .is_ok()
        {
            self.slots.forget_permits(current - limit);
        }
    }

    async fn fetch(&self, request: reqwest::RequestBuilder) -> Result<Reply, ContextError> {
        let response = request
            .send()
            .await
            .map_err(|error| ContextError::Transient(error.to_string()))?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(|value| value.trim().to_owned())
        };
        let status = response.status().as_u16();
        let retry_after = header("retry-after").and_then(|value| value.parse().ok());
        let remaining = header("x-ratelimit-remaining").and_then(|value| value.parse().ok());
        let reset = header("x-ratelimit-reset").and_then(|value| value.parse().ok());
        let concurrency_mode = header("x-ratelimit-mode").as_deref() == Some("concurrency");
        let body = response
            .text()
            .await
            .map_err(|error| ContextError::Transient(error.to_string()))?;
        Ok(Reply {
            status,
            retry_after,
            remaining,
            reset,
            concurrency_mode,
            body,
        })
    }

    async fn send_keyless(&self, build: Builder<'_>) -> Result<String, ContextError> {
        let keyless = self.keyless.as_ref().ok_or(ContextError::NoAccount)?;
        let _slot = keyless
            .slots
            .acquire()
            .await
            .map_err(|error| ContextError::Transient(error.to_string()))?;
        let reply = self.fetch(build(&self.http)).await?;
        keyless.observe(&reply);
        if (200..300).contains(&reply.status) {
            keyless.used.fetch_add(1, Ordering::Relaxed);
            return Ok(reply.body);
        }
        Err(keyless_error(&reply))
    }

    async fn send_keyed(&self, build: Builder<'_>) -> Result<(String, u64), ContextError> {
        let _slot = self
            .slots
            .acquire()
            .await
            .map_err(|error| ContextError::Transient(error.to_string()))?;
        #[cfg(test)]
        let started = std::time::Instant::now();
        let key = self.key.as_deref().ok_or(ContextError::NoAccount)?;
        let reply = self.fetch(build(&self.http).bearer_auth(key)).await?;
        let (consumed, remaining) = key_metadata(&reply.body);
        #[cfg(test)]
        self.log_call(build, &reply, consumed, started);
        self.credits_used.fetch_add(consumed, Ordering::Relaxed);
        if let Some(remaining) = remaining {
            self.credits_remaining.store(remaining, Ordering::Relaxed);
        }
        if reply.status == 429
            && let Some(limit) = concurrency_limit(&reply.body)
        {
            self.shrink_concurrency(limit);
        }
        let result = if (200..300).contains(&reply.status) {
            Ok((reply.body, consumed))
        } else {
            Err(api_error(reply.status, &reply.body, reply.retry_after))
        };
        self.note_status(reply.status, result.as_ref().err());
        result
    }

    #[cfg(test)]
    fn log_call(
        &self,
        build: Builder<'_>,
        reply: &Reply,
        consumed: u64,
        started: std::time::Instant,
    ) {
        let Ok(built) = build(&self.http).build() else {
            return;
        };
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
                serde_json::from_str::<serde_json::Value>(&reply.body)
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
                status: reply.status,
                items,
            });
        }
    }

    async fn try_keyless<T>(
        &self,
        build: Builder<'_>,
        parse: &impl Fn(&str) -> Result<T, ContextError>,
    ) -> Result<T, ContextError> {
        let mut waits = 0;
        loop {
            let error = match self.send_keyless(build).await {
                Ok(body) => match parse(&body) {
                    Ok(value) => return Ok(value),
                    Err(error) => error,
                },
                Err(error) => error,
            };
            let wait = match &error {
                ContextError::RateLimited(wait) if !self.has_account() => *wait,
                ContextError::Transient(_) if !self.has_account() => Duration::from_secs(1),
                _ => return Err(error),
            };
            waits += 1;
            if waits > MAX_KEYLESS_WAITS {
                return Err(error);
            }
            tokio::time::sleep(wait + jitter()).await;
        }
    }

    async fn call<T>(
        &self,
        cost: u64,
        retry_transient: bool,
        keyless: Option<Builder<'_>>,
        keyed: Builder<'_>,
        parse: impl Fn(&str) -> Result<T, ContextError>,
    ) -> Result<(T, u64), ContextError> {
        if let Some(build) = keyless.filter(|_| self.keyless_open()) {
            match self.try_keyless(build, &parse).await {
                Ok(value) => return Ok((value, 0)),
                Err(error) if !self.has_account() || !falls_back_to_account(&error) => {
                    return Err(error);
                }
                Err(_) => {}
            }
        }
        let mut attempt = 0;
        loop {
            if let Some(error) = self.refusal(cost) {
                return Err(error);
            }
            let error = match self.send_keyed(keyed).await {
                Ok((body, consumed)) => match parse(&body) {
                    Ok(value) => return Ok((value, consumed)),
                    Err(error) => error,
                },
                Err(error) => error,
            };
            let delay = retry_delay(&error, attempt)
                .filter(|_| retry_transient || !matches!(error, ContextError::Transient(_)))
                .ok_or(error)?;
            attempt += 1;
            tokio::time::sleep(delay + jitter()).await;
        }
    }

    fn scrape_body(&self, url: &str, markdown: bool, keyless: bool) -> serde_json::Value {
        let mut shared = serde_json::json!({ "mainContentOnly": false });
        if !keyless {
            shared["country"] = serde_json::json!("it");
        }
        if markdown {
            shared["parsers"] = serde_json::json!({ "pdf": { "ocr": "off" } });
        }
        let mut body = serde_json::json!({
            "url": url,
            "formats": { "html": !markdown, "markdown": markdown },
            "sharedParams": shared,
            "maxAgeMs": SCRAPE_MAX_AGE_MS,
            "timeoutOpts": { "milliseconds": SCRAPE_TIMEOUT_MS, "behavior": "fail" },
        });
        if !keyless && !self.tags.is_empty() {
            body["tags"] = serde_json::json!(self.tags);
        }
        body
    }

    async fn scrape(&self, url: &str, markdown: bool) -> Result<ScrapedPage, ContextError> {
        check_public_url(url)?;
        let free = self.scrape_body(url, markdown, true);
        let paid = self.scrape_body(url, markdown, false);
        let endpoint = self.endpoint("/web/scrape");
        let free_request = |http: &reqwest::Client| http.post(&endpoint).json(&free);
        let paid_request = |http: &reqwest::Client| http.post(&endpoint).json(&paid);
        self.call(1, true, Some(&free_request), &paid_request, |response| {
            scraped(response, markdown)
        })
        .await
        .map(|(mut page, credits)| {
            page.credits = credits;
            page
        })
    }

    pub(crate) async fn scrape_html(&self, url: &str) -> Result<ScrapedPage, ContextError> {
        self.scrape(url, false).await
    }

    #[cfg(test)]
    pub(crate) async fn scrape_markdown(&self, url: &str) -> Result<ScrapedPage, ContextError> {
        self.scrape(url, true).await
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    #[cfg(test)]
    pub(crate) fn with_base_url(mut self, base_url: &str) -> Self {
        self.base_url = base_url.trim_end_matches('/').to_owned();
        self
    }

    fn tag_query(&self) -> Option<(&'static str, String)> {
        (!self.tags.is_empty()).then(|| ("tags", self.tags.join(",")))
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
        let mut query: Vec<(&str, String)> = vec![
            ("domain", domain.to_owned()),
            ("maxLinks", MAP_MAX_LINKS.to_owned()),
            ("timeoutOpts[milliseconds]", timeout),
            ("timeoutOpts[behavior]", "fail".to_owned()),
        ];
        if directory {
            query.push(("excludeUrlRegex", MAP_EXCLUDE_URL_REGEX.to_owned()));
        }
        query.extend(url_regex.map(|regex| ("urlRegex", regex.to_owned())));
        query.extend(search.map(|text| ("search", text.to_owned())));
        query.extend(self.tag_query());
        let endpoint = self.endpoint("/web/urls");
        let request = |http: &reqwest::Client| http.get(&endpoint).query(&query);
        self.call(
            if search.is_some() { 2 } else { 1 },
            false,
            None,
            &request,
            mapped,
        )
        .await
        .map(|(urls, _)| urls)
    }

    fn search_body(&self, query: &str, keyless: bool) -> serde_json::Value {
        let mut body = serde_json::json!({
            "query": query,
            "numResults": 10,
            "country": "it",
            "languages": ["it"],
            "excludeDomains": EXCLUDED_DOMAINS,
            "timeoutOpts": { "milliseconds": SEARCH_TIMEOUT_MS, "behavior": "fail" },
        });
        if !keyless && !self.tags.is_empty() {
            body["tags"] = serde_json::json!(self.tags);
        }
        body
    }

    pub(crate) async fn search(&self, query: &str) -> Result<Vec<SearchHit>, ContextError> {
        let free = self.search_body(query, true);
        let paid = self.search_body(query, false);
        let endpoint = self.endpoint("/web/search");
        let free_request = |http: &reqwest::Client| http.post(&endpoint).json(&free);
        let paid_request = |http: &reqwest::Client| http.post(&endpoint).json(&paid);
        self.call(1, true, Some(&free_request), &paid_request, searched)
            .await
            .map(|(hits, _)| hits)
    }

    pub(crate) async fn scrape_maps(&self, query: &str) -> Result<Vec<MapsPlace>, ContextError> {
        let mut body = serde_json::json!({
            "url": maps_search_url(query),
            "formats": { "parse": true },
            "parseParams": { "type": "prebuilt", "parser": "google-maps" },
            "timeoutOpts": { "milliseconds": SCRAPE_TIMEOUT_MS, "behavior": "fail" },
        });
        if !self.tags.is_empty() {
            body["tags"] = serde_json::json!(self.tags);
        }
        let endpoint = self.endpoint("/web/scrape");
        let request = |http: &reqwest::Client| http.post(&endpoint).json(&body);
        self.call(1, true, None, &request, maps_places)
            .await
            .map(|(places, _)| places)
    }

    pub(crate) async fn management(
        &self,
        method: reqwest::Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, ContextError> {
        let endpoint = self.endpoint(path);
        let request = |http: &reqwest::Client| {
            let request = http.request(method.clone(), &endpoint).query(query);
            match &body {
                Some(body) => request.json(body),
                None => request,
            }
        };
        self.call(0, true, None, &request, |body| {
            if body.trim().is_empty() {
                return Ok(serde_json::Value::Null);
            }
            serde_json::from_str(body).map_err(|error| {
                ContextError::Failed(format!("risposta context.dev non valida: {error}"))
            })
        })
        .await
        .map(|(value, _)| value)
    }

    pub(crate) async fn usage(&self) -> Result<Usage, ContextError> {
        let value = self
            .management(reqwest::Method::GET, "/org/usage", &[], None)
            .await?;
        serde_json::from_value(value).map_err(|error| {
            ContextError::Failed(format!("risposta context.dev Usage non valida: {error}"))
        })
    }

    pub(crate) async fn usage_history(
        &self,
        interval: &str,
        from: &str,
    ) -> Result<UsageHistory, ContextError> {
        let value = self
            .management(
                reqwest::Method::GET,
                "/org/usage/history",
                &[
                    ("interval", interval.to_owned()),
                    ("from", from.to_owned()),
                    ("group_by", "path".to_owned()),
                ],
                None,
            )
            .await?;
        serde_json::from_value(value).map_err(|error| {
            ContextError::Failed(format!(
                "risposta context.dev Usage history non valida: {error}"
            ))
        })
    }
}

pub(crate) fn maps_enabled(db: &rusqlite::Connection) -> Result<bool, String> {
    Ok(crate::ai_registry::load_setting(db, MAPS_KEY)?.as_deref() == Some("1"))
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, Deserialize)]
pub(crate) struct ContextDevSettings {
    pub(crate) concurrency: usize,
    pub(crate) maps_enabled: bool,
    pub(crate) reserve: u64,
    pub(crate) max_credits_per_run: u64,
    #[serde(default = "default_true")]
    pub(crate) keyless_first: bool,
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
        keyless_first: crate::ai_registry::load_setting(db, KEYLESS_KEY)?.as_deref() != Some("0"),
    })
}

pub(crate) fn load_keyless_quota(db: &rusqlite::Connection) -> Result<KeylessQuota, String> {
    crate::ai_registry::load_json_setting(db, KEYLESS_QUOTA_KEY)
}

pub(crate) fn save_keyless_quota(
    db: &rusqlite::Connection,
    quota: &KeylessQuota,
) -> Result<(), String> {
    crate::ai_registry::save_json_setting(db, KEYLESS_QUOTA_KEY, quota)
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
        crate::ai_registry::save_setting(
            &db,
            KEYLESS_KEY,
            if settings.keyless_first { "1" } else { "0" },
        )?;
        load_settings(&db)
    })
    .await
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct KeylessView {
    pub(crate) enabled: bool,
    pub(crate) remaining: i64,
    pub(crate) limit: i64,
    pub(crate) reset_at: Option<i64>,
}

fn keyless_view(settings: &ContextDevSettings, quota: &KeylessQuota) -> KeylessView {
    let now = chrono::Utc::now().timestamp();
    KeylessView {
        enabled: settings.keyless_first,
        remaining: quota.available_at(now),
        limit: KEYLESS_DAILY_LIMIT,
        reset_at: quota
            .reset_at
            .filter(|reset| *reset > now)
            .or(Some(next_utc_midnight(now))),
    }
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct UsageView {
    pub(crate) usage: Option<Usage>,
    pub(crate) problem: Option<String>,
    pub(crate) keyless: KeylessView,
}

pub(crate) fn resolve_key(db: &rusqlite::Connection) -> Result<Option<String>, String> {
    match env_key() {
        Some(key) => Ok(Some(key)),
        None => stored_key(db),
    }
}

#[tauri::command]
pub(crate) async fn get_contextdev_usage(app: tauri::AppHandle) -> Result<UsageView, String> {
    let (auth, settings, quota) = crate::database::blocking({
        let app = app.clone();
        move || {
            let db = crate::open_db(&app)?;
            Ok((
                resolve_key(&db)?,
                load_settings(&db)?,
                load_keyless_quota(&db)?,
            ))
        }
    })
    .await?;
    let keyless = keyless_view(&settings, &quota);
    let Some(auth) = auth else {
        return Ok(UsageView {
            usage: None,
            problem: None,
            keyless,
        });
    };
    let usage = ContextDev::new(Some(auth), 1, None)?
        .usage()
        .await
        .map_err(|error| error.to_string())?;
    if let Some(detected) = usage.concurrency() {
        crate::database::blocking(move || remember_concurrency(&*crate::open_db(&app)?, detected))
            .await?;
    }
    let problem = usage.budget(&settings, 0).err();
    Ok(UsageView {
        usage: Some(usage),
        problem,
        keyless,
    })
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct RunCost {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) kind: Option<String>,
    pub(crate) created_at: String,
    pub(crate) credits_used: i64,
    pub(crate) free_reads: i64,
    pub(crate) lead_count: i64,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct UsageHistoryView {
    pub(crate) history: Option<UsageHistory>,
    pub(crate) problem: Option<String>,
    pub(crate) runs: Vec<RunCost>,
}

fn recent_run_costs(db: &rusqlite::Connection, limit: i64) -> Result<Vec<RunCost>, String> {
    let mut statement = db
        .prepare(
            "SELECT id, coalesce(query_text, intent_topic, source_id, kind, 'Ricerca'), kind,
                    created_at, credits_used, coalesce(keyless_requests, 0), lead_count
             FROM search_runs
             WHERE credits_used > 0 OR coalesce(keyless_requests, 0) > 0
             ORDER BY created_at DESC LIMIT ?1",
        )
        .map_err(|error| error.to_string())?;
    statement
        .query_map([limit], |row| {
            Ok(RunCost {
                id: row.get(0)?,
                label: row.get(1)?,
                kind: row.get(2)?,
                created_at: row.get(3)?,
                credits_used: row.get(4)?,
                free_reads: row.get(5)?,
                lead_count: row.get(6)?,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub(crate) async fn get_contextdev_usage_history(
    app: tauri::AppHandle,
    days: Option<i64>,
) -> Result<UsageHistoryView, String> {
    let days = days.unwrap_or(30).clamp(1, 366);
    let (auth, runs) = crate::database::blocking({
        let app = app.clone();
        move || {
            let db = crate::open_db(&app)?;
            Ok((resolve_key(&db)?, recent_run_costs(&db, 20)?))
        }
    })
    .await?;
    let Some(auth) = auth else {
        return Ok(UsageHistoryView {
            history: None,
            problem: None,
            runs,
        });
    };
    let from = (chrono::Utc::now() - chrono::Duration::days(days))
        .format("%Y-%m-%dT00:00:00Z")
        .to_string();
    let (history, problem) = match ContextDev::new(Some(auth), 1, None)?
        .usage_history("day", &from)
        .await
    {
        Ok(history) => (Some(history), None),
        Err(error) => (None, Some(error.to_string())),
    };
    Ok(UsageHistoryView {
        history,
        problem,
        runs,
    })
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
const KEYLESS_KEY: &str = "contextdev_keyless_first";
const KEYLESS_QUOTA_KEY: &str = "contextdev_keyless_quota";
const DEFAULT_RESERVE: u64 = 100;
const DEFAULT_MAX_CREDITS_PER_RUN: u64 = 0;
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

fn stored_key(db: &rusqlite::Connection) -> Result<Option<String>, String> {
    crate::ai_registry::load_trimmed_setting(db, SETTINGS_KEY)
}

pub(crate) fn key_view_for(db: &rusqlite::Connection) -> Result<ApiKeyView, String> {
    if env_key().is_some() {
        return Ok(ApiKeyView {
            configured: true,
            from_env: true,
        });
    }
    Ok(ApiKeyView {
        configured: stored_key(db)?.is_some(),
        from_env: false,
    })
}

#[tauri::command]
pub(crate) async fn get_contextdev_api_key(app: tauri::AppHandle) -> Result<ApiKeyView, String> {
    crate::database::blocking(move || key_view_for(&*crate::open_db(&app)?)).await
}

#[tauri::command]
pub(crate) async fn set_contextdev_api_key(
    app: tauri::AppHandle,
    api_key: String,
) -> Result<ApiKeyView, String> {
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
        key_view_for(&db)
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
                credits: 0,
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
        assert_eq!(retry_delay(&rate, 3), Some(Duration::from_secs(4)));
        assert_eq!(retry_delay(&rate, 4), None);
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
            keyless_first: true,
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
        let client = ContextDev::with_key("k".to_owned(), 2, Some(10)).unwrap();
        assert_eq!(client.stop_reason(), None);
        client.credits_used.store(9, Ordering::Relaxed);
        assert_eq!(client.refusal(1), None);
        assert_eq!(client.refusal(2), Some(ContextError::BudgetReached));
        client.credits_used.store(10, Ordering::Relaxed);
        assert_eq!(client.stop_reason(), Some(ContextError::BudgetReached));

        let client = ContextDev::with_key("k".to_owned(), 2, None).unwrap();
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

        let client = ContextDev::with_key("k".to_owned(), 2, None).unwrap();
        client.note_status(402, Some(&ContextError::UsageExceeded));
        client.note_status(401, Some(&ContextError::Unauthorized(String::new())));
        assert_eq!(client.stop_reason(), Some(ContextError::UsageExceeded));
        assert_eq!(client.refusal(0), Some(ContextError::UsageExceeded));
    }

    #[test]
    fn contextdev_an_empty_account_is_a_credit_stop_not_a_request_cap() {
        let capped = ContextDev::with_key("k".to_owned(), 2, Some(0)).unwrap();
        assert_eq!(capped.refusal(1), Some(ContextError::BudgetReached));
        let empty = ContextDev::with_key("k".to_owned(), 2, Some(0))
            .unwrap()
            .with_account_limit(true);
        assert_eq!(empty.refusal(1), Some(ContextError::UsageExceeded));
        assert_eq!(empty.stop_reason(), Some(ContextError::UsageExceeded));
        let free = empty.with_keyless(KeylessQuota::default());
        assert!(!free.can_spend(), "paid-only reads are off");
        assert_eq!(free.stop_reason(), None, "free reads go on");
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

    struct Mock {
        base: String,
        seen: std::sync::Arc<Mutex<Vec<(String, bool, serde_json::Value)>>>,
    }

    type Responder = dyn Fn(&str, bool, &serde_json::Value) -> (u16, Vec<(&'static str, String)>, String)
        + Send
        + Sync;

    fn mock(respond: std::sync::Arc<Responder>) -> Mock {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let respond = respond.clone();
                let log = log.clone();
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                    let (mut length, mut auth) = (0usize, false);
                    loop {
                        let mut header = String::new();
                        reader.read_line(&mut header).unwrap();
                        let lower = header.to_ascii_lowercase();
                        if lower.trim().is_empty() {
                            break;
                        }
                        if let Some(value) = lower.strip_prefix("content-length:") {
                            length = value.trim().parse().unwrap_or(0);
                        }
                        auth |= lower.starts_with("authorization: bearer ");
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let json: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
                    let (status, headers, reply) = respond(&path, auth, &json);
                    log.lock().unwrap().push((path, auth, json));
                    let mut stream = stream;
                    let extra: String = headers
                        .iter()
                        .map(|(name, value)| format!("{name}: {value}\r\n"))
                        .collect();
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{reply}",
                        reply.len()
                    );
                });
            }
        });
        Mock { base, seen }
    }

    fn page(url: &str, credits: u64) -> String {
        format!(
            r#"{{"url":"{url}","html":{{"requested":true,"success":true,"data":"<p>ok</p>"}},"key_metadata":{{"credits_consumed":{credits},"credits_remaining":900}}}}"#
        )
    }

    fn quota(remaining: i64) -> Vec<(&'static str, String)> {
        vec![
            ("x-ratelimit-limit", "200".to_owned()),
            ("x-ratelimit-remaining", remaining.to_string()),
            ("x-ratelimit-reset", "4102444800".to_owned()),
        ]
    }

    #[tokio::test]
    async fn keyless_reads_are_free_and_never_send_the_key_or_country() {
        let server = mock(std::sync::Arc::new(|_, auth, body| {
            assert!(!auth);
            assert!(body["sharedParams"].get("country").is_none());
            assert!(body.get("tags").is_none());
            (200, quota(150), page("https://a.example.test/", 0))
        }));
        let client = ContextDev::with_key("k".to_owned(), 2, Some(10))
            .unwrap()
            .with_base_url(&server.base)
            .with_keyless(KeylessQuota::default())
            .with_tags(&["database-contatti", "run"]);
        let page = client.scrape_html("https://a.example.test/").await.unwrap();
        assert_eq!(page.credits, 0);
        assert_eq!(client.credits_used(), 0);
        assert_eq!(client.keyless_used(), 1);
        assert_eq!(
            client.keyless_quota(),
            Some(KeylessQuota {
                remaining: Some(150),
                reset_at: Some(4102444800)
            })
        );
        let sent = server.seen.lock().unwrap();
        assert_eq!(sent[0].2["maxAgeMs"], SCRAPE_MAX_AGE_MS);
    }

    #[tokio::test]
    async fn keyless_falls_back_to_the_account_when_blocked_or_exhausted() {
        let server = mock(std::sync::Arc::new(|path, auth, body| {
            if auth && path.ends_with("/web/search") {
                assert_eq!(body["tags"][0], "database-contatti");
                return (404, vec![], "{}".to_owned());
            }
            if auth {
                assert_eq!(body["sharedParams"]["country"], "it");
                assert_eq!(body["tags"][0], "database-contatti");
                return (200, vec![], page("https://b.example.test/", 1));
            }
            if path.ends_with("/web/search") {
                return (
                    429,
                    vec![("retry-after", "3600".to_owned())],
                    r#"{"message":"Keyless limit reached","error_code":"RATE_LIMITED"}"#.to_owned(),
                );
            }
            (
                200,
                quota(10),
                r#"{"url":"https://b.example.test/","html":{"requested":true,"success":false,"data":null,"error_code":"WEBSITE_BLOCKED","message":"blocked"}}"#.to_owned(),
            )
        }));
        let client = ContextDev::with_key("k".to_owned(), 2, Some(10))
            .unwrap()
            .with_base_url(&server.base)
            .with_keyless(KeylessQuota::default())
            .with_tags(&["database-contatti"]);
        let page = client.scrape_html("https://b.example.test/").await.unwrap();
        assert_eq!(
            page.credits, 1,
            "the blocked free read is retried on the account"
        );
        assert!(client.search("pro loco").await.is_err());
        assert_eq!(
            client.keyless_quota().unwrap().remaining,
            Some(0),
            "a daily 429 closes the free route until reset"
        );
        let paid = server
            .seen
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.1)
            .count();
        assert_eq!(
            paid, 2,
            "blocked scrape and exhausted search both went to the account"
        );
        assert_eq!(client.stop_reason(), None);
    }

    #[tokio::test]
    async fn keyless_without_an_account_stops_cleanly_when_the_day_is_used_up() {
        let server = mock(std::sync::Arc::new(|_, auth, _| {
            assert!(!auth);
            (
                429,
                vec![("retry-after", "3600".to_owned())],
                r#"{"message":"limit","error_code":"RATE_LIMITED"}"#.to_owned(),
            )
        }));
        let client = ContextDev::new(None, 1, Some(0))
            .unwrap()
            .with_base_url(&server.base)
            .with_keyless(KeylessQuota::default());
        assert_eq!(client.stop_reason(), None);
        assert_eq!(
            client.scrape_html("https://c.example.test/").await,
            Err(ContextError::FreeLimitReached)
        );
        assert_eq!(client.stop_reason(), Some(ContextError::FreeLimitReached));
        assert_eq!(
            client.map("c.example.test", None, None, false).await,
            Err(ContextError::NoAccount)
        );
        assert!(ContextError::FreeLimitReached.is_spend_stop());
    }

    #[tokio::test]
    async fn account_concurrency_429_shrinks_the_pool_and_retries() {
        let calls = std::sync::Arc::new(AtomicU64::new(0));
        let counter = calls.clone();
        let server = mock(std::sync::Arc::new(move |_, _, _| {
            if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                return (
                    429,
                    vec![("retry-after", "0".to_owned()), ("x-ratelimit-mode", "concurrency".to_owned())],
                    r#"{"error_code":"RATE_LIMITED","error_data":{"limit_type":"concurrency","limit":1,"retry_after_seconds":0}}"#.to_owned(),
                );
            }
            (200, vec![], page("https://d.example.test/", 1))
        }));
        let client = ContextDev::with_key("k".to_owned(), 4, None)
            .unwrap()
            .with_base_url(&server.base);
        let page = client.scrape_html("https://d.example.test/").await.unwrap();
        assert_eq!(page.credits, 1);
        assert_eq!(client.concurrency(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(client.stop_reason(), None);
    }

    #[test]
    fn keyless_quota_resets_after_its_reset_time() {
        let used = KeylessQuota {
            remaining: Some(0),
            reset_at: Some(1_000),
        };
        assert_eq!(used.available_at(999), 0);
        assert_eq!(used.available_at(1_000), KEYLESS_DAILY_LIMIT);
        assert_eq!(KeylessQuota::default().available_at(5), KEYLESS_DAILY_LIMIT);
        assert_eq!(next_utc_midnight(86_400 * 3 + 5), 86_400 * 4);
        assert_eq!(
            sanitize_tags(&["database-contatti", "run 1/ä", ""]),
            vec!["database-contatti".to_owned(), "run1".to_owned()]
        );
        assert!(!falls_back_to_account(&ContextError::NotFound));
        assert!(falls_back_to_account(&ContextError::Blocked));
        assert!(falls_back_to_account(&ContextError::FreeLimitReached));
        assert!(!falls_back_to_account(&ContextError::Failed(
            "PDF_IMAGES_ONLY: x".to_owned()
        )));
    }
}
