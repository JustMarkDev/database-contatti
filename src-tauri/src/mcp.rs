use crate::{FieldFilter, ListFilters, contacts::facet_options, load_contacts};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::PathBuf;

const DEFAULT_LIMIT: usize = 20;
const MAX_LIMIT: usize = 50;
const MAILING_FIELDS: [&str; 17] = [
    "id",
    "email",
    "organization_name",
    "denomination",
    "person_name",
    "role",
    "department",
    "category",
    "subcategory",
    "contact_kind",
    "comune",
    "provincia",
    "regione",
    "paese",
    "website",
    "is_pec",
    "quality_score",
];
const PROTOCOL_VERSION: &str = "2025-06-18";
const APP_IDENTIFIER: &str = "com.mark.database-contatti";

fn database_path() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("DATABASE_CONTATTI_DB") {
        return Ok(path.into());
    }
    let base = if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })
    };
    base.map(|base| base.join(APP_IDENTIFIER).join("contatti.sqlite3"))
        .ok_or_else(|| "Cartella dati non trovata: impostare DATABASE_CONTATTI_DB".to_owned())
}

pub(crate) fn open_read_write(path: &std::path::Path) -> Result<Connection, String> {
    let mut db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| format!("Impossibile aprire {}: {error}", path.display()))?;
    crate::database::configure_connection(&mut db, false)?;
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|error| error.to_string())?;
    if version != crate::schema::LATEST_SCHEMA_VERSION {
        return Err(format!(
            "Il database è alla versione {version}, questo server MCP richiede la {}: apri e aggiorna l'app Database Contatti, poi riprova",
            crate::schema::LATEST_SCHEMA_VERSION
        ));
    }
    Ok(db)
}

fn field_filter_schema(description: &str) -> Value {
    json!({
        "type": "object",
        "description": description,
        "properties": {
            "include": {"type": "array", "items": {"type": "string"}},
            "exclude": {"type": "array", "items": {"type": "string"}}
        }
    })
}

fn tools() -> Value {
    let filter = |name: &str| field_filter_schema(&format!("Include/exclude values of `{name}`"));
    json!([
        {
            "name": "search_contacts",
            "description": "Search the email contacts database. Free-text `query` plus optional \
                include/exclude filters; use list_filter_options to see valid values. Only \
                deliverable contacts are returned (valid, not blacklisted or suppressed, \
                not automated mailboxes). Returns one page with the total match count; \
                page with `offset` to collect a whole list.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Free text (email, organization, place...)"},
                    "category": filter("category"),
                    "subcategory": filter("subcategory"),
                    "contact_kind": filter("contact_kind"),
                    "paese": filter("paese"),
                    "macroarea": filter("macroarea"),
                    "regione": filter("regione"),
                    "provincia": filter("provincia"),
                    "comune": filter("comune"),
                    "min_score": {"type": "integer", "description": "Minimum quality score (0-100)"},
                    "limit": {"type": "integer", "description": format!("Page size, default {DEFAULT_LIMIT}, max {MAX_LIMIT}")},
                    "offset": {"type": "integer", "description": "Rows to skip"},
                    "full": {"type": "boolean", "description": "Return every column (classification evidence, dates, flags). Default: only the fields needed to address and personalize a message"}
                }
            },
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "list_filter_options",
            "description": "Distinct values (with contact counts) of one filter field, \
                alphabetical order.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "field": {"type": "string", "enum": [
                        "category", "subcategory", "contact_kind", "paese", "macroarea",
                        "regione", "provincia", "comune", "source_file"
                    ]},
                    "limit": {"type": "integer", "description": "Max values, default 100"}
                },
                "required": ["field"]
            },
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "get_overview",
            "description": "Database totals: contacts, deliverable contacts, blacklist size, \
                saved search runs, queued tasks and whether the app is running a crawl or AI run.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "start_contact_search",
            "description": "Ask the Database Contatti app to run a contact search now, the same as its \
                Cerca contatti page: `request` is Italian natural language (e.g. \"pro loco in \
                Lombardia\"). The app plans categories, reads known sites, directories and the web, \
                and stores the addresses found as search results. Returns a task: poll get_task until \
                status is done or failed (a search can take many minutes), then use list_search_runs \
                and list_found_contacts. Tasks run one at a time and only while the app is open; a \
                queued task waits for the app to be idle. The search stops if OpenCode hits its limit.",
            "inputSchema": {
                "type": "object",
                "properties": {"request": {"type": "string"}},
                "required": ["request"]
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": true}
        },
        {
            "name": "start_ai_enrichment",
            "description": "Ask the app to classify the database with the AI model chosen in its settings. \
                reclassify_all=true also redoes contacts already classified. The task finishes when the \
                run has started; follow it with get_overview (ai_run_active).",
            "inputSchema": {
                "type": "object",
                "properties": {"reclassify_all": {"type": "boolean"}}
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false}
        },
        {
            "name": "get_task",
            "description": "Status of a task started with start_contact_search or start_ai_enrichment: \
                queued, running, done or failed, with the result summary or error.",
            "inputSchema": {
                "type": "object",
                "properties": {"id": {"type": "string"}},
                "required": ["id"]
            },
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "list_tasks",
            "description": "Most recent tasks, newest first.",
            "inputSchema": {
                "type": "object",
                "properties": {"limit": {"type": "integer", "description": "Default 20, max 200"}}
            },
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "cancel_task",
            "description": "Remove a task that is still queued. Running tasks are stopped from the app.",
            "inputSchema": {
                "type": "object",
                "properties": {"id": {"type": "string"}},
                "required": ["id"]
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": true}
        },
        {
            "name": "list_search_runs",
            "description": "Most recent contact search runs (manual or automatic) with status and counts. \
                Use the run id with list_found_contacts.",
            "inputSchema": {
                "type": "object",
                "properties": {"limit": {"type": "integer", "description": "Default 20, max 500"}}
            },
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "list_found_contacts",
            "description": "Addresses found by one search run, not yet in the contact database unless added.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "run_id": {"type": "string"},
                    "limit": {"type": "integer", "description": format!("Default {DEFAULT_LIMIT}, max {MAX_LIMIT}")},
                    "offset": {"type": "integer"}
                },
                "required": ["run_id"]
            },
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "add_found_contacts",
            "description": "Add the verified addresses found by a search run to the contact database, \
                like the app's \"Aggiungi al database\" button. Blacklisted addresses are skipped.",
            "inputSchema": {
                "type": "object",
                "properties": {"run_id": {"type": "string"}},
                "required": ["run_id"]
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true}
        },
        {
            "name": "search_blacklist",
            "description": "Blacklisted addresses, optionally filtered by a text fragment.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "limit": {"type": "integer", "description": format!("Default {DEFAULT_LIMIT}, max {MAX_LIMIT}")},
                    "offset": {"type": "integer"}
                }
            },
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "add_to_blacklist",
            "description": "Blacklist email addresses. Matching contacts are removed from the database \
                and future imports or searches skip them.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "emails": {"type": "array", "items": {"type": "string"}, "maxItems": 1000},
                    "note": {"type": "string"}
                },
                "required": ["emails"]
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true}
        },
        {
            "name": "remove_from_blacklist",
            "description": "Remove addresses from the blacklist so future imports and searches can add them \
                again. Contacts removed when they were blacklisted are not restored.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "emails": {"type": "array", "items": {"type": "string"}, "maxItems": 1000}
                },
                "required": ["emails"]
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true}
        },
        {
            "name": "delete_contacts",
            "description": "Permanently delete contacts by id (from search_contacts). Their source \
                records are kept as quarantined. Cannot be undone.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ids": {"type": "array", "items": {"type": "string"}, "maxItems": 500}
                },
                "required": ["ids"]
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": true}
        }
    ])
}

fn arg_usize(args: &Value, key: &str, default: usize) -> usize {
    args.get(key)
        .and_then(Value::as_u64)
        .map_or(default, |value| value as usize)
}

fn call_tool(db: &Connection, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "search_contacts" => {
            let filters: ListFilters = serde_json::from_value(args.clone())
                .map_err(|error| format!("Argomenti non validi: {error}"))?;
            let limit = arg_usize(args, "limit", DEFAULT_LIMIT).min(MAX_LIMIT);
            let list = load_contacts(db, &filters, limit, arg_usize(args, "offset", 0))?;
            let mut out = serde_json::to_value(list).map_err(|error| error.to_string())?;
            let full = args["full"].as_bool().unwrap_or(false);
            for contact in out["contacts"].as_array_mut().into_iter().flatten() {
                if let Some(fields) = contact.as_object_mut() {
                    fields.retain(|key, v| {
                        (full || MAILING_FIELDS.contains(&key.as_str()))
                            && !v.is_null()
                            && v != ""
                            && v != &json!([])
                    });
                }
            }
            Ok(out)
        }
        "list_filter_options" => {
            let field = args["field"].as_str().unwrap_or_default();
            let mut options =
                serde_json::to_value(facet_options(db)?).map_err(|error| error.to_string())?;
            let mut values = match options[field].take() {
                Value::Array(values) if field != "pec" => values,
                _ => return Err(format!("Campo non valido: {field:?}")),
            };
            values.truncate(arg_usize(args, "limit", 100));
            Ok(Value::Array(values))
        }
        "get_overview" => overview(db),
        "start_contact_search" => to_value(crate::agent_tasks::queue_task(
            db,
            crate::agent_tasks::KIND_CONTACT_SEARCH,
            required(args, "request")?,
            false,
            "mcp",
            now(),
        )?),
        "start_ai_enrichment" => to_value(crate::agent_tasks::queue_task(
            db,
            crate::agent_tasks::KIND_AI_ENRICHMENT,
            "",
            args["reclassify_all"].as_bool().unwrap_or(false),
            "mcp",
            now(),
        )?),
        "get_task" => to_value(crate::agent_tasks::get_task(db, required(args, "id")?)?),
        "list_tasks" => to_value(crate::agent_tasks::list_tasks(
            db,
            arg_usize(args, "limit", 20).min(200),
        )?),
        "cancel_task" => {
            crate::agent_tasks::cancel_task(db, required(args, "id")?)?;
            Ok(json!({"cancelled": true}))
        }
        "list_search_runs" => {
            let mut runs = crate::discovery::list_runs(db)?;
            runs.truncate(arg_usize(args, "limit", 20).min(500));
            to_value(runs)
        }
        "list_found_contacts" => to_value(crate::discovery::list_sandbox_leads(
            db,
            &run_filter(required(args, "run_id")?),
            arg_usize(args, "limit", DEFAULT_LIMIT).min(MAX_LIMIT),
            arg_usize(args, "offset", 0),
        )?),
        "add_found_contacts" => to_value(crate::discovery::promote_leads_inner(
            db,
            &run_filter(required(args, "run_id")?),
        )?),
        "search_blacklist" => search_blacklist(db, args),
        "add_to_blacklist" => {
            let note = args["note"].as_str();
            each_email(args, |email| {
                crate::blacklist::add_blacklist_email(db, email, note)
            })
        }
        "remove_from_blacklist" => each_email(args, |email| {
            crate::blacklist::remove_blacklist_email(db, email)
        }),
        "delete_contacts" => {
            let ids = string_list(args, "ids", 500)?;
            let mut deleted = 0;
            for id in &ids {
                if crate::imports::delete_contact_by_id(db, id)? {
                    deleted += 1;
                }
            }
            Ok(json!({"requested": ids.len(), "deleted": deleted}))
        }
        _ => Err(format!("Strumento sconosciuto: {name}")),
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn run_filter(run_id: &str) -> crate::discovery::LeadFilters {
    crate::discovery::LeadFilters {
        run: FieldFilter {
            include: vec![run_id.to_owned()],
            exclude: Vec::new(),
        },
        ..crate::discovery::LeadFilters::default()
    }
}

fn to_value(value: impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args[key]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("Argomento obbligatorio mancante: {key}"))
}

fn string_list(args: &Value, key: &str, max: usize) -> Result<Vec<String>, String> {
    let values: Vec<String> = args[key]
        .as_array()
        .ok_or_else(|| format!("Argomento obbligatorio mancante: {key}"))?
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect();
    if values.is_empty() {
        return Err(format!("{key} è vuoto"));
    }
    if values.len() > max {
        return Err(format!("Al massimo {max} valori per chiamata"));
    }
    Ok(values)
}

fn each_email(
    args: &Value,
    mut apply: impl FnMut(&str) -> Result<bool, String>,
) -> Result<Value, String> {
    let emails = string_list(args, "emails", 1000)?;
    let mut changed = 0;
    let mut invalid = Vec::new();
    for email in &emails {
        match apply(email) {
            Ok(true) => changed += 1,
            Ok(false) => {}
            Err(error) => invalid.push(json!({"email": email, "error": error})),
        }
    }
    Ok(json!({"requested": emails.len(), "changed": changed, "invalid": invalid}))
}

fn count(db: &Connection, sql: &str) -> Result<i64, String> {
    db.query_row(sql, [], |row| row.get(0))
        .map_err(|error| error.to_string())
}

fn overview(db: &Connection) -> Result<Value, String> {
    let deliverable = load_contacts(db, &ListFilters::default(), 1, 0)?.total;
    Ok(json!({
        "contacts": count(db, "SELECT count(*) FROM contacts")?,
        "deliverable_contacts": deliverable,
        "blacklist": count(db, "SELECT count(*) FROM blacklist")?,
        "search_runs": count(db, "SELECT count(*) FROM search_runs")?,
        "tasks_queued": count(db, "SELECT count(*) FROM scheduled_jobs WHERE enabled=1 AND status='idle'")?,
        "task_running": count(db, "SELECT count(*) FROM scheduled_jobs WHERE status='running'")? > 0,
        "crawl_running": count(db, "SELECT count(*) FROM search_runs WHERE status='running'")? > 0,
        "ai_run_active": count(db, "SELECT count(*) FROM ai_classification_runs WHERE status IN ('running','pausing')")? > 0,
        "schema_version": crate::schema::LATEST_SCHEMA_VERSION,
    }))
}

fn search_blacklist(db: &Connection, args: &Value) -> Result<Value, String> {
    let pattern = format!(
        "%{}%",
        args["query"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_lowercase()
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    );
    let limit = arg_usize(args, "limit", DEFAULT_LIMIT).min(MAX_LIMIT);
    let offset = arg_usize(args, "offset", 0);
    let total: i64 = db
        .query_row(
            "SELECT count(*) FROM blacklist WHERE normalized_email LIKE ?1 ESCAPE '\\'",
            params![pattern],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    let mut statement = db
        .prepare(
            "SELECT normalized_email,source_file,imported_at,note FROM blacklist
             WHERE normalized_email LIKE ?1 ESCAPE '\\'
             ORDER BY normalized_email LIMIT ?2 OFFSET ?3",
        )
        .map_err(|error| error.to_string())?;
    let entries = statement
        .query_map(params![pattern, limit as i64, offset as i64], |row| {
            Ok(json!({
                "email": row.get::<_, String>(0)?,
                "source": row.get::<_, Option<String>>(1)?,
                "added_at": row.get::<_, Option<String>>(2)?,
                "note": row.get::<_, Option<String>>(3)?,
            }))
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(json!({"total": total, "entries": entries}))
}

pub(crate) fn handle(db: &Connection, message: &Value) -> Option<Value> {
    let id = message.get("id")?.clone();
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL_VERSION),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "database-contatti", "version": env!("CARGO_PKG_VERSION")},
            "instructions": "Database Contatti: Italian institutional email contacts. Read with search_contacts. \
                Start a contact search with start_contact_search and poll get_task; the desktop app runs \
                it while open. Review results with list_search_runs and list_found_contacts, then \
                add_found_contacts to import them. Scheduling is up to the client."
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let outcome = call_tool(
                db,
                params["name"].as_str().unwrap_or_default(),
                &params["arguments"],
            );
            let (text, is_error) = match outcome {
                Ok(value) => (value.to_string(), false),
                Err(error) => (error, true),
            };
            json!({"content": [{"type": "text", "text": text}], "isError": is_error})
        }
        method => {
            return Some(json!({
                "jsonrpc": "2.0", "id": id,
                "error": {"code": -32601, "message": format!("Metodo non supportato: {method}")}
            }));
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

pub fn run_mcp() -> Result<(), String> {
    let path = database_path()?;
    let db = open_read_write(&path)?;
    eprintln!("[mcp] database: {}", path.display());
    let mut stdout = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|error| error.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(message) => handle(&db, &message),
            Err(error) => Some(json!({
                "jsonrpc": "2.0", "id": null,
                "error": {"code": -32700, "message": error.to_string()}
            })),
        };
        if let Some(reply) = reply {
            writeln!(stdout, "{reply}")
                .and_then(|()| stdout.flush())
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}
