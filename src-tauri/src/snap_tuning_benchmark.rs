use crate::TAXONOMY;
use crate::ai_batch::BatchContactItem;
use crate::ai_subq::{
    ChoiceAnswer, FieldProfile, SubqClient, ambiguous_places_for_snap, apply_unique_place_answers,
    build_batched_subcategory_questions, build_geography_questions,
    category_needs_subcategory_pass, compact_snap_fields_with_profile, extract_place_candidates,
    is_high_value_contact, optional_subcategory_answer, parse_projected_cascade_judgment,
    project_contact_answers, resolve_api_key, taxonomy_state_blob_filtered,
};
use crate::benchmark::{ReviewedCase, reviewed_corpus};
use crate::benchmark_extended::extended_corpus;
use crate::normalize_key;
use crate::schema::migrate_database;
use futures::{StreamExt, stream};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const DEFAULT_MODEL: &str = "subq-snap-1.3";
const SUBCATEGORY_RULES: &str = crate::ai_cascade::SUBCATEGORY_RULES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptStyle {
    Labels,
    Subcategories,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubMode {
    Off,
    HighValue,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    Corpus,
    Shuffle,
    WindowShuffle,
}

#[derive(Debug, Clone)]
struct TuneConfig {
    name: String,
    batch: usize,
    concurrency: usize,
    profile: FieldProfile,
    prompt: PromptStyle,
    subs: SubMode,
    order: Order,
    include_kind: bool,
    isolate: bool,
    rules: bool,
    subrule: bool,
    geo_hint: bool,
    details: bool,
    fewshot: bool,
}

impl TuneConfig {
    fn parse(spec: &str) -> Result<Self, String> {
        let parts = spec.split(':').collect::<Vec<_>>();
        if parts.len() != 8 {
            return Err(format!(
                "config must be name:batch:concurrency:profile:prompt:subs:order:flags, got {spec}"
            ));
        }
        let name = parts[0].to_owned();
        let batch = parts[1]
            .parse::<usize>()
            .map_err(|error| format!("bad batch in {spec}: {error}"))?;
        let concurrency = parts[2]
            .parse::<usize>()
            .map_err(|error| format!("bad concurrency in {spec}: {error}"))?;
        let profile = match parts[3] {
            "slim" => FieldProfile::Slim,
            "full" => FieldProfile::Full,
            other => return Err(format!("bad profile `{other}`")),
        };
        let prompt = match parts[4] {
            "labels" => PromptStyle::Labels,
            "subs" => PromptStyle::Subcategories,
            other => return Err(format!("bad prompt `{other}`")),
        };
        let subs = match parts[5] {
            "off" => SubMode::Off,
            "hv" => SubMode::HighValue,
            "all" => SubMode::All,
            other => return Err(format!("bad subs `{other}`")),
        };
        let order = match parts[6] {
            "corpus" => Order::Corpus,
            "shuffle" => Order::Shuffle,
            "window" => Order::WindowShuffle,
            other => return Err(format!("bad order `{other}`")),
        };
        let flags = parts[7].split('+').collect::<Vec<_>>();
        let include_kind = flags.contains(&"kind");
        let isolate = flags.contains(&"isolate");
        let rules = !flags.contains(&"norules");
        let subrule = !flags.contains(&"nosubrule");
        let geo_hint = flags.contains(&"geo");
        let details = flags.contains(&"details");
        let fewshot = flags.contains(&"fewshot");
        Ok(Self {
            name,
            batch: batch.max(1),
            concurrency: concurrency.max(1),
            profile,
            prompt,
            subs,
            order,
            include_kind,
            isolate,
            rules,
            subrule,
            geo_hint,
            details,
            fewshot,
        })
    }
}

fn default_configs() -> Vec<TuneConfig> {
    [
        "b1-c16:1:16:slim:labels:hv:shuffle:none",
        "b4-c8:4:8:slim:labels:hv:shuffle:none",
        "b8-c8:8:8:slim:labels:hv:shuffle:none",
        "b8-c16:8:16:slim:labels:hv:shuffle:none",
        "b12-c8:12:8:slim:labels:hv:shuffle:none",
        "b16-c8:16:8:slim:labels:hv:shuffle:none",
        "b8-full:8:8:full:labels:hv:shuffle:none",
        "b8-kind:8:8:slim:labels:hv:shuffle:kind",
        "b8-subs:8:8:slim:subs:all:shuffle:none",
        "b8-subs-kind:8:8:slim:subs:all:shuffle:kind",
        "b8-subs-corpus:8:8:slim:subs:all:corpus:none",
        "b8-subs-isolate:8:8:slim:subs:all:shuffle:isolate",
        "b8-all:8:8:slim:labels:all:shuffle:none",
        "b8-subs-hv:8:8:slim:subs:hv:shuffle:none",
        "b8-all-kind:8:8:slim:labels:all:shuffle:kind",
        "b8-all-isolate:8:8:slim:labels:all:shuffle:isolate",
        "b16-all:16:8:slim:labels:all:shuffle:none",
    ]
    .iter()
    .map(|spec| TuneConfig::parse(spec).unwrap())
    .collect()
}

fn configs_from_env() -> Vec<TuneConfig> {
    match std::env::var("SNAP_TUNE_CONFIGS") {
        Ok(value) if !value.trim().is_empty() => value
            .split(',')
            .map(str::trim)
            .filter(|spec| !spec.is_empty())
            .map(TuneConfig::parse)
            .collect::<Result<Vec<_>, _>>()
            .expect("SNAP_TUNE_CONFIGS"),
        _ => default_configs(),
    }
}

type TaxonomyFixture = (
    Vec<(String, Vec<String>)>,
    HashMap<(String, Option<String>, String), String>,
);

fn taxonomy_fixture(legacy: bool) -> TaxonomyFixture {
    const EVOLVED: [&str; 3] = ["avis", "unitalsi", "circoloricreativoarci"];
    let mut categories = Vec::new();
    let mut display_names = HashMap::new();
    for (category, subcategories) in TAXONOMY {
        let category_key = normalize_key(category);
        display_names.insert(
            ("category".to_owned(), None, category_key.clone()),
            (*category).to_owned(),
        );
        let mut subcategory_keys = Vec::new();
        for subcategory in *subcategories {
            let subcategory_key = if *subcategory == "Forze dell'ordine" {
                "law_enforcement".to_owned()
            } else {
                normalize_key(subcategory)
            };
            if legacy && EVOLVED.contains(&subcategory_key.as_str()) {
                continue;
            }
            display_names.insert(
                (
                    "subcategory".to_owned(),
                    Some(category_key.clone()),
                    subcategory_key.clone(),
                ),
                (*subcategory).to_owned(),
            );
            subcategory_keys.push(subcategory_key);
        }
        categories.push((category_key, subcategory_keys));
    }
    (categories, display_names)
}

fn synthetic_email(case_id: &str, index: usize) -> String {
    let slug = case_id
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect::<String>();
    format!("utente{index}-{slug}@example.test")
}

fn source_context(case: &ReviewedCase, index: usize, noise_geo: bool) -> String {
    let email = synthetic_email(case.id, index);
    let mut source_fields = json!({
        "Evidence": case.evidence,
        "Denominazione": case.evidence,
        "Email": email,
        "ContactKind": case.contact_kind,
        "Paese": case.country
    });
    if noise_geo {
        source_fields["Comune"] = json!("Roma");
        source_fields["Provincia"] = json!("RM");
        source_fields["Regione"] = json!("Lazio");
    }
    json!([
        {
            "source_id": "canonical_record",
            "source_path": "Database/canonical_contact",
            "fields": {
                "Email": email,
                "Denominazione": case.evidence,
                "ContactKind": case.contact_kind,
                "Paese": case.country
            }
        },
        {
            "source_id": format!("src-{index}"),
            "source_path": "reviewed_benchmark.csv",
            "fields": source_fields
        }
    ])
    .to_string()
}

fn category_criteria(
    taxonomy: &[(String, Vec<String>)],
    display_names: &HashMap<(String, Option<String>, String), String>,
    style: PromptStyle,
) -> Map<String, Value> {
    let mut criteria = Map::new();
    for (category, subcategories) in taxonomy {
        let label = display_names
            .get(&("category".to_owned(), None, category.clone()))
            .cloned()
            .unwrap_or_else(|| category.clone());
        let value = match style {
            PromptStyle::Labels => label,
            PromptStyle::Subcategories => {
                let subs = subcategories
                    .iter()
                    .map(|subcategory| {
                        display_names
                            .get(&(
                                "subcategory".to_owned(),
                                Some(category.clone()),
                                subcategory.clone(),
                            ))
                            .cloned()
                            .unwrap_or_else(|| subcategory.clone())
                    })
                    .collect::<Vec<_>>();
                format!("{label}: {}", subs.join(", "))
            }
        };
        criteria.insert(category.clone(), Value::String(value));
    }
    criteria.insert(
        "none_fit".to_owned(),
        Value::String("Nessuna categoria attiva descrive questo ente".to_owned()),
    );
    criteria
}

fn build_category_questions(
    batch_len: usize,
    criteria: &Map<String, Value>,
    isolate: bool,
) -> Map<String, Value> {
    let mut questions = Map::new();
    for index in 0..batch_len {
        let instructions = if isolate {
            format!(
                "Which taxonomy category best fits `contacts[{index}].fields` only? Use email domain and denomination as primary evidence. Other contacts in this batch are independent: never transfer facts between contacts. Prefer the most specific sector over generic public administration. Choose none_fit only when none cover the entity."
            )
        } else {
            format!(
                "Which taxonomy category best fits `contacts[{index}].fields`? Use email domain and denomination as primary evidence. Prefer the most specific sector over generic public administration. Choose none_fit only when none cover the entity."
            )
        };
        questions.insert(
            format!("category__{index}"),
            json!({
                "type": "choice",
                "instructions": instructions,
                "criteria": criteria.clone()
            }),
        );
    }
    questions
}

fn country_question(index: usize) -> Value {
    json!({
        "type": "choice",
        "instructions": format!(
            "Which country is `contacts[{index}].fields` in? Use address, phone prefix, canton/province and domain as evidence. Keep the stored `country` unless the evidence clearly contradicts it."
        ),
        "criteria": {
            "Italia": "Italian comune, province, region, phone +39 or .it domain",
            "Svizzera": "Swiss municipality, canton, phone +41 or .ch domain",
            "unknown": "No country is reliably supported by the evidence"
        }
    })
}

fn build_batch_questions(
    chunk: &[TuneItem],
    criteria: &Map<String, Value>,
    isolate: bool,
    places: &[crate::ai_subq::PlaceCandidates],
    geo_hint: bool,
) -> Map<String, Value> {
    let mut questions = build_category_questions(chunk.len(), criteria, isolate);
    for index in 0..chunk.len() {
        questions.insert(format!("country__{index}"), country_question(index));
        if let Some(candidates) = places.get(index) {
            let mut geography = build_geography_questions(&ambiguous_places_for_snap(candidates));
            if geo_hint && let Some(question) = geography.get_mut("municipality") {
                question["instructions"] = Value::String(crate::ai_subq::GEO_RULES.to_owned());
            }
            for (key, question) in geography {
                questions.insert(format!("{key}__{index}"), question);
            }
        }
    }
    questions
}

#[allow(clippy::too_many_arguments)]
fn build_batch_state(
    chunk: &[TuneItem],
    taxonomy: &[(String, Vec<String>)],
    display_names: &HashMap<(String, Option<String>, String), String>,
    profile: FieldProfile,
    include_kind: bool,
    subcategory_categories: Option<&[String]>,
    include_all_subcategories: bool,
    rules: Option<&str>,
    details: bool,
    fewshot: bool,
) -> Value {
    let contacts = chunk
        .iter()
        .map(|item| {
            let mut fields = compact_snap_fields_with_profile(&item.item.source_context, profile);
            if include_kind {
                for key in ["ContactKind", "Paese"] {
                    if let Some(value) = item.extra_fields.get(key) {
                        fields
                            .entry(key.to_owned())
                            .or_insert_with(|| Value::String(value.clone()));
                    }
                }
            }
            json!({
                "contact_id": item.item.id,
                "country": item.item.country,
                "fields": fields
            })
        })
        .collect::<Vec<_>>();
    let mut state = json!({
        "taxonomy": taxonomy_state_blob_filtered(
            taxonomy,
            display_names,
            subcategory_categories,
            include_all_subcategories
        ),
        "contacts": contacts
    });
    if let Some(rules) = rules
        && let Some(object) = state.as_object_mut()
    {
        object.insert("rules".to_owned(), Value::String(rules.to_owned()));
    }
    if details && let Some(object) = state.as_object_mut() {
        object.insert("details".to_owned(), taxonomy_details_blob());
    }
    if fewshot && let Some(object) = state.as_object_mut() {
        object.insert("examples".to_owned(), few_shot_blob());
    }
    state
}

fn open_bench_db() -> Connection {
    let mut db = Connection::open_in_memory().expect("memory db");
    migrate_database(&mut db, None, false).expect("migrate");
    db
}

fn gold_geo_map() -> HashMap<String, (Option<String>, Option<String>)> {
    let db = open_bench_db();
    let mut map = HashMap::new();
    for country in ["Italia", "Svizzera"] {
        let places = crate::gazetteer::catalog(&db, country).unwrap_or_default();
        for place in places.iter().filter(|place| place.level == "municipality") {
            let provincia = place
                .parents
                .iter()
                .find(|(level, _)| level == "province" || level == "canton")
                .map(|(_, name)| name.clone());
            let regione = place
                .parents
                .iter()
                .find(|(level, _)| level == "region")
                .map(|(_, name)| name.clone());
            let key = format!("{country}:{}", crate::gazetteer::norm(&place.name));
            map.entry(key)
                .or_insert_with(|| (provincia.clone(), regione.clone()));
            for alias in &place.aliases {
                map.entry(format!("{country}:{}", crate::gazetteer::norm(alias)))
                    .or_insert_with(|| (provincia.clone(), regione.clone()));
            }
        }
    }
    map
}

fn taxonomy_details_blob() -> Value {
    static CACHE: OnceLock<Value> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let db = open_bench_db();
            let mut statement = db
                .prepare(
                    "SELECT level,parent_semantic_key,semantic_key,display_name,definition,synonyms,inclusions,exclusions
                     FROM taxonomy_entries
                     WHERE taxonomy_version_id=(SELECT id FROM taxonomy_versions WHERE status='active')",
                )
                .expect("taxonomy details");
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                    ))
                })
                .expect("taxonomy details rows");
            let mut categories = Map::new();
            let mut subcategories = Map::new();
            for row in rows {
                let (level, parent, key, display_name, definition, synonyms, inclusions, exclusions) =
                    row.expect("taxonomy detail");
                let definition = serde_json::from_str::<Value>(&definition)
                    .ok()
                    .and_then(|value| {
                        value
                            .get("it")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                            .or_else(|| {
                                value.as_object().and_then(|object| {
                                    object
                                        .values()
                                        .next()
                                        .and_then(Value::as_str)
                                        .map(str::to_owned)
                                })
                            })
                    })
                    .unwrap_or_default();
                let list = |value: &str| {
                    serde_json::from_str::<Vec<String>>(value)
                        .unwrap_or_default()
                        .join("; ")
                };
                let synonyms = list(&synonyms);
                let inclusions = list(&inclusions);
                let exclusions = list(&exclusions);
                let mut parts = Vec::new();
                if definition != display_name && !definition.is_empty() {
                    parts.push(definition);
                }
                if !synonyms.is_empty() {
                    parts.push(format!("sinonimi: {synonyms}"));
                }
                if !inclusions.is_empty() {
                    parts.push(format!("include: {inclusions}"));
                }
                if !exclusions.is_empty() {
                    parts.push(format!("esclude: {exclusions}"));
                }
                if parts.is_empty() {
                    continue;
                }
                let text = parts.join(" | ");
                if level == "category" {
                    categories.insert(key, Value::String(text));
                } else if let Some(parent) = parent {
                    let entry = subcategories
                        .entry(parent)
                        .or_insert_with(|| Value::Object(Map::new()));
                    if let Some(object) = entry.as_object_mut() {
                        object.insert(key, Value::String(text));
                    }
                }
            }
            json!({
                "categories": categories,
                "subcategories": subcategories,
            })
        })
        .clone()
}

fn few_shot_blob() -> Value {
    static CACHE: OnceLock<Value> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            json!({
                "teatro": ["Teatro Regio di Parma", "Teatro Comunale di Modena"],
                "circoloricreativoarci": ["Casa del Popolo di Modena", "Circolo ARCI Reggio"],
                "avis": ["AVIS Provinciale di Verona"],
                "unitalsi": ["Unitalsi Sezione di Padova"],
                "universitàaltaformazione": ["Conservatorio di Parma", "Accademia di Belle Arti di Venezia"],
                "secondariadiprimogrado": ["Scuola Media Galileo Galilei, Parma"],
                "parrocchia": ["Parrocchia di San Giovanni, Parma"],
                "chiesa": ["Monastero delle Clarisse, Parma"],
                "comune": ["Comune di Parma"],
                "consorzioentepubblico": ["Consorzio di Bonifica, Parma"]
            })
        })
        .clone()
}

fn tag_for(id: &str) -> String {
    if id.starts_with("tax-") {
        "taxonomy".to_owned()
    } else if id.starts_with("poison-") {
        "poison".to_owned()
    } else if id.starts_with("geo-") {
        "geo".to_owned()
    } else if id.starts_with("fuzz-hard") {
        "fuzz-hard".to_owned()
    } else if id.starts_with("fuzz-") {
        "fuzz".to_owned()
    } else {
        "reviewed".to_owned()
    }
}

fn generic_category(category: Option<&str>) -> bool {
    matches!(category, None | Some("varie"))
}

fn generic_subcategory(subcategory: Option<&str>) -> bool {
    match subcategory {
        None => true,
        Some(value) => {
            value.starts_with("altro")
                || value == "associazionegenerica"
                || value == "entenondeterminato"
                || value == "datomistoodarevisionare"
        }
    }
}

fn same_place(left: Option<&str>, right: Option<&str>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(a), Some(b)) => crate::gazetteer::norm(a) == crate::gazetteer::norm(b),
        _ => false,
    }
}

#[derive(Debug, Clone)]
struct TuneItem {
    item: BatchContactItem,
    extra_fields: HashMap<String, String>,
    gold_category: String,
    gold_subcategory: Option<String>,
    gold_comune: Option<String>,
    gold_provincia: Option<String>,
    gold_regione: Option<String>,
    tag: String,
    label_case: bool,
    high_value: bool,
}

fn gold_key(value: &str) -> String {
    if value == "Forze dell'ordine" {
        "law_enforcement".to_owned()
    } else {
        normalize_key(value)
    }
}

fn build_items(
    cases: &[ReviewedCase],
    noise_geo: bool,
    geo: &HashMap<String, (Option<String>, Option<String>)>,
) -> Vec<TuneItem> {
    cases
        .iter()
        .enumerate()
        .map(|(index, case)| {
            let email = synthetic_email(case.id, index);
            let context = source_context(case, index, noise_geo);
            let high_value = is_high_value_contact(&email, &context);
            let mut extra_fields = HashMap::new();
            extra_fields.insert("ContactKind".to_owned(), case.contact_kind.to_owned());
            extra_fields.insert("Paese".to_owned(), case.country.to_owned());
            let (gold_provincia, gold_regione) = case
                .geography
                .as_ref()
                .and_then(|city| {
                    geo.get(&format!(
                        "{}:{}",
                        case.country,
                        crate::gazetteer::norm(city)
                    ))
                })
                .cloned()
                .unwrap_or((None, None));
            TuneItem {
                item: BatchContactItem {
                    id: case.id.to_owned(),
                    country: case.country.to_owned(),
                    source_context: context,
                    previous_errors: Vec::new(),
                    current_category: None,
                },
                extra_fields,
                gold_category: gold_key(case.category),
                gold_subcategory: case.subcategory.map(gold_key),
                gold_comune: case.geography.map(str::to_owned),
                gold_provincia,
                gold_regione,
                tag: tag_for(case.id),
                label_case: !case.category.starts_with("__"),
                high_value,
            }
        })
        .collect()
}

fn shuffled<T>(items: &[T], seed: u64) -> Vec<usize> {
    let mut indices = (0..items.len()).collect::<Vec<_>>();
    let mut state = seed | 1;
    for index in (1..indices.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let swap = (state as usize) % (index + 1);
        indices.swap(index, swap);
    }
    indices
}

#[derive(Debug, Clone)]
struct Judged {
    item: TuneItem,
    category: Option<String>,
    category_confidence: f64,
    subcategory: Option<String>,
    subcategory_confidence: f64,
    comune: Option<String>,
    provincia: Option<String>,
    regione: Option<String>,
    asked_subcategory: bool,
    geo_asked: bool,
    geo_unique: bool,
}

fn projected_category(projected: &Value) -> (Option<String>, f64) {
    let Some(category) = projected.get("category") else {
        return (None, 0.0);
    };
    let Ok(answer) = serde_json::from_value::<ChoiceAnswer>(category.clone()) else {
        return (None, 0.0);
    };
    if answer.choice.is_empty() || answer.choice == "none_fit" {
        (None, answer.confidence)
    } else {
        (Some(answer.choice), answer.confidence)
    }
}

fn projected_subcategory(projected: &Value) -> (Option<String>, f64) {
    match optional_subcategory_answer(projected) {
        Ok(Some(answer)) if !answer.choice.is_empty() && answer.choice != "none_fit" => {
            (Some(answer.choice), answer.confidence)
        }
        Ok(Some(answer)) => (None, answer.confidence),
        Ok(None) => (None, 0.0),
        Err(_) => (None, 0.0),
    }
}

fn usage_of(response: &Value) -> (u64, u64) {
    let usage = response.get("usage");
    (
        usage
            .and_then(|value| value.get("input_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        usage
            .and_then(|value| value.get("output_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
    )
}

fn rtt_of(response: &Value) -> f64 {
    response
        .get("_client_rtt_ms")
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
}

#[derive(Debug, Default)]
struct Usage {
    input_tokens: u64,
    output_tokens: u64,
    calls: u64,
    rtts: Vec<f64>,
}

impl Usage {
    fn merge(&mut self, other: &Usage) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.calls += other.calls;
        self.rtts.extend_from_slice(&other.rtts);
    }
}

fn choice_of(answer: Option<&ChoiceAnswer>) -> Option<String> {
    answer
        .filter(|answer| {
            !answer.choice.is_empty() && answer.choice != "none_fit" && answer.choice != "unknown"
        })
        .map(|answer| answer.choice.clone())
}

async fn run_chunk(
    subq: SubqClient,
    chunk: Vec<TuneItem>,
    taxonomy: Vec<(String, Vec<String>)>,
    display_names: HashMap<(String, Option<String>, String), String>,
    config: TuneConfig,
) -> (Vec<Judged>, Usage) {
    let mut usage = Usage::default();
    let criteria = category_criteria(&taxonomy, &display_names, config.prompt);
    let places = chunk
        .iter()
        .map(|item| extract_place_candidates(&item.item.source_context, &item.item.country))
        .collect::<Vec<_>>();
    let state = build_batch_state(
        &chunk,
        &taxonomy,
        &display_names,
        config.profile,
        config.include_kind,
        Some(&[]),
        false,
        config.rules.then_some(crate::ai_cascade::CATEGORY_RULES),
        config.details,
        false,
    );
    let questions =
        build_batch_questions(&chunk, &criteria, config.isolate, &places, config.geo_hint);
    let response = subq
        .system_one(state, questions)
        .await
        .unwrap_or_else(|error| panic!("snap pass1 failed: {}", error.message));
    let (input, output) = usage_of(&response);
    usage.input_tokens += input;
    usage.output_tokens += output;
    usage.calls += 1;
    usage.rtts.push(rtt_of(&response));
    let answers = response.get("answers").cloned().unwrap_or(json!({}));

    let mut judged = chunk
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            let projected = project_contact_answers(&answers, index);
            let mut judgment =
                parse_projected_cascade_judgment(projected.clone(), response.clone()).ok();
            if let Some(judgment) = judgment.as_mut() {
                apply_unique_place_answers(judgment, &places[index]);
            }
            let (category, category_confidence, subcategory, subcategory_confidence) =
                match judgment.as_ref() {
                    Some(judgment) if judgment.category.choice != "none_fit" => (
                        Some(judgment.category.choice.clone()),
                        judgment.category.confidence,
                        choice_of(Some(&judgment.subcategory)),
                        judgment.subcategory.confidence,
                    ),
                    Some(judgment) => (
                        None,
                        judgment.category.confidence,
                        choice_of(Some(&judgment.subcategory)),
                        judgment.subcategory.confidence,
                    ),
                    None => {
                        let (category, confidence) = projected_category(&projected);
                        (category, confidence, None, 0.0)
                    }
                };
            let (comune, provincia, regione) = match judgment.as_ref() {
                Some(judgment) => (
                    choice_of(judgment.municipality.as_ref()),
                    choice_of(judgment.province.as_ref()),
                    choice_of(judgment.region.as_ref()),
                ),
                None => (None, None, None),
            };
            Judged {
                item,
                category,
                category_confidence,
                subcategory,
                subcategory_confidence,
                comune,
                provincia,
                regione,
                asked_subcategory: false,
                geo_asked: places[index].municipalities.len() > 1,
                geo_unique: places[index].municipalities.len() == 1,
            }
        })
        .collect::<Vec<_>>();

    if config.subs == SubMode::Off {
        return (judged, usage);
    }

    let slots = judged
        .iter()
        .enumerate()
        .filter_map(|(index, judged)| {
            let category = judged.category.as_ref()?;
            if !category_needs_subcategory_pass(category, &taxonomy) {
                return None;
            }
            match config.subs {
                SubMode::All => Some((index, category.clone())),
                SubMode::HighValue if judged.item.high_value => Some((index, category.clone())),
                _ => None,
            }
        })
        .collect::<Vec<_>>();

    if slots.is_empty() {
        return (judged, usage);
    }

    let sub_items = slots
        .iter()
        .map(|(index, _)| judged[*index].item.clone())
        .collect::<Vec<_>>();
    let sub_categories = slots
        .iter()
        .map(|(_, category)| category.clone())
        .collect::<Vec<_>>();
    let sub_state = build_batch_state(
        &sub_items,
        &taxonomy,
        &display_names,
        FieldProfile::Full,
        config.include_kind,
        Some(&sub_categories),
        false,
        config.subrule.then_some(SUBCATEGORY_RULES),
        config.details,
        config.fewshot,
    );
    let local_slots = slots
        .iter()
        .enumerate()
        .map(|(local, (_, category))| (local, category.clone()))
        .collect::<Vec<_>>();
    let sub_questions =
        build_batched_subcategory_questions(&local_slots, &taxonomy, &display_names);
    let sub_response = subq
        .system_one(sub_state, sub_questions)
        .await
        .unwrap_or_else(|error| panic!("snap subcategory failed: {}", error.message));
    let (input, output) = usage_of(&sub_response);
    usage.input_tokens += input;
    usage.output_tokens += output;
    usage.calls += 1;
    usage.rtts.push(rtt_of(&sub_response));
    let sub_answers = sub_response.get("answers").cloned().unwrap_or(json!({}));

    for (local, (index, _)) in slots.iter().enumerate() {
        let projected = project_contact_answers(&sub_answers, local);
        let (subcategory, subcategory_confidence) = projected_subcategory(&projected);
        if let Some(judged) = judged.get_mut(*index) {
            judged.subcategory = subcategory;
            judged.subcategory_confidence = subcategory_confidence;
            judged.asked_subcategory = true;
        }
    }

    (judged, usage)
}

#[derive(Debug, Serialize, Clone)]
struct CaseRecord {
    config: String,
    run: usize,
    case_id: String,
    batch_size: usize,
    tag: String,
    gold_category: String,
    gold_subcategory: Option<String>,
    gold_comune: Option<String>,
    gold_provincia: Option<String>,
    gold_regione: Option<String>,
    label_case: bool,
    category: Option<String>,
    category_confidence: f64,
    category_correct: bool,
    subcategory: Option<String>,
    subcategory_confidence: f64,
    subcategory_correct: bool,
    category_correct_for_subcategory: bool,
    asked_subcategory: bool,
    high_value: bool,
    comune: Option<String>,
    provincia: Option<String>,
    regione: Option<String>,
    comune_correct: bool,
    provincia_correct: bool,
    regione_correct: bool,
    geo_asked: bool,
    geo_unique: bool,
    generic: bool,
}

#[derive(Debug, Default, Serialize, Clone)]
struct ThresholdPoint {
    threshold: f64,
    accepted: usize,
    correct: usize,
    coverage: f64,
    precision: f64,
    expected_accuracy_with_escalation: f64,
}

#[derive(Debug, Default, Serialize, Clone)]
struct CalibrationBin {
    low: f64,
    high: f64,
    count: usize,
    mean_confidence: f64,
    accuracy: f64,
}

#[derive(Debug, Default, Serialize, Clone)]
struct Summary {
    config: String,
    run: usize,
    batch: usize,
    concurrency: usize,
    profile: String,
    prompt: String,
    subs: String,
    order: String,
    include_kind: bool,
    isolate: bool,
    rules: bool,
    subrule: bool,
    geo_hint: bool,
    details: bool,
    fewshot: bool,
    labeled_cases: usize,
    subcategory_cases: usize,
    wall_ms: f64,
    contacts_per_second: f64,
    requests_per_minute: f64,
    tokens_per_minute: f64,
    input_tokens: u64,
    output_tokens: u64,
    calls: u64,
    tokens_per_case: f64,
    rtt_mean_ms: f64,
    rtt_p50_ms: f64,
    rtt_p95_ms: f64,
    category_accuracy: f64,
    category_coverage: f64,
    category_precision: f64,
    category_mean_confidence: f64,
    category_confidence_correct: f64,
    category_confidence_wrong: f64,
    category_ece: f64,
    category_brier: f64,
    generic_rate: f64,
    generic_category_rate: f64,
    generic_subcategory_rate: f64,
    subcategory_asked: usize,
    subcategory_coverage: f64,
    subcategory_accuracy: f64,
    subcategory_precision: f64,
    subcategory_accuracy_when_category_correct: f64,
    subcategory_mean_confidence: f64,
    geo_comune_cases: usize,
    geo_comune_coverage: f64,
    geo_comune_precision: f64,
    geo_comune_accuracy: f64,
    geo_provincia_cases: usize,
    geo_provincia_coverage: f64,
    geo_provincia_precision: f64,
    geo_provincia_accuracy: f64,
    geo_regione_cases: usize,
    geo_regione_coverage: f64,
    geo_regione_precision: f64,
    geo_regione_accuracy: f64,
    geo_no_gold_cases: usize,
    geo_false_fill: usize,
    geo_unique_cases: usize,
    geo_unique_accuracy: f64,
    geo_asked_cases: usize,
    geo_asked_accuracy: f64,
    category_calibration: Vec<CalibrationBin>,
    subcategory_calibration: Vec<CalibrationBin>,
    category_thresholds: Vec<ThresholdPoint>,
    subcategory_thresholds: Vec<ThresholdPoint>,
}

fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|left, right| left.total_cmp(right));
    let index = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[index]
}

fn calibration_bins(records: &[(f64, bool)]) -> Vec<CalibrationBin> {
    let edges = [0.0, 0.5, 0.6, 0.7, 0.8, 0.9, 0.95, 0.98, 1.0];
    let mut bins = Vec::new();
    for window in edges.windows(2) {
        let low = window[0];
        let high = window[1];
        let bucket = records
            .iter()
            .filter(|(confidence, _)| {
                *confidence >= low && (*confidence < high || (high == 1.0 && *confidence <= 1.0))
            })
            .collect::<Vec<_>>();
        if bucket.is_empty() {
            continue;
        }
        bins.push(CalibrationBin {
            low,
            high,
            count: bucket.len(),
            mean_confidence: bucket.iter().map(|(confidence, _)| confidence).sum::<f64>()
                / bucket.len() as f64,
            accuracy: bucket.iter().filter(|(_, correct)| *correct).count() as f64
                / bucket.len() as f64,
        });
    }
    bins
}

fn ece(bins: &[CalibrationBin], total: usize) -> f64 {
    if total == 0 {
        return 0.0;
    }
    bins.iter()
        .map(|bin| bin.count as f64 / total as f64 * (bin.mean_confidence - bin.accuracy).abs())
        .sum()
}

fn threshold_points(records: &[(f64, bool)]) -> Vec<ThresholdPoint> {
    let total = records.len();
    let mut points = Vec::new();
    for step in 50..=99 {
        let threshold = step as f64 / 100.0;
        let accepted = records
            .iter()
            .filter(|(confidence, _)| *confidence >= threshold)
            .collect::<Vec<_>>();
        let correct = accepted.iter().filter(|(_, correct)| *correct).count();
        let coverage = if total == 0 {
            0.0
        } else {
            accepted.len() as f64 / total as f64
        };
        let precision = if accepted.is_empty() {
            0.0
        } else {
            correct as f64 / accepted.len() as f64
        };
        let expected_accuracy_with_escalation = if total == 0 {
            0.0
        } else {
            (correct + (total - accepted.len())) as f64 / total as f64
        };
        points.push(ThresholdPoint {
            threshold,
            accepted: accepted.len(),
            correct,
            coverage,
            precision,
            expected_accuracy_with_escalation,
        });
    }
    points
}

fn summarize(
    config: &TuneConfig,
    run: usize,
    records: &[CaseRecord],
    usage: &Usage,
    wall_ms: f64,
) -> Summary {
    let labeled = records
        .iter()
        .filter(|record| record.label_case)
        .collect::<Vec<_>>();
    let all_category_pairs = labeled
        .iter()
        .map(|record| {
            (
                if record.category.is_some() {
                    record.category_confidence
                } else {
                    0.0
                },
                record.category_correct,
            )
        })
        .collect::<Vec<_>>();
    let subcategory_cases = labeled
        .iter()
        .filter(|record| record.gold_subcategory.is_some())
        .collect::<Vec<_>>();
    let all_subcategory_pairs = subcategory_cases
        .iter()
        .map(|record| {
            (
                if record.subcategory.is_some() {
                    record.subcategory_confidence
                } else {
                    0.0
                },
                record.subcategory_correct,
            )
        })
        .collect::<Vec<_>>();
    let category_bins = calibration_bins(&all_category_pairs);
    let subcategory_bins = calibration_bins(&all_subcategory_pairs);
    let category_correct = labeled
        .iter()
        .filter(|record| record.category_correct)
        .count();
    let category_predicted = labeled
        .iter()
        .filter(|record| record.category.is_some())
        .count();
    let category_confidence_correct = labeled
        .iter()
        .filter(|record| record.category_correct)
        .map(|record| record.category_confidence)
        .collect::<Vec<_>>();
    let category_confidence_wrong = labeled
        .iter()
        .filter(|record| !record.category_correct)
        .map(|record| record.category_confidence)
        .collect::<Vec<_>>();
    let subcategory_correct = subcategory_cases
        .iter()
        .filter(|record| record.subcategory_correct)
        .count();
    let subcategory_predicted = subcategory_cases
        .iter()
        .filter(|record| record.subcategory.is_some())
        .count();
    let subcategory_when_category_correct = subcategory_cases
        .iter()
        .filter(|record| record.category_correct)
        .collect::<Vec<_>>();
    let subcategory_when_category_correct_ok = subcategory_when_category_correct
        .iter()
        .filter(|record| record.subcategory_correct)
        .count();
    let generic_cases = labeled.iter().filter(|record| record.generic).count();
    let generic_category_cases = labeled
        .iter()
        .filter(|record| generic_category(record.category.as_deref()))
        .count();
    let generic_subcategory_cases = labeled
        .iter()
        .filter(|record| generic_subcategory(record.subcategory.as_deref()))
        .count();
    let geo_comune_cases = labeled
        .iter()
        .filter(|record| record.gold_comune.is_some())
        .collect::<Vec<_>>();
    let geo_comune_predicted = geo_comune_cases
        .iter()
        .filter(|record| record.comune.is_some())
        .count();
    let geo_comune_correct = geo_comune_cases
        .iter()
        .filter(|record| record.comune_correct)
        .count();
    let geo_provincia_cases = labeled
        .iter()
        .filter(|record| record.gold_provincia.is_some())
        .collect::<Vec<_>>();
    let geo_provincia_predicted = geo_provincia_cases
        .iter()
        .filter(|record| record.provincia.is_some())
        .count();
    let geo_provincia_correct = geo_provincia_cases
        .iter()
        .filter(|record| record.provincia_correct)
        .count();
    let geo_regione_cases = labeled
        .iter()
        .filter(|record| record.gold_regione.is_some())
        .collect::<Vec<_>>();
    let geo_regione_predicted = geo_regione_cases
        .iter()
        .filter(|record| record.regione.is_some())
        .count();
    let geo_regione_correct = geo_regione_cases
        .iter()
        .filter(|record| record.regione_correct)
        .count();
    let geo_no_gold_cases = labeled
        .iter()
        .filter(|record| record.gold_comune.is_none())
        .collect::<Vec<_>>();
    let geo_false_fill = geo_no_gold_cases
        .iter()
        .filter(|record| record.comune.is_some())
        .count();
    let geo_unique_cases = geo_comune_cases
        .iter()
        .filter(|record| record.geo_unique)
        .collect::<Vec<_>>();
    let geo_unique_correct = geo_unique_cases
        .iter()
        .filter(|record| record.comune_correct)
        .count();
    let geo_asked_cases = geo_comune_cases
        .iter()
        .filter(|record| record.geo_asked)
        .collect::<Vec<_>>();
    let geo_asked_correct = geo_asked_cases
        .iter()
        .filter(|record| record.comune_correct)
        .count();
    let rtts = usage.rtts.clone();
    let mean_rtt = if rtts.is_empty() {
        0.0
    } else {
        rtts.iter().sum::<f64>() / rtts.len() as f64
    };
    let category_mean_confidence = if labeled.is_empty() {
        0.0
    } else {
        labeled
            .iter()
            .map(|record| record.category_confidence)
            .sum::<f64>()
            / labeled.len() as f64
    };
    let subcategory_mean_confidence = if subcategory_cases.is_empty() {
        0.0
    } else {
        subcategory_cases
            .iter()
            .map(|record| record.subcategory_confidence)
            .sum::<f64>()
            / subcategory_cases.len() as f64
    };
    Summary {
        config: config.name.clone(),
        run,
        batch: config.batch,
        concurrency: config.concurrency,
        profile: match config.profile {
            FieldProfile::Slim => "slim".to_owned(),
            FieldProfile::Full => "full".to_owned(),
        },
        prompt: match config.prompt {
            PromptStyle::Labels => "labels".to_owned(),
            PromptStyle::Subcategories => "subs".to_owned(),
        },
        subs: match config.subs {
            SubMode::Off => "off".to_owned(),
            SubMode::HighValue => "hv".to_owned(),
            SubMode::All => "all".to_owned(),
        },
        order: match config.order {
            Order::Corpus => "corpus".to_owned(),
            Order::Shuffle => "shuffle".to_owned(),
            Order::WindowShuffle => "window".to_owned(),
        },
        include_kind: config.include_kind,
        isolate: config.isolate,
        rules: config.rules,
        subrule: config.subrule,
        geo_hint: config.geo_hint,
        details: config.details,
        fewshot: config.fewshot,
        labeled_cases: labeled.len(),
        subcategory_cases: subcategory_cases.len(),
        wall_ms,
        contacts_per_second: if wall_ms <= 0.0 {
            0.0
        } else {
            records.len() as f64 / (wall_ms / 1000.0)
        },
        requests_per_minute: if wall_ms <= 0.0 {
            0.0
        } else {
            usage.calls as f64 * 60_000.0 / wall_ms
        },
        tokens_per_minute: if wall_ms <= 0.0 {
            0.0
        } else {
            (usage.input_tokens + usage.output_tokens) as f64 * 60_000.0 / wall_ms
        },
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        calls: usage.calls,
        tokens_per_case: if records.is_empty() {
            0.0
        } else {
            (usage.input_tokens + usage.output_tokens) as f64 / records.len() as f64
        },
        rtt_mean_ms: mean_rtt,
        rtt_p50_ms: percentile(&rtts, 0.50),
        rtt_p95_ms: percentile(&rtts, 0.95),
        category_accuracy: if labeled.is_empty() {
            0.0
        } else {
            category_correct as f64 / labeled.len() as f64
        },
        category_coverage: if labeled.is_empty() {
            0.0
        } else {
            category_predicted as f64 / labeled.len() as f64
        },
        category_precision: if category_predicted == 0 {
            0.0
        } else {
            category_correct as f64 / category_predicted as f64
        },
        category_mean_confidence,
        category_confidence_correct: if category_confidence_correct.is_empty() {
            0.0
        } else {
            category_confidence_correct.iter().sum::<f64>()
                / category_confidence_correct.len() as f64
        },
        category_confidence_wrong: if category_confidence_wrong.is_empty() {
            0.0
        } else {
            category_confidence_wrong.iter().sum::<f64>() / category_confidence_wrong.len() as f64
        },
        category_ece: ece(&category_bins, labeled.len()),
        category_brier: if labeled.is_empty() {
            0.0
        } else {
            all_category_pairs
                .iter()
                .map(|(confidence, correct)| {
                    let target = if *correct { 1.0 } else { 0.0 };
                    (confidence - target).powi(2)
                })
                .sum::<f64>()
                / labeled.len() as f64
        },
        generic_rate: if labeled.is_empty() {
            0.0
        } else {
            generic_cases as f64 / labeled.len() as f64
        },
        generic_category_rate: if labeled.is_empty() {
            0.0
        } else {
            generic_category_cases as f64 / labeled.len() as f64
        },
        generic_subcategory_rate: if labeled.is_empty() {
            0.0
        } else {
            generic_subcategory_cases as f64 / labeled.len() as f64
        },
        subcategory_asked: subcategory_cases
            .iter()
            .filter(|record| record.asked_subcategory)
            .count(),
        subcategory_coverage: if subcategory_cases.is_empty() {
            0.0
        } else {
            subcategory_predicted as f64 / subcategory_cases.len() as f64
        },
        subcategory_accuracy: if subcategory_cases.is_empty() {
            0.0
        } else {
            subcategory_correct as f64 / subcategory_cases.len() as f64
        },
        subcategory_precision: if subcategory_predicted == 0 {
            0.0
        } else {
            subcategory_correct as f64 / subcategory_predicted as f64
        },
        subcategory_accuracy_when_category_correct: if subcategory_when_category_correct.is_empty()
        {
            0.0
        } else {
            subcategory_when_category_correct_ok as f64
                / subcategory_when_category_correct.len() as f64
        },
        subcategory_mean_confidence,
        geo_comune_cases: geo_comune_cases.len(),
        geo_comune_coverage: if geo_comune_cases.is_empty() {
            0.0
        } else {
            geo_comune_predicted as f64 / geo_comune_cases.len() as f64
        },
        geo_comune_precision: if geo_comune_predicted == 0 {
            0.0
        } else {
            geo_comune_correct as f64 / geo_comune_predicted as f64
        },
        geo_comune_accuracy: if geo_comune_cases.is_empty() {
            0.0
        } else {
            geo_comune_correct as f64 / geo_comune_cases.len() as f64
        },
        geo_provincia_cases: geo_provincia_cases.len(),
        geo_provincia_coverage: if geo_provincia_cases.is_empty() {
            0.0
        } else {
            geo_provincia_predicted as f64 / geo_provincia_cases.len() as f64
        },
        geo_provincia_precision: if geo_provincia_predicted == 0 {
            0.0
        } else {
            geo_provincia_correct as f64 / geo_provincia_predicted as f64
        },
        geo_provincia_accuracy: if geo_provincia_cases.is_empty() {
            0.0
        } else {
            geo_provincia_correct as f64 / geo_provincia_cases.len() as f64
        },
        geo_regione_cases: geo_regione_cases.len(),
        geo_regione_coverage: if geo_regione_cases.is_empty() {
            0.0
        } else {
            geo_regione_predicted as f64 / geo_regione_cases.len() as f64
        },
        geo_regione_precision: if geo_regione_predicted == 0 {
            0.0
        } else {
            geo_regione_correct as f64 / geo_regione_predicted as f64
        },
        geo_regione_accuracy: if geo_regione_cases.is_empty() {
            0.0
        } else {
            geo_regione_correct as f64 / geo_regione_cases.len() as f64
        },
        geo_no_gold_cases: geo_no_gold_cases.len(),
        geo_false_fill,
        geo_unique_cases: geo_unique_cases.len(),
        geo_unique_accuracy: if geo_unique_cases.is_empty() {
            0.0
        } else {
            geo_unique_correct as f64 / geo_unique_cases.len() as f64
        },
        geo_asked_cases: geo_asked_cases.len(),
        geo_asked_accuracy: if geo_asked_cases.is_empty() {
            0.0
        } else {
            geo_asked_correct as f64 / geo_asked_cases.len() as f64
        },
        category_calibration: category_bins,
        subcategory_calibration: subcategory_bins,
        category_thresholds: threshold_points(&all_category_pairs),
        subcategory_thresholds: threshold_points(&all_subcategory_pairs),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_config(
    config: &TuneConfig,
    items: &[TuneItem],
    taxonomy: &[(String, Vec<String>)],
    display_names: &HashMap<(String, Option<String>, String), String>,
    geo: &HashMap<String, (Option<String>, Option<String>)>,
    subq: &SubqClient,
    run: usize,
    output_dir: &Path,
) {
    let order = match config.order {
        Order::Corpus => (0..items.len()).collect::<Vec<_>>(),
        Order::Shuffle => shuffled(items, 0x9e37_79b9_7f4a_7c15 ^ run as u64),
        Order::WindowShuffle => {
            let mut indices = (0..items.len()).collect::<Vec<_>>();
            for window in indices.chunks_mut(32) {
                let seed = window.iter().fold(0xcbf2_9ce4_8422_2325_u64, |acc, index| {
                    items[*index].item.id.bytes().fold(acc, |acc, byte| {
                        (acc ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
                    })
                });
                let mut state = seed | 1;
                for index in (1..window.len()).rev() {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    let swap = (state as usize) % (index + 1);
                    window.swap(index, swap);
                }
            }
            indices
        }
    };
    let chunks = order
        .chunks(config.batch)
        .map(|indices| {
            indices
                .iter()
                .map(|index| items[*index].clone())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();

    let started = Instant::now();
    let outcomes = stream::iter(chunks.into_iter().map(|chunk| {
        let subq = subq.clone();
        let taxonomy = taxonomy.to_vec();
        let display_names = display_names.clone();
        let config = config.clone();
        async move { run_chunk(subq, chunk, taxonomy, display_names, config).await }
    }))
    .buffer_unordered(config.concurrency)
    .collect::<Vec<_>>()
    .await;
    let wall_ms = started.elapsed().as_secs_f64() * 1_000.0;

    let mut usage = Usage::default();
    let mut records = Vec::new();
    for (judged, chunk_usage) in outcomes {
        usage.merge(&chunk_usage);
        for judged in judged {
            let category_correct = judged.category.as_deref() == Some(&judged.item.gold_category);
            let subcategory_correct = match (&judged.subcategory, &judged.item.gold_subcategory) {
                (Some(predicted), Some(gold)) => predicted == gold,
                (None, None) => true,
                _ => false,
            };
            let comune = judged.comune.clone();
            let (derived_provincia, derived_regione) = comune
                .as_ref()
                .and_then(|city| {
                    geo.get(&format!(
                        "{}:{}",
                        judged.item.item.country,
                        crate::gazetteer::norm(city)
                    ))
                })
                .cloned()
                .unwrap_or((None, None));
            let provincia = judged.provincia.clone().or(derived_provincia);
            let regione = judged.regione.clone().or(derived_regione);
            records.push(CaseRecord {
                config: config.name.clone(),
                run,
                case_id: judged.item.item.id.clone(),
                batch_size: config.batch,
                tag: judged.item.tag.clone(),
                gold_category: judged.item.gold_category.clone(),
                gold_subcategory: judged.item.gold_subcategory.clone(),
                gold_comune: judged.item.gold_comune.clone(),
                gold_provincia: judged.item.gold_provincia.clone(),
                gold_regione: judged.item.gold_regione.clone(),
                label_case: judged.item.label_case,
                category: judged.category.clone(),
                category_confidence: judged.category_confidence,
                category_correct,
                subcategory: judged.subcategory.clone(),
                subcategory_confidence: judged.subcategory_confidence,
                subcategory_correct,
                category_correct_for_subcategory: category_correct,
                asked_subcategory: judged.asked_subcategory,
                high_value: judged.item.high_value,
                comune_correct: same_place(comune.as_deref(), judged.item.gold_comune.as_deref()),
                provincia_correct: same_place(
                    provincia.as_deref(),
                    judged.item.gold_provincia.as_deref(),
                ),
                regione_correct: same_place(
                    regione.as_deref(),
                    judged.item.gold_regione.as_deref(),
                ),
                comune,
                provincia,
                regione,
                geo_asked: judged.geo_asked,
                geo_unique: judged.geo_unique,
                generic: generic_category(judged.category.as_deref())
                    || generic_subcategory(judged.subcategory.as_deref()),
            });
        }
    }
    records.sort_by(|left, right| left.case_id.cmp(&right.case_id));

    let file = output_dir.join(format!("{}-run{run}.jsonl", config.name));
    let lines = records
        .iter()
        .map(|record| serde_json::to_string(record).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(file, format!("{lines}\n")).expect("write case records");

    let summary = summarize(config, run, &records, &usage, wall_ms);
    let summary_line = serde_json::to_string(&summary).expect("summary json");
    let summary_file = output_dir.join("summary.jsonl");
    let mut existing = std::fs::read_to_string(&summary_file).unwrap_or_default();
    existing.push_str(&summary_line);
    existing.push('\n');
    std::fs::write(summary_file, existing).expect("append summary");
    println!(
        "[summary] {} run={} wall_ms={:.0} contacts/s={:.1} rpm={:.0} tpm={:.0} cat={:.1}% cov={:.1}% prec={:.1}% sub={:.1}% subcov={:.1}% generic={:.1}% tokens/case={:.0} geo={:.1}%/{:.1}% geocov={:.1}% geouniq={:.1}% geoasked={:.1}% ece={:.3}",
        config.name,
        run,
        summary.wall_ms,
        summary.contacts_per_second,
        summary.requests_per_minute,
        summary.tokens_per_minute,
        summary.category_accuracy * 100.0,
        summary.category_coverage * 100.0,
        summary.category_precision * 100.0,
        summary.subcategory_accuracy * 100.0,
        summary.subcategory_coverage * 100.0,
        summary.generic_rate * 100.0,
        summary.tokens_per_case,
        summary.geo_comune_accuracy * 100.0,
        summary.geo_comune_precision * 100.0,
        summary.geo_comune_coverage * 100.0,
        summary.geo_unique_accuracy * 100.0,
        summary.geo_asked_accuracy * 100.0,
        summary.category_ece,
    );
    let geo_mismatches = records
        .iter()
        .filter(|record| {
            record.label_case && record.gold_comune.is_some() && !record.comune_correct
        })
        .take(12)
        .map(|record| {
            format!(
                "{} gold={:?} pred={:?} prov={:?} asked={} unique={}",
                record.case_id,
                record.gold_comune,
                record.comune,
                record.provincia,
                record.geo_asked,
                record.geo_unique
            )
        })
        .collect::<Vec<_>>();
    for mismatch in geo_mismatches {
        println!("[geo-mismatch] {} {mismatch}", config.name);
    }
    let mismatches = records
        .iter()
        .filter(|record| record.label_case && !record.category_correct)
        .take(12)
        .map(|record| {
            format!(
                "{} gold={} pred={:?} conf={:.3}",
                record.case_id, record.gold_category, record.category, record.category_confidence
            )
        })
        .collect::<Vec<_>>();
    for mismatch in mismatches {
        println!("[mismatch] {} {mismatch}", config.name);
    }
}

#[tokio::test]
#[ignore = "live SubQ Snap tuning benchmark; needs SUBQ_API_KEY. Run: bun run test:snap-tuning"]
async fn snap_tuning_live_benchmark() {
    let api_key = resolve_api_key(None).expect("SUBQ_API_KEY must be set");
    let configs = configs_from_env();
    let runs = std::env::var("SNAP_TUNE_RUNS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let limit = std::env::var("SNAP_TUNE_LIMIT")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(usize::MAX);
    let model = std::env::var("SNAP_TUNE_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.to_owned());
    let concurrency_override = std::env::var("SNAP_TUNE_CONCURRENCY")
        .ok()
        .and_then(|value| value.parse::<usize>().ok());
    let output_dir = std::env::var("SNAP_TUNE_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/snap-tuning"));
    std::fs::create_dir_all(&output_dir).expect("create output dir");

    let corpus = match std::env::var("SNAP_TUNE_CORPUS").as_deref() {
        Ok("reviewed") => reviewed_corpus(),
        _ => extended_corpus(),
    };
    let cases = &corpus[..limit.min(corpus.len())];
    let geo = gold_geo_map();
    let items = build_items(cases, std::env::var("SNAP_TUNE_NOISE_GEO").is_ok(), &geo);
    let (taxonomy, display_names) =
        taxonomy_fixture(std::env::var("SNAP_TUNE_LEGACY_TAXONOMY").is_ok());

    for config in &configs {
        let mut effective = config.clone();
        if let Some(concurrency) = concurrency_override {
            effective.concurrency = concurrency.max(1);
        }
        let subq = SubqClient::new(api_key.clone(), model.clone(), Duration::from_secs(120));
        subq.ensure_warm().await;
        for run in 0..runs {
            run_config(
                &effective,
                &items,
                &taxonomy,
                &display_names,
                &geo,
                &subq,
                run,
                &output_dir,
            )
            .await;
        }
    }
}
