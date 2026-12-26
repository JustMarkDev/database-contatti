use crate::ai_provider::{InferenceProvider, InferenceRequest, ProviderError, ProviderErrorKind};
use futures::future::BoxFuture;
use serde::Serialize;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const OPENCODE_PROVIDER_ID: &str = "opencode";

#[derive(Debug, Clone, Serialize)]
pub struct OpenCodeModelInfo {
    pub id: String,
    pub variants: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct OpenCodeStatus {
    pub available: bool,
    pub installed: bool,
    pub authenticated: bool,
    pub models: Vec<OpenCodeModelInfo>,
    pub selected_model: String,
    pub selected_effort: Option<String>,
    pub version: Option<String>,
    pub error: Option<String>,
}

fn binary_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("DATABASE_CONTATTI_OPENCODE_BIN") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let user_bin = home.map(|home| PathBuf::from(home).join(".opencode/bin"));
    let fixed = if cfg!(windows) {
        Vec::new()
    } else {
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
            .map(PathBuf::from)
            .to_vec()
    };
    let search =
        std::env::var_os("PATH").map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>());
    let dirs = user_bin
        .into_iter()
        .chain(fixed)
        .chain(search.into_iter().flatten())
        .collect::<Vec<_>>();
    find_opencode_in(&dirs, cfg!(windows))
}

fn opencode_command(binary: &PathBuf) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command = Command::new(binary);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

const NPM_WINDOWS_EXECUTABLES: [&str; 7] = [
    "node_modules/opencode-ai/bin/opencode.exe",
    "node_modules/opencode-ai/node_modules/opencode-windows-x64/bin/opencode.exe",
    "node_modules/opencode-ai/node_modules/opencode-windows-x64-baseline/bin/opencode.exe",
    "node_modules/opencode-ai/node_modules/opencode-windows-arm64/bin/opencode.exe",
    "node_modules/opencode-windows-x64/bin/opencode.exe",
    "node_modules/opencode-windows-x64-baseline/bin/opencode.exe",
    "node_modules/opencode-windows-arm64/bin/opencode.exe",
];

pub(crate) fn find_opencode_in(dirs: &[PathBuf], windows: bool) -> Option<PathBuf> {
    if !windows {
        return dirs
            .iter()
            .map(|dir| dir.join("opencode"))
            .find(|path| path.is_file());
    }
    dirs.iter().find_map(|dir| {
        let exe = dir.join("opencode.exe");
        if exe.is_file() {
            return Some(exe);
        }
        let shim = dir.join("opencode.cmd");
        if !shim.is_file() {
            return None;
        }
        let npm_exe = NPM_WINDOWS_EXECUTABLES
            .iter()
            .map(|relative| dir.join(relative))
            .find(|candidate| candidate.is_file());
        Some(npm_exe.unwrap_or(shim))
    })
}

pub(crate) fn parse_version_output(stdout: &str) -> Option<String> {
    stdout.split_whitespace().find_map(|part| {
        let trimmed = part.trim_start_matches('v');
        trimmed
            .starts_with(|ch: char| ch.is_ascii_digit())
            .then(|| trimmed.to_owned())
    })
}

fn read_version(binary: &PathBuf) -> Option<String> {
    let output = opencode_command(binary).arg("--version").output().ok()?;
    output.status.success().then_some(())?;
    parse_version_output(&format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

fn parse_models_plain(stdout: &str) -> Vec<OpenCodeModelInfo> {
    let mut models = Vec::new();
    for line in stdout.lines() {
        let id = line.trim();
        if id.contains('/') && !id.starts_with('{') {
            let (id, variant) = match id.split_once('#') {
                Some((id, variant)) => (id, Some(variant.trim())),
                None => (id, None),
            };
            let variant = variant.filter(|variant| !variant.is_empty());
            if !id.is_empty() {
                models.push(OpenCodeModelInfo {
                    id: id.to_owned(),
                    variants: variant
                        .map(|variant| vec![variant.to_owned()])
                        .unwrap_or_default(),
                });
            }
        }
    }
    models
}

pub(crate) fn auth_output_authenticated(stdout: &str) -> bool {
    let text = stdout.trim();
    if text.is_empty() {
        return false;
    }
    let lower = text.to_lowercase();
    !(lower.contains("no providers")
        || lower.contains("not authenticated")
        || lower.contains("no authenticated integrations"))
}

fn list_models(binary: &PathBuf) -> Result<Vec<OpenCodeModelInfo>, String> {
    let mut last_error = None;
    for args in [&["models", "--standalone"][..], &["models"][..]] {
        let output = opencode_command(binary)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("impossibile avviare `opencode models`: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim().lines().last().unwrap_or("nessun dettaglio");
            last_error = Some(format!(
                "`opencode models` è fallito ({}): {detail}",
                output.status
            ));
            continue;
        }
        let models = parse_models_plain(&String::from_utf8_lossy(&output.stdout));
        if !models.is_empty() {
            return Ok(models);
        }
    }
    last_error.map_or_else(|| Ok(Vec::new()), Err)
}

const MODELS_TTL: Duration = Duration::from_secs(30 * 60);

type ModelCache = Option<(PathBuf, std::time::Instant, Vec<OpenCodeModelInfo>)>;

static MODEL_CACHE: Mutex<ModelCache> = Mutex::new(None);

fn cached_models(binary: &PathBuf) -> Option<Vec<OpenCodeModelInfo>> {
    let cache = MODEL_CACHE.lock().ok()?;
    let (path, stored, models) = cache.as_ref()?;
    (path == binary && stored.elapsed() < MODELS_TTL).then(|| models.clone())
}

fn remember_models(binary: &Path, models: &[OpenCodeModelInfo]) {
    if !models.is_empty()
        && let Ok(mut cache) = MODEL_CACHE.lock()
    {
        *cache = Some((
            binary.to_path_buf(),
            std::time::Instant::now(),
            models.to_vec(),
        ));
    }
}

fn check_authenticated(binary: &PathBuf) -> bool {
    opencode_command(binary)
        .args(["auth", "list", "--standalone"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .is_some_and(|output| auth_output_authenticated(&String::from_utf8_lossy(&output.stdout)))
}

pub(crate) fn default_model(models: &[OpenCodeModelInfo]) -> String {
    let free_base = |id: &str| {
        id.strip_prefix(&format!("{OPENCODE_PROVIDER_ID}/"))
            .is_some_and(|name| name.ends_with("-free"))
    };
    let base = |id: &str| id.starts_with(&format!("{OPENCODE_PROVIDER_ID}/"));
    models
        .iter()
        .find(|model| free_base(&model.id))
        .or_else(|| models.iter().find(|model| base(&model.id)))
        .or_else(|| models.first())
        .map(|model| model.id.clone())
        .unwrap_or_default()
}

fn inspect_opencode() -> OpenCodeStatus {
    let Some(binary) = binary_path() else {
        return OpenCodeStatus {
            available: false,
            installed: false,
            authenticated: false,
            models: Vec::new(),
            selected_model: String::new(),
            selected_effort: None,
            version: None,
            error: Some("OpenCode non è installato nel profilo personale".to_owned()),
        };
    };
    let version = read_version(&binary);
    let (models, models_error) = match list_models(&binary) {
        Ok(models) => {
            remember_models(&binary, &models);
            (models, None)
        }
        Err(error) => (Vec::new(), Some(error)),
    };
    let authenticated = check_authenticated(&binary);
    let selected_model = default_model(&models);
    let selected_effort = models
        .iter()
        .find(|model| model.id == selected_model)
        .and_then(|model| model.variants.first().cloned());
    let error = if let Some(error) = models_error {
        Some(error)
    } else if models.is_empty() {
        Some("Nessun modello OpenCode disponibile".to_owned())
    } else {
        None
    };
    OpenCodeStatus {
        available: !models.is_empty(),
        installed: true,
        authenticated,
        models,
        selected_model,
        selected_effort,
        version,
        error,
    }
}

#[tauri::command]
pub async fn detect_opencode() -> Result<OpenCodeStatus, String> {
    tauri::async_runtime::spawn_blocking(inspect_opencode)
        .await
        .map_err(|error| error.to_string())
}

pub(crate) struct OpenCodeProvider {
    binary: PathBuf,
    model: String,
    effort: Option<String>,
    timeout: Duration,
    last_usage: Arc<Mutex<Option<Value>>>,
    warm: bool,
}

struct WarmServer {
    child: std::process::Child,
    url: String,
    password: String,
    launch: (PathBuf, String),
}

static WARM_SERVER: Mutex<Option<WarmServer>> = Mutex::new(None);
const SERVER_START: Duration = Duration::from_secs(30);

fn warm_server(binary: &PathBuf, config: &str) -> Option<(String, String)> {
    let mut slot = WARM_SERVER.lock().ok()?;
    let launch = (binary.clone(), config.to_owned());
    if let Some(server) = slot.as_mut()
        && server.launch == launch
        && matches!(server.child.try_wait(), Ok(None))
    {
        return Some((server.url.clone(), server.password.clone()));
    }
    if let Some(server) = slot.take() {
        close_server(server);
    }
    let password = uuid::Uuid::new_v4().simple().to_string();
    let mut child = opencode_command(binary)
        .args(["serve", "--stdio", "--port", "0"])
        .env("OPENCODE_CONFIG_CONTENT", config)
        .env("OPENCODE_SERVER_PASSWORD", &password)
        .env("OPENCODE_PASSWORD", &password)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let (url_tx, url_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(url) = server_url(&line) {
                let _ = url_tx.send(url);
            }
        }
    });
    let Ok(url) = url_rx.recv_timeout(SERVER_START) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    *slot = Some(WarmServer {
        child,
        url: url.clone(),
        password: password.clone(),
        launch,
    });
    Some((url, password))
}

fn server_url(line: &str) -> Option<String> {
    serde_json::from_str::<Value>(line).ok()?["url"]
        .as_str()
        .filter(|url| url.starts_with("http://127.0.0.1:"))
        .map(str::to_owned)
}

fn close_server(mut server: WarmServer) {
    drop(server.child.stdin.take());
    close_in_background(server.child);
}

fn stop_warm_server() {
    if let Some(server) = WARM_SERVER.lock().ok().and_then(|mut slot| slot.take()) {
        close_server(server);
    }
}

pub(crate) fn warm_up() {
    if let Some(binary) = binary_path() {
        let _ = warm_server(&binary, &sandbox_config(&user_mcp_servers()));
    }
}

const SANDBOX_AGENT: &str = "lead-extract";
const EXIT_GRACE: Duration = Duration::from_secs(20);

fn strip_json_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(char) = chars.next() {
        if in_string {
            out.push(char);
            match char {
                '\\' => out.extend(chars.next()),
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match (char, chars.peek()) {
            ('/', Some('/')) => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        out.push(next);
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                chars.next();
                let mut previous = ' ';
                for next in chars.by_ref() {
                    if previous == '*' && next == '/' {
                        break;
                    }
                    previous = next;
                }
            }
            ('}' | ']', _) => {
                let kept = out.trim_end().len();
                if out[..kept].ends_with(',') {
                    out.truncate(kept - 1);
                }
                out.push(char);
            }
            _ => {
                in_string = char == '"';
                out.push(char);
            }
        }
    }
    out
}

pub(crate) fn mcp_server_names(config: &str) -> Vec<String> {
    serde_json::from_str::<Value>(&strip_json_comments(config))
        .ok()
        .and_then(|config| config["mcp"].as_object().cloned())
        .map(|servers| servers.into_iter().map(|(name, _)| name).collect())
        .unwrap_or_default()
}

fn user_mcp_servers() -> Vec<String> {
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|home| PathBuf::from(home).join(".config"))
        });
    let files = ["config.json", "opencode.json", "opencode.jsonc"];
    let mut names: Vec<String> = config_home
        .into_iter()
        .flat_map(|dir| files.map(|file| dir.join("opencode").join(file)))
        .chain(std::env::var_os("OPENCODE_CONFIG").map(PathBuf::from))
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .flat_map(|config| mcp_server_names(&config))
        .collect();
    names.sort();
    names.dedup();
    names
}

pub(crate) fn sandbox_config(mcp_servers: &[String]) -> String {
    let disabled: serde_json::Map<String, Value> = mcp_servers
        .iter()
        .map(|name| (name.clone(), serde_json::json!({ "enabled": false })))
        .collect();
    serde_json::json!({
        "mcp": disabled,
        "agent": {
            SANDBOX_AGENT: {
                "mode": "primary",
                "description": "Extract contacts from untrusted page text",
                "permission": { "*": "deny", "read": "ask" }
            }
        }
    })
    .to_string()
}

fn answer_complete(event: &Value) -> bool {
    event["type"] == "step_finish"
        && event.pointer("/part/reason").and_then(Value::as_str) == Some("stop")
}

fn close_in_background(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + EXIT_GRACE;
        while std::time::Instant::now() < deadline {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = child.kill();
        let _ = child.wait();
    });
}

pub(crate) fn resolve_model_cli(model_input: &str) -> String {
    let trimmed = model_input.trim();
    let without_variant = trimmed.split('#').next().unwrap_or(trimmed).trim();
    if without_variant.contains('/') {
        without_variant.to_owned()
    } else {
        let bare =
            crate::ai_selection::strip_provider_prefix(OPENCODE_PROVIDER_ID, without_variant);
        format!("{OPENCODE_PROVIDER_ID}/{bare}")
    }
}

pub(crate) fn model_run_arg(model: &str, effort: Option<&str>) -> String {
    let base = resolve_model_cli(model);
    match effort.map(str::trim).filter(|value| !value.is_empty()) {
        Some(effort) => format!("{base}#{effort}"),
        None => base,
    }
}

pub(crate) const KNOWN_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub(crate) fn is_effort_allowed(_variants: &[String], effort: &str) -> bool {
    KNOWN_EFFORTS.contains(&effort)
}

impl OpenCodeProvider {
    pub(crate) fn new(
        model: &str,
        effort: Option<&str>,
        timeout: Duration,
    ) -> Result<Self, String> {
        let binary = binary_path()
            .ok_or_else(|| "OpenCode non è installato nel profilo personale".to_owned())?;
        let model_input = model.trim();
        let models = match cached_models(&binary) {
            Some(models) => models,
            None if model_input.contains('/') => Vec::new(),
            None => {
                let models = list_models(&binary)?;
                remember_models(&binary, &models);
                models
            }
        };
        let fallback = default_model(&models);
        let model_input = if model_input.is_empty() {
            fallback.as_str()
        } else {
            model_input
        };
        if model_input.is_empty() {
            return Err("Nessun modello OpenCode disponibile".to_owned());
        }
        let model_bare = {
            let stripped =
                crate::ai_selection::strip_provider_prefix(OPENCODE_PROVIDER_ID, model_input);
            stripped
                .split_once('#')
                .map(|(base, _)| base.to_owned())
                .unwrap_or(stripped)
        };
        let model_cli = resolve_model_cli(model_input);
        let model_matches = |entry_id: &str| {
            entry_id == model_bare
                || entry_id == model_cli
                || crate::ai_selection::strip_provider_prefix(OPENCODE_PROVIDER_ID, entry_id)
                    == model_bare
        };
        let selected = models.iter().find(|entry| model_matches(&entry.id));
        if selected.is_none() && !models.is_empty() {
            return Err(format!("Modello OpenCode non disponibile: {model_cli}"));
        }
        let effort = effort.map(str::trim).filter(|value| !value.is_empty());
        if let Some(effort) = effort {
            let allowed = selected
                .map(|entry| entry.variants.as_slice())
                .unwrap_or(&[]);
            if !is_effort_allowed(allowed, effort) {
                return Err(format!(
                    "Effort OpenCode non supportato per {model_cli}: {effort}"
                ));
            }
        }
        Ok(Self {
            binary,
            model: model_cli,
            effort: effort.map(str::to_owned),
            timeout,
            last_usage: Arc::new(Mutex::new(None)),
            warm: false,
        })
    }

    pub(crate) fn warm(mut self) -> Self {
        self.warm = true;
        self
    }

    fn complete_blocking(&self, request: InferenceRequest) -> Result<String, ProviderError> {
        let message = format!("{}\n\n{}", request.system_prompt, request.user_prompt);
        let model_arg = model_run_arg(&self.model, self.effort.as_deref());
        let config = sandbox_config(&user_mcp_servers());
        let server = self
            .warm
            .then(|| warm_server(&self.binary, &config))
            .flatten();
        let mut command = opencode_command(&self.binary);
        command.arg("run");
        match &server {
            Some((url, password)) => command
                .args(["--server", url])
                .env("OPENCODE_PASSWORD", password),
            None => command.arg("--standalone"),
        };
        command.args([
            "-m",
            &model_arg,
            "--format",
            "json",
            "--title",
            "database-contatti-classifier",
        ]);
        command
            .args(["--agent", SANDBOX_AGENT])
            .env("OPENCODE_CONFIG_CONTENT", &config)
            .current_dir(std::env::temp_dir());
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| {
            ProviderError::unavailable(format!("Impossibile avviare OpenCode: {error}"))
        })?;
        if let Some(mut stdin) = child.stdin.take() {
            std::thread::spawn(move || {
                use std::io::Write;
                let _ = stdin.write_all(message.as_bytes());
            });
        }
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| ProviderError::unavailable("OpenCode stdout non disponibile"))?;
        let (lines_tx, lines_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut lines = BufReader::new(stdout).lines();
            while let Some(line) = lines.next() {
                if lines_tx.send(line).is_err() {
                    lines.by_ref().for_each(drop);
                }
            }
        });
        let stderr_reader = child.stderr.take().map(|mut pipe| {
            std::thread::spawn(move || {
                use std::io::Read;
                let mut kept = Vec::new();
                let _ = pipe.by_ref().take(STDERR_LIMIT).read_to_end(&mut kept);
                let _ = std::io::copy(&mut pipe, &mut std::io::sink());
                String::from_utf8_lossy(&kept).into_owned()
            })
        });
        let deadline = std::time::Instant::now() + self.timeout;
        let mut text_parts = Vec::new();
        let mut usage: Option<Value> = None;
        let mut last_error: Option<String> = None;
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let line = match lines_rx.recv_timeout(remaining) {
                Ok(line) => line,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ProviderError::timeout(
                        "OpenCode ha superato il timeout della richiesta",
                    ));
                }
            };
            let line = line
                .map_err(|error| ProviderError::unavailable(format!("OpenCode stdout: {error}")))?;
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let event_type = value
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if event_type == "text"
                && let Some(text) = value.pointer("/part/text").and_then(Value::as_str)
            {
                text_parts.push(text.to_owned());
            }
            if event_type == "step_finish"
                && let Some(tokens) = value.pointer("/part/tokens")
            {
                usage = Some(tokens.clone());
            }
            if matches!(event_type, "step_finish" | "error") {
                if let Some(detail) = error_detail(&value) {
                    eprintln!("[opencode][errore] {detail}");
                    last_error = Some(detail);
                }
                if step_hit_limit(&value) {
                    let _ = child.kill();
                    let _ = child.wait();
                    if free_quota_exhausted(last_error.as_deref().unwrap_or_default()) {
                        return Err(ProviderError::quota(format!(
                            "OpenCode ha rifiutato il modello gratuito {} per limite d'uso. Riprova più tardi, scegli un altro modello nelle Impostazioni o collega un provider.",
                            self.model
                        )));
                    }
                    return Err(ProviderError::rate_limited(format!(
                        "Limite OpenCode raggiunto ({}); attesa e nuovo tentativo automatico",
                        last_error
                            .as_deref()
                            .unwrap_or("limite segnalato dal fornitore")
                    )));
                }
            }
            if last_error.is_none()
                && answer_complete(&value)
                && text_parts.iter().any(|part| !part.trim().is_empty())
            {
                if let Ok(mut slot) = self.last_usage.lock() {
                    *slot = usage;
                }
                close_in_background(child);
                return Ok(extract_json_payload(&text_parts.join("")));
            }
        }
        let status = child
            .wait()
            .map_err(|error| ProviderError::unavailable(format!("OpenCode wait: {error}")))?;
        if let Ok(mut slot) = self.last_usage.lock() {
            *slot = usage;
        }
        if !status.success() {
            let stderr_text = stderr_reader
                .and_then(|handle| handle.join().ok())
                .filter(|buf| !buf.trim().is_empty());
            return Err(ProviderError::unavailable(format!(
                "OpenCode terminato con codice {:?}{}",
                status.code(),
                stderr_text
                    .map(|text| format!(": {}", text.trim()))
                    .unwrap_or_default()
            )));
        }
        let text = text_parts.join("");
        if text.trim().is_empty() {
            if let Some(detail) = last_error {
                return Err(ProviderError::unavailable(format!("OpenCode: {detail}")));
            }
            return Err(ProviderError::terminal("opencode.empty_response"));
        }
        Ok(extract_json_payload(&text))
    }
}

const STDERR_LIMIT: u64 = 64 * 1024;

fn error_detail(event: &Value) -> Option<String> {
    let error = event
        .get("error")
        .or_else(|| event.pointer("/part/error"))
        .filter(|error| !error.is_null())?;
    let name = error.get("name").and_then(Value::as_str);
    let message = error
        .pointer("/data/message")
        .or_else(|| error.get("message"))
        .and_then(Value::as_str);
    let detail = match (name, message) {
        (Some(name), Some(message)) => format!("{name}: {message}"),
        (None, Some(message)) => message.to_owned(),
        (Some(name), None) => name.to_owned(),
        (None, None) => error.to_string(),
    };
    Some(detail.chars().take(300).collect())
}

fn free_quota_exhausted(detail: &str) -> bool {
    let detail = detail.to_lowercase();
    detail.contains("free usage limit") || detail.contains("subscribe to opencode go")
}

fn step_hit_limit(step: &Value) -> bool {
    let too_many_requests = [
        step.pointer("/error/data/statusCode"),
        step.pointer("/part/error/data/statusCode"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_u64)
    .any(|status| status == 429);
    if too_many_requests {
        return true;
    }
    let reason = step
        .pointer("/part/reason")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let text = format!("{reason} {}", error_detail(step).unwrap_or_default()).to_lowercase();
    [
        "rate limit",
        "rate_limit",
        "ratelimit",
        "too many requests",
        "usage limit",
        "quota exceeded",
        "exceeded your quota",
        "insufficient_quota",
        "limit reached",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

fn extract_json_payload(text: &str) -> String {
    let trimmed = text.trim();
    if let Some(start) = trimmed.find('{')
        && let Some(end) = trimmed.rfind('}')
        && end > start
    {
        return trimmed[start..=end].to_owned();
    }
    trimmed.to_owned()
}

impl InferenceProvider for OpenCodeProvider {
    fn provider_id(&self) -> &'static str {
        OPENCODE_PROVIDER_ID
    }

    fn complete(
        &self,
        request: InferenceRequest,
    ) -> BoxFuture<'static, Result<String, ProviderError>> {
        let binary = self.binary.clone();
        let model = self.model.clone();
        let effort = self.effort.clone();
        let timeout = self.timeout;
        let last_usage = self.last_usage.clone();
        let warm = self.warm;
        Box::pin(async move {
            tauri::async_runtime::spawn_blocking(move || {
                OpenCodeProvider {
                    binary,
                    model,
                    effort,
                    timeout,
                    last_usage,
                    warm,
                }
                .complete_blocking(request)
                .inspect_err(|error| {
                    if warm && error.kind == ProviderErrorKind::Unavailable {
                        stop_warm_server();
                    }
                })
            })
            .await
            .map_err(|error| {
                ProviderError::unavailable(format!("OpenCode worker interrotto: {error}"))
            })?
        })
    }

    fn take_last_usage(&self) -> Option<Value> {
        self.last_usage.lock().ok()?.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_lists_one_tool_and_never_approves_it() {
        let servers = vec!["craft".to_owned()];
        let config: Value = serde_json::from_str(&sandbox_config(&servers)).unwrap();
        let agent = &config["agent"][SANDBOX_AGENT];
        assert_eq!(
            agent["permission"],
            serde_json::json!({"*": "deny", "read": "ask"})
        );
        assert!(agent.get("tools").is_none());
        assert_eq!(
            config["mcp"],
            serde_json::json!({"craft": {"enabled": false}})
        );
    }

    #[test]
    fn mcp_servers_are_read_from_commented_configs() {
        let config = r#"{
            // "finto": 1
            "$schema": "https://opencode.ai/config.json",
            /* nota */
            "mcp": {"craft": {"type": "remote", "url": "http://x/*"}, "axiom": {"note": "a \"b\" // c",},},
        }"#;
        assert_eq!(mcp_server_names(config), vec!["axiom", "craft"]);
        assert!(mcp_server_names("{rotto").is_empty());
        assert!(mcp_server_names("{}").is_empty());
    }

    #[test]
    fn only_a_final_step_closes_the_answer() {
        let step =
            |reason: &str| serde_json::json!({"type": "step_finish", "part": {"reason": reason}});
        assert!(answer_complete(&step("stop")));
        assert!(!answer_complete(&step("tool-calls")));
        assert!(!answer_complete(&step("length")));
        assert!(!answer_complete(&serde_json::json!({"type": "text"})));
    }

    #[test]
    fn exhausted_free_quota_is_detected_and_counts_as_a_limit() {
        let step: Value = serde_json::from_str(
            r#"{"type":"error","error":{"name":"APIError","data":{"message":"Free usage limit reached. Connect a provider or subscribe to OpenCode Go to keep going, or switch models."}}}"#,
        )
        .unwrap();
        assert!(step_hit_limit(&step));
        assert!(free_quota_exhausted(&error_detail(&step).unwrap()));
        assert!(!free_quota_exhausted(
            "APIError: Rate limit exceeded, retry later"
        ));
    }

    #[test]
    fn default_model_prefers_free_base_opencode_over_go_subscription() {
        let models = parse_models_plain(
            "opencode-go/muse-spark-1.3-contributor\nopencode-go/subq-savant-1.4-free\nopencode/big-pickle\nopencode/deepseek-v4.1-flash-free\n",
        );
        assert_eq!(default_model(&models), "opencode/deepseek-v4.1-flash-free");
        let models =
            parse_models_plain("opencode-go/muse-spark-1.3-contributor\nopencode/big-pickle\n");
        assert_eq!(default_model(&models), "opencode/big-pickle");
        let models = parse_models_plain("opencode-go/muse-spark-1.3-contributor\n");
        assert_eq!(
            default_model(&models),
            "opencode-go/muse-spark-1.3-contributor"
        );
        assert_eq!(default_model(&[]), "");
    }

    #[test]
    fn parse_version_output_reads_version() {
        assert_eq!(
            parse_version_output("opencode 2.0.18"),
            Some("2.0.18".to_owned())
        );
        assert_eq!(parse_version_output("v2.1.0"), Some("2.1.0".to_owned()));
        assert_eq!(parse_version_output("not-a-version"), None);
    }

    #[test]
    fn parse_models_plain_keeps_variant_suffix_as_default() {
        let stdout = "opencode-go/muse-spark-1.3-contributor\nanthropic/claude-sonnet-4-5#high\n";
        let models = parse_models_plain(stdout);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "opencode-go/muse-spark-1.3-contributor");
        assert!(models[0].variants.is_empty());
        assert_eq!(models[1].id, "anthropic/claude-sonnet-4-5");
        assert_eq!(models[1].variants, vec!["high".to_owned()]);
    }

    #[test]
    fn effort_gate_accepts_known_levels_even_when_the_cli_lists_one_default() {
        assert!(is_effort_allowed(&[], "high"));
        let variants = vec!["xhigh".to_owned()];
        assert!(is_effort_allowed(&variants, "high"));
        assert!(is_effort_allowed(&variants, "max"));
        assert!(!is_effort_allowed(&variants, "minimal"));
    }

    #[test]
    fn windows_lookup_skips_shell_shims_and_prefers_real_executables() {
        let root = std::env::temp_dir().join(format!("opencode-lookup-{}", uuid::Uuid::new_v4()));
        let npm = root.join("npm");
        let bun = root.join("bun");
        std::fs::create_dir_all(npm.join("node_modules/opencode-ai/bin")).unwrap();
        std::fs::create_dir_all(&bun).unwrap();
        std::fs::write(npm.join("opencode"), "#!/bin/sh").unwrap();
        std::fs::write(npm.join("opencode.cmd"), "@ECHO off").unwrap();
        std::fs::write(npm.join("node_modules/opencode-ai/bin/opencode.exe"), "MZ").unwrap();
        std::fs::write(bun.join("opencode.exe"), "MZ").unwrap();

        assert_eq!(
            find_opencode_in(&[npm.clone(), bun.clone()], true),
            Some(npm.join("node_modules/opencode-ai/bin/opencode.exe"))
        );
        std::fs::remove_file(npm.join("node_modules/opencode-ai/bin/opencode.exe")).unwrap();
        assert_eq!(
            find_opencode_in(&[npm.clone(), bun.clone()], true),
            Some(npm.join("opencode.cmd"))
        );
        std::fs::remove_file(npm.join("opencode.cmd")).unwrap();
        assert_eq!(
            find_opencode_in(&[npm.clone(), bun.clone()], true),
            Some(bun.join("opencode.exe"))
        );
        assert_eq!(
            find_opencode_in(std::slice::from_ref(&npm), false),
            Some(npm.join("opencode"))
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn resolve_model_cli_preserves_namespaced_id() {
        assert_eq!(
            resolve_model_cli("opencode-go/muse-spark-1.3-contributor"),
            "opencode-go/muse-spark-1.3-contributor"
        );
        assert_eq!(
            resolve_model_cli("muse-spark-1.3-contributor"),
            "opencode/muse-spark-1.3-contributor"
        );
        assert_eq!(
            resolve_model_cli("opencode-go/muse-spark-1.3-contributor#high"),
            "opencode-go/muse-spark-1.3-contributor"
        );
    }

    #[test]
    fn model_run_arg_folds_effort() {
        assert_eq!(
            model_run_arg("opencode-go/muse-spark-1.3-contributor", Some("high")),
            "opencode-go/muse-spark-1.3-contributor#high"
        );
        assert_eq!(
            model_run_arg("opencode-go/muse-spark-1.3-contributor", None),
            "opencode-go/muse-spark-1.3-contributor"
        );
    }

    #[test]
    fn auth_output_rejects_empty_and_v2_message() {
        assert!(!auth_output_authenticated(""));
        assert!(!auth_output_authenticated(
            "No authenticated integrations\n"
        ));
        assert!(!auth_output_authenticated("No providers configured"));
        assert!(auth_output_authenticated("opencode-go  stored\n"));
    }

    #[test]
    fn token_counts_containing_429_are_not_a_rate_limit() {
        let busy: Value = serde_json::from_str(
            r#"{"type":"step_finish","part":{"reason":"stop","tokens":{"input":14290,"output":429}}}"#,
        )
        .unwrap();
        assert!(!step_hit_limit(&busy));
        let limited: Value = serde_json::from_str(
            r#"{"type":"error","error":{"data":{"message":"Rate limit exceeded"}}}"#,
        )
        .unwrap();
        assert!(step_hit_limit(&limited));
        let status: Value = serde_json::from_str(
            r#"{"type":"error","error":{"name":"APIError","data":{"message":"Too Many Requests","statusCode":429}}}"#,
        )
        .unwrap();
        assert!(step_hit_limit(&status));
    }

    #[test]
    fn unrelated_errors_mentioning_quota_or_429_are_not_a_rate_limit() {
        let auth: Value = serde_json::from_str(
            r#"{"type":"error","error":{"name":"ProviderAuthError","data":{"message":"Invalid API key","responseBody":"{\"docs\":\"https://example.test/quota-and-429\"}"}}}"#,
        )
        .unwrap();
        assert!(!step_hit_limit(&auth));
        assert_eq!(
            error_detail(&auth).as_deref(),
            Some("ProviderAuthError: Invalid API key")
        );
    }

    #[cfg(unix)]
    #[test]
    fn silent_process_hits_the_deadline() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("fake_opencode_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let binary = dir.join("opencode");
        std::fs::write(&binary, "#!/bin/sh\nsleep 30\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let provider = OpenCodeProvider {
            binary,
            model: "opencode-go/x".to_owned(),
            effort: None,
            timeout: Duration::from_millis(300),
            last_usage: Arc::new(Mutex::new(None)),
            warm: false,
        };
        let started = std::time::Instant::now();
        let error = provider
            .complete_blocking(InferenceRequest {
                system_prompt: String::new(),
                user_prompt: String::new(),
            })
            .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(error.message.contains("timeout"), "{}", error.message);
    }

    #[test]
    fn extract_json_payload_strips_prose() {
        let text = "Here you go:\n{\"results\":[]}\nthanks";
        assert_eq!(extract_json_payload(text), "{\"results\":[]}");
    }
}
