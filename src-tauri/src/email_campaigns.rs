use crate::ai_opencode::OpenCodeProvider;
use crate::ai_provider::{
    InferenceRequest, ProviderError, ProviderErrorKind, complete_with_retry_detailed,
};
use crate::email_documents::decode_entities;
use crate::email_recipients::{RecipientCounts, RecipientList};
use crate::{FieldFilter, ListFilters, open_db};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

pub(crate) mod delivery;

pub(crate) const KEY_SETTING: &str = "nightmail_api_key";
const SENDER_SETTING: &str = "nightmail_sender";
const DEFAULT_BASE_URL: &str = "https://nightmail.dev";
const USER_AGENT: &str = concat!("database-contatti/", env!("CARGO_PKG_VERSION"));
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_ATTEMPTS: u32 = 4;
const IMPORT_CHUNK_ROWS: usize = 20_000;
const SAMPLE_SIZE: usize = 5;
const SYNC_PAGE_LIMIT: usize = 100;
const CONSENT_EVIDENCE: &str = "Indirizzi email istituzionali pubblicati dagli enti stessi su fonti pubbliche (siti ufficiali e registri della pubblica amministrazione), usati per comunicazioni professionali pertinenti alla loro attività.";
const UPLOAD_EVIDENCE: &str = "Elenco di destinatari caricato dal mittente, che ha confermato di poter scrivere a questi indirizzi.";
const PERSONAL_EVIDENCE: &str = "Contatti personali presenti nella rubrica del mittente, che li ha scelti come destinatari e ha confermato di poter scrivere loro.";
const LEGACY_UNSUBSCRIBE_NOTE: &str = "Se preferisce non ricevere più nostre comunicazioni, può usare il link «Unsubscribe» qui sotto.";
pub(crate) const MACROAREAS: [&str; 4] = ["Nord", "Centro", "Sud", "Isole"];
const CONTACT_KINDS: [&str; 3] = ["istituzionale", "personale", "non_determinato"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Selection {
    pub(crate) include: Vec<String>,
    pub(crate) exclude: Vec<String>,
}

impl Selection {
    fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }

    fn to_filter(&self) -> FieldFilter {
        FieldFilter {
            include: self.include.clone(),
            exclude: self.exclude.clone(),
        }
    }

    fn include_filter(&self) -> FieldFilter {
        FieldFilter {
            include: self.include.clone(),
            exclude: Vec::new(),
        }
    }

    fn exclude_filter(&self) -> FieldFilter {
        FieldFilter {
            include: Vec::new(),
            exclude: self.exclude.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AudienceGroup {
    pub(crate) category: Selection,
    pub(crate) subcategory: Selection,
    pub(crate) contact_kind: Selection,
    pub(crate) macroarea: Selection,
    pub(crate) regione: Selection,
    pub(crate) include_unknown_area: bool,
    pub(crate) exclude_unknown_area: bool,
}

impl AudienceGroup {
    fn has_filters(&self) -> bool {
        !self.category.is_empty()
            || !self.subcategory.is_empty()
            || !self.contact_kind.is_empty()
            || !self.macroarea.is_empty()
            || !self.regione.is_empty()
            || self.exclude_unknown_area
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct CampaignAudience {
    pub(crate) groups: Vec<AudienceGroup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) list: Option<RecipientList>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) combine: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) include_pec: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) include_recent: bool,
}

impl CampaignAudience {
    fn uses_database(&self) -> bool {
        self.list.is_none() || self.combine && self.groups.iter().any(AudienceGroup::has_filters)
    }

    fn chosen(&self) -> (Option<&RecipientList>, Vec<&AudienceGroup>) {
        let groups = self
            .groups
            .iter()
            .filter(|group| self.uses_database() && group.has_filters())
            .collect();
        (self.list.as_ref(), groups)
    }
}

pub(crate) fn model_timeout(effort: Option<&str>) -> Duration {
    Duration::from_secs(match effort.map(str::trim) {
        Some("max") => 1_200,
        Some("xhigh") => 900,
        Some("high") => 600,
        _ => 300,
    })
}

fn ai_error(error: ProviderError, effort: Option<&str>) -> String {
    if error.kind != ProviderErrorKind::Timeout {
        return error.message;
    }
    let minutes = model_timeout(effort).as_secs() / 60;
    match effort.map(str::trim).filter(|effort| !effort.is_empty()) {
        Some(effort) => format!(
            "L'IA non ha finito in {minutes} minuti con sforzo «{effort}». Scegline uno più basso in Impostazioni e riprova."
        ),
        None => format!(
            "L'IA non ha finito in {minutes} minuti. Riprova o scegli un altro modello in Impostazioni."
        ),
    }
}

const UNKNOWN_AREA: &str =
    "(coalesce(contacts.macroarea,'')='' AND coalesce(contacts.regione,'')='')";

const DELIVERABLE_CONTACTS: &str = "contacts.is_exportable=1 AND \
    contacts.classification_state NOT IN ('conflicting','taxonomy_gap') AND \
    contacts.is_disposable=0 AND contacts.is_placeholder=0 AND contacts.is_typo_suspected=0";

pub(crate) const RECENT_DAYS: i64 = 30;
static PUSHED_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

pub(crate) fn ensure_send_log(db: &Connection) -> Result<(), String> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS email_campaign_sends (
            campaign_id TEXT NOT NULL,
            email TEXT NOT NULL,
            attached_at TEXT NOT NULL,
            launched_at TEXT,
            PRIMARY KEY (campaign_id, email)
         );
         CREATE INDEX IF NOT EXISTS idx_email_campaign_sends_email
             ON email_campaign_sends(email, launched_at);",
    )
    .map_err(|error| error.to_string())
}

pub(crate) fn audience_where(audience: &CampaignAudience) -> (String, Vec<String>) {
    let (mut sql, values) = audience_where_all(audience);
    if audience.include_recent {
        return (sql, values);
    }
    sql.push_str(&format!(
        " AND lower(contacts.email) NOT IN (SELECT email FROM email_campaign_sends \
         WHERE launched_at IS NOT NULL AND launched_at >= datetime('now','-{RECENT_DAYS} days'))"
    ));
    (sql, values)
}

fn filter_extra(filters: &ListFilters) -> (String, Vec<String>) {
    let (sql, values) = crate::contacts::filter_where(filters);
    let rest = sql
        .strip_prefix("WHERE contacts.is_exportable=1")
        .unwrap_or(&sql)
        .trim();
    let rest = rest.strip_prefix("AND ").unwrap_or(rest).trim();
    (rest.to_owned(), values)
}

fn audience_group_condition(group: &AudienceGroup) -> (String, Vec<String>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<String> = Vec::new();
    let (category_sql, category_values) = filter_extra(&ListFilters {
        category: group.category.to_filter(),
        subcategory: group.subcategory.to_filter(),
        contact_kind: group.contact_kind.to_filter(),
        ..ListFilters::default()
    });
    if !category_sql.is_empty() {
        clauses.push(format!("({category_sql})"));
        values.extend(category_values);
    }
    let (include_sql, include_values) = filter_extra(&ListFilters {
        macroarea: group.macroarea.include_filter(),
        regione: group.regione.include_filter(),
        ..ListFilters::default()
    });
    let (exclude_sql, exclude_values) = filter_extra(&ListFilters {
        macroarea: group.macroarea.exclude_filter(),
        regione: group.regione.exclude_filter(),
        ..ListFilters::default()
    });
    if !include_sql.is_empty() {
        if group.include_unknown_area && !group.exclude_unknown_area {
            clauses.push(format!("(({include_sql}) OR {UNKNOWN_AREA})"));
        } else {
            clauses.push(format!("({include_sql})"));
        }
        values.extend(include_values);
    }
    if !exclude_sql.is_empty() {
        clauses.push(format!("({exclude_sql})"));
        values.extend(exclude_values);
    }
    if group.exclude_unknown_area {
        clauses.push(format!("NOT {UNKNOWN_AREA}"));
    }
    if clauses.is_empty() {
        ("1=1".to_owned(), values)
    } else {
        (clauses.join(" AND "), values)
    }
}

fn audience_where_all(audience: &CampaignAudience) -> (String, Vec<String>) {
    let groups: Vec<&AudienceGroup> = audience
        .groups
        .iter()
        .filter(|group| group.has_filters())
        .collect();
    let mut values: Vec<String> = Vec::new();
    let mut sql = format!("WHERE {DELIVERABLE_CONTACTS}");
    if !audience.include_pec {
        sql.push_str(" AND contacts.is_pec=0");
    }
    if !groups.is_empty() {
        let mut conditions: Vec<String> = Vec::new();
        for group in groups {
            let (condition, mut group_values) = audience_group_condition(group);
            conditions.push(format!("({condition})"));
            values.append(&mut group_values);
        }
        sql.push_str(&format!(" AND ({})", conditions.join(" OR ")));
    }
    (sql, values)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AreaCount {
    name: String,
    count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AudiencePreview {
    total: usize,
    by_area: Vec<AreaCount>,
    sample: Vec<String>,
    recently_mailed: usize,
    personal: usize,
    pec: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    list: Option<RecipientCounts>,
}

fn database_recent(db: &Connection, audience: &CampaignAudience) -> Result<usize, String> {
    if !audience.uses_database() {
        return Ok(0);
    }
    let with = |include_recent| {
        let audience = CampaignAudience {
            include_recent,
            ..audience.clone()
        };
        count_audience(db, &audience, "")
    };
    Ok(with(true)?.saturating_sub(with(false)?))
}

fn database_pec(db: &Connection, audience: &CampaignAudience) -> Result<usize, String> {
    if !audience.uses_database() {
        return Ok(0);
    }
    let with = |include_pec| {
        let audience = CampaignAudience {
            include_pec,
            ..audience.clone()
        };
        count_audience(db, &audience, "")
    };
    Ok(with(true)?.saturating_sub(with(false)?))
}

fn count_audience(
    db: &Connection,
    audience: &CampaignAudience,
    extra: &str,
) -> Result<usize, String> {
    let (where_sql, values) = audience_where(audience);
    db.query_row(
        &format!("SELECT COUNT(DISTINCT lower(contacts.email)) FROM contacts {where_sql}{extra}"),
        rusqlite::params_from_iter(values.iter()),
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count.max(0) as usize)
    .map_err(|error| error.to_string())
}

pub(crate) fn preview_audience(
    db: &Connection,
    audience: &CampaignAudience,
) -> Result<AudiencePreview, String> {
    ensure_send_log(db)?;
    if let Some(list) = &audience.list {
        let (mut emails, database) = audience_sources(db, audience)?;
        let personal = personal_among(db, &database)?.len();
        emails.extend(database);
        let counts = crate::email_recipients::recipient_counts(db, list, audience.include_pec)?;
        return Ok(AudiencePreview {
            total: emails.len(),
            by_area: Vec::new(),
            sample: emails.into_iter().take(SAMPLE_SIZE).collect(),
            recently_mailed: counts.recent + database_recent(db, audience)?,
            personal,
            pec: counts.pec + database_pec(db, audience)?,
            list: Some(counts),
        });
    }
    let total = count_audience(db, audience, "")?;
    let personal = count_audience(db, audience, " AND contacts.contact_kind='personale'")?;
    let recently_mailed = database_recent(db, audience)?;
    let (where_sql, values) = audience_where(audience);
    let mut statement = db
        .prepare(&format!(
            "SELECT coalesce(nullif(contacts.macroarea,''),'Zona sconosciuta'), \
             COUNT(DISTINCT lower(contacts.email)) FROM contacts {where_sql} GROUP BY 1 ORDER BY 2 DESC"
        ))
        .map_err(|error| error.to_string())?;
    let by_area = statement
        .query_map(rusqlite::params_from_iter(values.iter()), |row| {
            Ok(AreaCount {
                name: row.get(0)?,
                count: row.get::<_, i64>(1)?.max(0) as usize,
            })
        })
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    let mut statement = db
        .prepare(&format!(
            "SELECT DISTINCT lower(contacts.email) FROM contacts {where_sql} ORDER BY random() LIMIT {SAMPLE_SIZE}"
        ))
        .map_err(|error| error.to_string())?;
    let sample = statement
        .query_map(rusqlite::params_from_iter(values.iter()), |row| row.get(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<String>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(AudiencePreview {
        total,
        by_area,
        sample,
        recently_mailed,
        personal,
        pec: database_pec(db, audience)?,
        list: None,
    })
}

#[cfg(test)]
pub(crate) fn audience_emails(
    db: &Connection,
    audience: &CampaignAudience,
) -> Result<Vec<String>, String> {
    let (mut uploaded, database) = audience_sources(db, audience)?;
    uploaded.extend(database);
    Ok(uploaded)
}

fn audience_sources(
    db: &Connection,
    audience: &CampaignAudience,
) -> Result<(Vec<String>, Vec<String>), String> {
    let uploaded = match &audience.list {
        Some(list) => {
            let list = RecipientList {
                skip_recent: list.skip_recent && !audience.include_recent,
                ..list.clone()
            };
            crate::email_recipients::recipient_emails(db, &list, audience.include_pec)?
        }
        None => Vec::new(),
    };
    if !audience.uses_database() {
        return Ok((uploaded, Vec::new()));
    }
    let known: std::collections::HashSet<&str> = uploaded.iter().map(String::as_str).collect();
    let database = database_emails(db, audience)?
        .into_iter()
        .filter(|email| !known.contains(email.as_str()))
        .collect();
    Ok((uploaded, database))
}

fn personal_among(
    db: &Connection,
    emails: &[String],
) -> Result<std::collections::HashSet<String>, String> {
    if emails.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    let wanted: std::collections::HashSet<&str> = emails.iter().map(String::as_str).collect();
    let mut statement = db
        .prepare("SELECT lower(email) FROM contacts WHERE contact_kind='personale'")
        .map_err(|error| error.to_string())?;
    let personal = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(personal
        .into_iter()
        .filter(|email| wanted.contains(email.as_str()))
        .collect())
}

fn database_emails(db: &Connection, audience: &CampaignAudience) -> Result<Vec<String>, String> {
    ensure_send_log(db)?;
    let (where_sql, values) = audience_where(audience);
    let mut statement = db
        .prepare(&format!(
            "SELECT lower(contacts.email) FROM contacts {where_sql} \
             GROUP BY lower(contacts.email) \
             ORDER BY max(coalesce(contacts.quality_score,0)) DESC, \
             max(coalesce(contacts.independent_source_count,0)) DESC, \
             max(coalesce(contacts.last_confirmed_at,'')) DESC, 1"
        ))
        .map_err(|error| error.to_string())?;
    statement
        .query_map(rusqlite::params_from_iter(values.iter()), |row| row.get(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<String>, _>>()
        .map_err(|error| error.to_string())
}

pub(crate) fn csv_chunks(emails: &[String], rows: usize) -> Vec<String> {
    emails
        .chunks(rows.max(1))
        .map(|chunk| {
            let mut csv = String::from("email\n");
            for email in chunk {
                csv.push_str(&email.replace(['"', ',', '\n', '\r'], ""));
                csv.push('\n');
            }
            csv
        })
        .collect()
}

pub(crate) fn body_html(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    normalized
        .split("\n\n")
        .map(str::trim)
        .filter(|paragraph| !paragraph.is_empty())
        .map(|paragraph| {
            let lines: Vec<String> = paragraph
                .lines()
                .map(|line| crate::document_layout::escape(line.trim()))
                .collect();
            format!("<p>{}</p>", lines.join("<br>"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn campaign_html(html: &str) -> String {
    safe_styles(&without_note(html)).trim().to_owned()
}

static STYLE_ATTR: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"(?i)\sstyle\s*=\s*("([^"]*)"|'([^']*)')"#).expect("regex")
});

static OPEN_TAG: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)<([a-z][a-z0-9]*)(\s[^>]*)?>").expect("regex")
});

static WRAPPED_BUTTON: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?is)<p\b[^>]*>\s*(<a\s[^>]*data-button[^>]*>.*?</a>)\s*</p>")
        .expect("regex")
});

const INLINE_TAGS: [&str; 9] = ["strong", "em", "u", "s", "b", "i", "code", "sup", "br"];

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

fn px(value: &str) -> Option<f64> {
    let value = value.trim();
    if value == "0" {
        return Some(0.0);
    }
    value.strip_suffix("px")?.trim().parse().ok()
}

fn capped(value: &str, max: f64) -> Option<String> {
    let parts: Vec<String> = value
        .split_whitespace()
        .map(|part| px(part).map(|number| format!("{}px", number.clamp(0.0, max).round())))
        .collect::<Option<_>>()?;
    (!parts.is_empty() && parts.len() <= 4).then(|| parts.join(" "))
}

const NAMED_COLORS: [(&str, &str); 24] = [
    ("black", "#000000"),
    ("white", "#ffffff"),
    ("red", "#ff0000"),
    ("green", "#008000"),
    ("blue", "#0000ff"),
    ("yellow", "#ffff00"),
    ("orange", "#ffa500"),
    ("purple", "#800080"),
    ("gray", "#808080"),
    ("grey", "#808080"),
    ("silver", "#c0c0c0"),
    ("maroon", "#800000"),
    ("navy", "#000080"),
    ("teal", "#008080"),
    ("olive", "#808000"),
    ("gold", "#ffd700"),
    ("brown", "#a52a2a"),
    ("pink", "#ffc0cb"),
    ("darkred", "#8b0000"),
    ("darkblue", "#00008b"),
    ("darkgreen", "#006400"),
    ("lightgray", "#d3d3d3"),
    ("whitesmoke", "#f5f5f5"),
    ("beige", "#f5f5dc"),
];

const BORDER_STYLES: [&str; 9] = [
    "solid", "dashed", "dotted", "double", "none", "groove", "ridge", "inset", "outset",
];

fn css_color(value: &str) -> Option<String> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(digits) = value.strip_prefix('#') {
        if !digits.chars().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        let channels: Option<([u8; 3], f64)> = match digits.len() {
            3 | 4 => {
                let mut parts = Vec::new();
                let mut expanded = String::new();
                for digit in digits.chars() {
                    expanded.push(digit);
                    expanded.push(digit);
                }
                let alpha = if digits.len() == 4 {
                    u8::from_str_radix(&expanded[6..8], 16)
                        .ok()
                        .map(|a| a as f64 / 255.0)?
                } else {
                    1.0
                };
                for index in [0, 2, 4] {
                    parts.push(u8::from_str_radix(&expanded[index..index + 2], 16).ok()?);
                }
                Some(([parts[0], parts[1], parts[2]], alpha))
            }
            6 | 8 => {
                let alpha = if digits.len() == 8 {
                    u8::from_str_radix(&digits[6..8], 16)
                        .ok()
                        .map(|a| a as f64 / 255.0)?
                } else {
                    1.0
                };
                Some((
                    [
                        u8::from_str_radix(&digits[0..2], 16).ok()?,
                        u8::from_str_radix(&digits[2..4], 16).ok()?,
                        u8::from_str_radix(&digits[4..6], 16).ok()?,
                    ],
                    alpha,
                ))
            }
            _ => None,
        };
        let (parts, alpha) = channels?;
        if alpha == 0.0 {
            return None;
        }
        let mut color = String::from("#");
        for part in parts {
            let channel = part as f64;
            let shown = (channel * alpha + 255.0 * (1.0 - alpha)).round() as u8;
            color.push_str(&format!("{shown:02x}"));
        }
        return Some(color);
    }
    if let Some(inner) = value
        .strip_prefix("rgba(")
        .or_else(|| value.strip_prefix("rgb("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let number = |part: &str, scale: f64| match part.strip_suffix('%') {
            Some(percent) => percent
                .parse::<f64>()
                .ok()
                .map(|number| number / 100.0 * scale),
            None => part.parse::<f64>().ok(),
        };
        let parts: Vec<&str> = inner
            .split([',', '/', ' '])
            .filter(|part| !part.is_empty())
            .collect();
        if !(3..=4).contains(&parts.len()) {
            return None;
        }
        let alpha = match parts.get(3) {
            Some(alpha) => number(alpha, 1.0)?.clamp(0.0, 1.0),
            None => 1.0,
        };
        if alpha == 0.0 {
            return None;
        }
        let mut color = String::from("#");
        for part in &parts[..3] {
            let channel = number(part, 255.0)?.clamp(0.0, 255.0);
            let shown = (channel * alpha + 255.0 * (1.0 - alpha)).round() as u8;
            color.push_str(&format!("{shown:02x}"));
        }
        return Some(color);
    }
    NAMED_COLORS
        .iter()
        .find(|(name, _)| *name == value)
        .map(|(_, color)| (*color).to_owned())
}

fn css_tokens(value: &str) -> Vec<String> {
    let mut tokens = vec![String::new()];
    let mut depth = 0_usize;
    for letter in value.chars() {
        match letter {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if letter.is_whitespace() && depth == 0 {
            tokens.push(String::new());
        } else if let Some(token) = tokens.last_mut() {
            token.push(letter);
        }
    }
    tokens.retain(|token| !token.is_empty());
    tokens
}

fn font_length(value: &str, font_size: f64) -> Option<f64> {
    let value = value.trim();
    let number = match value.strip_suffix("em") {
        Some(em) => em.trim().parse::<f64>().ok()? * font_size,
        None => px(value)?,
    };
    number.is_finite().then_some(number)
}

fn line_height(value: &str, font_size: f64) -> Option<String> {
    let ratio = match value.strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f64>().ok()? / 100.0,
        None => match value.parse::<f64>() {
            Ok(ratio) => ratio,
            Err(_) => font_length(value, font_size)? / font_size,
        },
    };
    (ratio.is_finite() && ratio > 0.0)
        .then(|| ((ratio.clamp(1.0, 2.0) * 100.0).round() / 100.0).to_string())
}

fn letter_spacing(value: &str, font_size: f64) -> Option<String> {
    let spacing = (font_length(value, font_size)?.clamp(0.0, 4.0) * 10.0).round() / 10.0;
    (spacing > 0.0).then(|| format!("{spacing}px"))
}

fn dimension(property: &str, value: &str) -> Option<String> {
    if let Some(percent) = value.strip_suffix('%') {
        let percent = percent.trim().parse::<f64>().ok()?.round();
        return (property == "width" && (1.0..=100.0).contains(&percent))
            .then(|| format!("{percent}%"));
    }
    let max = if property == "width" { 600.0 } else { 2_000.0 };
    let size = px(value)?.min(max).round();
    (size >= 1.0).then(|| format!("{size}px"))
}

fn border_parts(value: &str) -> Vec<(&'static str, String)> {
    css_tokens(value)
        .into_iter()
        .filter_map(|token| {
            let lower = token.to_ascii_lowercase();
            let width = match lower.as_str() {
                "thin" => Some(1.0),
                "medium" => Some(2.0),
                "thick" => Some(4.0),
                other => px(other),
            };
            if let Some(width) = width {
                Some(("width", format!("{}px", width.clamp(0.0, 4.0).round())))
            } else if BORDER_STYLES.contains(&lower.as_str()) {
                Some(("style", lower))
            } else {
                css_color(&lower).map(|color| ("color", color))
            }
        })
        .collect()
}

fn safe_declarations(property: &str, value: &str, font_size: f64) -> Vec<(String, String)> {
    let one = |value: Option<String>| {
        value
            .map(|value| vec![(property.to_owned(), value)])
            .unwrap_or_default()
    };
    match property {
        "color" | "background-color" => one(css_color(value)),
        "background" => css_color(value)
            .map(|color| vec![("background-color".to_owned(), color)])
            .unwrap_or_default(),
        "line-height" => one(line_height(value, font_size)),
        "letter-spacing" => one(letter_spacing(value, font_size)),
        "width" | "height" => one(dimension(property, value)),
        "text-decoration" => one(value
            .split_whitespace()
            .find(|token| ["underline", "line-through", "none"].contains(token))
            .map(str::to_owned)),
        "font-weight" => one(match value {
            "bold" | "bolder" => Some("700".to_owned()),
            "normal" | "lighter" => Some("400".to_owned()),
            other => other
                .parse::<u32>()
                .ok()
                .map(|weight| (weight.clamp(400, 700) / 100 * 100).to_string()),
        }),
        "font-size" => one(px(value).map(|size| format!("{}px", size.clamp(12.0, 48.0).round()))),
        "border-radius" => {
            one(capped(value, 24.0)
                .map(|value| value.split(' ').next().unwrap_or_default().to_owned()))
        }
        _ if property.starts_with("padding") => {
            let side = property.strip_prefix("padding-");
            if side.is_some_and(|side| !SIDES.contains(&side)) {
                return Vec::new();
            }
            one(capped(value, 64.0).filter(|value| side.is_none() || !value.contains(' ')))
        }
        _ if property.starts_with("border-") && property.ends_with("-radius") => {
            one(capped(value, 24.0).filter(|value| !value.contains(' ')))
        }
        _ if property.starts_with("border") => {
            let rest = property.strip_prefix("border").unwrap_or_default();
            let (side, part) = match rest.trim_start_matches('-').split_once('-') {
                Some((side, part)) => (Some(side), Some(part)),
                None if rest.is_empty() => (None, None),
                None => {
                    let single = rest.trim_start_matches('-');
                    if SIDES.contains(&single) {
                        (Some(single), None)
                    } else {
                        (None, Some(single))
                    }
                }
            };
            if side.is_some_and(|side| !SIDES.contains(&side)) {
                return Vec::new();
            }
            let prefix = side.map_or("border".to_owned(), |side| format!("border-{side}"));
            match part {
                None => border_parts(value)
                    .into_iter()
                    .map(|(part, value)| (format!("{prefix}-{part}"), value))
                    .collect(),
                Some(part @ ("width" | "style" | "color")) => {
                    let values: Vec<String> = if part == "width" {
                        match capped(value, 4.0) {
                            Some(widths) => widths.split(' ').map(str::to_owned).collect(),
                            None => return Vec::new(),
                        }
                    } else {
                        let values: Option<Vec<String>> = css_tokens(value)
                            .into_iter()
                            .map(|token| match part {
                                "color" => css_color(&token),
                                _ => BORDER_STYLES
                                    .contains(&token.to_ascii_lowercase().as_str())
                                    .then(|| token.to_ascii_lowercase()),
                            })
                            .collect();
                        values
                            .filter(|values| values.len() <= 4)
                            .unwrap_or_default()
                    };
                    match (side, values.len()) {
                        (_, 0) => Vec::new(),
                        (_, 1) => vec![(format!("{prefix}-{part}"), values[0].clone())],
                        (Some(_), _) => vec![(format!("{prefix}-{part}"), values[0].clone())],
                        (None, count) => SIDES
                            .iter()
                            .enumerate()
                            .map(|(index, side)| {
                                let pick = match (count, index) {
                                    (2, 0 | 2) | (3, 0) => 0,
                                    (2, _) | (3, 1 | 3) => 1,
                                    (3, _) => 2,
                                    (_, index) => index.min(count - 1),
                                };
                                (format!("border-{side}-{part}"), values[pick].clone())
                            })
                            .collect(),
                    }
                }
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

pub(crate) fn safe_style(style: &str) -> String {
    let declarations: Vec<(String, String)> = style
        .split(';')
        .filter_map(|declaration| declaration.split_once(':'))
        .map(|(property, value)| {
            (
                property.trim().to_ascii_lowercase(),
                value
                    .to_ascii_lowercase()
                    .replace("!important", "")
                    .trim()
                    .to_owned(),
            )
        })
        .filter(|(_, value)| {
            !value.is_empty()
                && !["url(", "var(", "calc(", "expression"]
                    .iter()
                    .any(|bad| value.contains(bad))
        })
        .collect();
    let font_size = declarations
        .iter()
        .rev()
        .find(|(property, _)| property == "font-size")
        .and_then(|(_, value)| px(value))
        .map_or(16.0, |size| size.clamp(12.0, 48.0));
    let mut safe: Vec<(String, String)> = Vec::new();
    for (property, value) in declarations
        .iter()
        .flat_map(|(property, value)| safe_declarations(property, value, font_size))
    {
        safe.retain(|(known, _)| *known != property);
        safe.push((property, value));
    }
    safe.into_iter()
        .map(|(property, value)| format!("{property}:{value}"))
        .collect::<Vec<_>>()
        .join(";")
}

static INVALID_STYLE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)\bstyle\b[^<]*<([a-z][a-z0-9]*)>").expect("regex")
});

static SPAN_TAG: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)</?span\b[^>]*>").expect("regex"));

const PLAIN_STYLES: [&str; 3] = ["color", "background-color", "font-size"];

fn keep_styles(html: &str, tag: &str, kept: &[&str]) -> String {
    OPEN_TAG
        .replace_all(html, |captures: &regex::Captures| {
            if !captures[1].eq_ignore_ascii_case(tag) {
                return captures[0].to_owned();
            }
            let attributes = captures.get(2).map_or("", |value| value.as_str());
            let attributes = STYLE_ATTR.replace_all(attributes, |style: &regex::Captures| {
                let style = style
                    .get(2)
                    .or_else(|| style.get(3))
                    .map_or("", |value| value.as_str());
                let style = style
                    .split(';')
                    .filter(|declaration| {
                        declaration
                            .split_once(':')
                            .is_some_and(|(property, _)| kept.contains(&property.trim()))
                    })
                    .collect::<Vec<_>>()
                    .join(";");
                if style.is_empty() {
                    String::new()
                } else {
                    format!(" style=\"{style}\"")
                }
            });
            format!("<{}{attributes}>", &captures[1])
        })
        .into_owned()
}

fn relaxed_html(html: &str, error: &str) -> Option<String> {
    if !error.ends_with("(CAMPAIGN_CONTENT_INVALID)") {
        return None;
    }
    let tag = INVALID_STYLE.captures(error)?.get(1)?.as_str();
    if tag.eq_ignore_ascii_case("span") {
        let relaxed = SPAN_TAG.replace_all(html, "").into_owned();
        return (relaxed != html).then_some(relaxed);
    }
    [&PLAIN_STYLES[..], &[]]
        .into_iter()
        .map(|kept| keep_styles(html, tag, kept))
        .find(|relaxed| relaxed != html)
}

fn clean_style_attr(attributes: &str, keep: bool) -> String {
    STYLE_ATTR
        .replace_all(attributes, |captures: &regex::Captures| {
            let style = captures
                .get(2)
                .or_else(|| captures.get(3))
                .map_or("", |value| value.as_str());
            match safe_style(style) {
                cleaned if cleaned.is_empty() || !keep => String::new(),
                cleaned => format!(" style=\"{}\"", cleaned.replace('"', "'")),
            }
        })
        .into_owned()
}

pub(crate) fn safe_styles(html: &str) -> String {
    let html = WRAPPED_BUTTON.replace_all(html, "$1");
    OPEN_TAG
        .replace_all(&html, |captures: &regex::Captures| {
            let tag = &captures[1];
            let attributes = captures.get(2).map_or("", |value| value.as_str());
            let lower = tag.to_ascii_lowercase();
            let keep = !INLINE_TAGS.contains(&lower.as_str());
            let attributes =
                if lower == "span" && attributes.to_ascii_lowercase().contains("uppercase") {
                    STYLE_ATTR
                        .replace_all(attributes, " style=\"text-transform:uppercase\"")
                        .into_owned()
                } else {
                    clean_style_attr(attributes, keep)
                };
            format!("<{tag}{attributes}>")
        })
        .into_owned()
}

pub(crate) fn without_note(html: &str) -> String {
    let trimmed = html.trim_end();
    match trimmed.rfind("<p") {
        Some(start)
            if trimmed[start..].contains(LEGACY_UNSUBSCRIBE_NOTE) && trimmed.ends_with("</p>") =>
        {
            trimmed[..start].trim_end().to_owned()
        }
        _ => trimmed.to_owned(),
    }
}

pub(crate) const BLOCK_GUIDE: &str = "L'email è «block HTML» di Nightmail. Elementi ammessi al primo livello: \
<h1>/<h2>/<h3> (attributo align), <p> (align), <ul>/<ol> con <li>, <blockquote><p>…</p></blockquote>, <hr>, \
<img src=\"https://…\" o src=\"cid:…\" alt width> (width in pixel o percentuale, align), immagine con link \
<a href=\"https://…\"><img …></a>, pulsante <a data-button href=\"https://…\" align>Testo</a>, colonne \
<div data-columns=\"2\"><div data-column>…</div><div data-column>…</div></div> (2, 3 o 4, senza colonne annidate), \
sezione colorata <section style=\"…\">…</section> (non annidata, non dentro colonne). Dentro il testo: <strong>, <em>, \
<u>, <s>, <br>, link <a href=\"https://…|mailto:|tel:\">. Stili inline ammessi solo: color, background-color, \
font-size (12–48px), font-weight (400–700), line-height (1–2, senza unità), letter-spacing (0–4px), text-decoration, padding (max 64px), \
border-color, border-style, border-width (max 4px, anche per lato come border-top-width), border-radius (max 24px), \
width, height. Colori sempre in esadecimale #rrggbb. Niente scorciatoie come border o margin, niente text-align (usa l'attributo align), niente font-family. \
Il pulsante sta da solo, mai dentro <p>; <strong> ed <em> non hanno style; i link nel testo possono avere solo style=\"color:#rrggbb\", \
e su sfondo scuro serve un colore chiaro. Vietati: table, div semplici, span, \
class, id, script, style, commenti, <html>/<body>, immagini http:// o data:, qualsiasi altro CSS. Colori con \
contrasto leggibile. Non scrivere il link per disiscriversi né l'indirizzo postale: li aggiunge Nightmail.";

pub(crate) const DESIGN_GUIDE: &str = "Obiettivo: l'email promozionale più bella ed efficace possibile, \
curata come quella di un grande marchio, leggibile su computer, su telefono e in tema scuro. Struttura: se c'è \
un'immagine forte aprila a tutta larghezza (width=\"100%\"); poi un titolo <h1> breve e incisivo (font-size \
28–32px); un paragrafo d'apertura di due o tre righe che dice subito il vantaggio per chi legge; i contenuti \
divisi in blocchi brevi con sottotitoli <h2>, elenchi per i punti chiave e colonne <div data-columns=\"2\"> per \
affiancare immagine e testo; il messaggio o l'offerta principale in una <section> con sfondo tenue, padding \
24–32px e border-radius 12–16px; un solo pulsante evidente per l'azione principale con verbo concreto, \
ripetuto in fondo solo se l'email è lunga; chiusura cordiale e firma. L'email è sempre chiara: il fondo \
resta bianco come il piè di pagina di Nightmail, mai una <section> scura o colorata che racchiuda tutta l'email o la \
chiuda in fondo; il colore va in titoli, pulsanti e riquadri. Palette di due colori coerente con le \
immagini e con il tema, sempre ad alto contrasto; testo 16–17px con line-height 1.6. Frasi corte e concrete, \
tono cortese e caldo, niente gergo da spam. Ogni immagine con alt descrittivo e accompagnata da testo: \
l'email deve funzionare anche a immagini spente.";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Sender {
    email: String,
    name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SenderDomain {
    name: String,
    ready: bool,
    sending: String,
    dmarc: Option<DmarcStatus>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DmarcStatus {
    status: String,
    record: Option<String>,
    source: Option<String>,
    alignment_dkim: bool,
    alignment_spf: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmailSetup {
    key_configured: bool,
    key_from_env: bool,
    workspace_name: Option<String>,
    postal_address: Option<String>,
    domains: Vec<SenderDomain>,
    sender: Option<Sender>,
    ready: bool,
    problem: Option<String>,
}

fn env_key() -> Option<String> {
    std::env::var("NIGHTMAIL_API_KEY")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn base_url() -> String {
    std::env::var("NIGHTMAIL_BASE_URL")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_owned())
        .filter(|value| {
            value.starts_with("https://")
                || cfg!(debug_assertions) && value.starts_with("http://127.0.0.1:")
        })
        .unwrap_or_else(|| DEFAULT_BASE_URL.to_owned())
}

fn stored_key(db: &Connection) -> Result<Option<String>, String> {
    crate::ai_registry::load_trimmed_setting(db, KEY_SETTING)
}

fn stored_sender(db: &Connection) -> Result<Option<Sender>, String> {
    Ok(crate::ai_registry::load_setting(db, SENDER_SETTING)?
        .and_then(|value| serde_json::from_str::<Sender>(&value).ok())
        .filter(|sender| !sender.email.is_empty()))
}

struct LocalState {
    key: Option<String>,
    key_from_env: bool,
    sender: Option<Sender>,
}

fn local_state(app: &tauri::AppHandle) -> Result<LocalState, String> {
    let db = open_db(app)?;
    let from_env = env_key();
    Ok(LocalState {
        key_from_env: from_env.is_some(),
        key: match from_env {
            Some(key) => Some(key),
            None => stored_key(&db)?,
        },
        sender: stored_sender(&db)?,
    })
}

#[derive(Clone)]
pub(crate) struct Nightmail {
    http: reqwest::Client,
    base: String,
    key: String,
}

fn error_message(status: reqwest::StatusCode, body: &Value) -> String {
    let error = &body["error"];
    let message = error["message"].as_str().unwrap_or("errore sconosciuto");
    let code = error["code"].as_str().unwrap_or_else(|| status.as_str());
    if status.as_u16() == 401 {
        return "La chiave Nightmail non è valida o è stata revocata.".to_owned();
    }
    let known = match code {
        "POSTAL_ADDRESS_REQUIRED" => {
            "Nightmail chiede un indirizzo postale per inviare: aggiungilo e riprova."
        }
        "EMPTY_AUDIENCE" => "Nessun contatto può ricevere questa campagna.",
        "CONTENT_REJECTED_SPAM" => {
            "Nightmail ha giudicato il testo simile allo spam: riscrivilo in modo più semplice e personale."
        }
        "CONTENT_IMAGE_ONLY" => "Il messaggio ha troppo poco testo.",
        "RAMP_REQUIRED" => "Per un invio così grande serve l'invio graduale: riprova.",
        "OWN_DOMAIN_VERIFIED" | "BUILTIN_DOMAIN_RECIPIENT" | "BUILTIN_DOMAIN_UNSUPPORTED" => {
            "Il mittente deve usare il tuo dominio verificato."
        }
        "CAMPAIGN_INCOMPLETE" => "Manca il mittente: scegli chi firma le email.",
        "ACCOUNT_SUSPENDED" | "SENDING_PAUSED" => {
            "L'invio è sospeso su Nightmail: apri il sito di Nightmail per i dettagli."
        }
        _ => "",
    };
    if known.is_empty() {
        format!("Nightmail: {message} ({code})")
    } else {
        known.to_owned()
    }
}

fn retry_wait(response_headers: &reqwest::header::HeaderMap, attempt: u32) -> Duration {
    response_headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(|seconds| Duration::from_secs(seconds.min(30)))
        .unwrap_or_else(|| Duration::from_millis(1_000 * (1 << attempt.min(4))))
}

impl Nightmail {
    pub(crate) fn new(base: String, key: String) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self { http, base, key })
    }

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        idempotent: bool,
    ) -> Result<Value, String> {
        let idempotency_key = idempotent.then(|| uuid::Uuid::now_v7().to_string());
        let mut attempt = 0;
        loop {
            attempt += 1;
            let mut request = self
                .http
                .request(method.clone(), format!("{}{path}", self.base))
                .bearer_auth(&self.key);
            if let Some(key) = &idempotency_key {
                request = request.header("Idempotency-Key", key);
            }
            if let Some(body) = body {
                request = request.json(body);
            }
            let response = match request.send().await {
                Ok(response) => response,
                Err(error)
                    if attempt < MAX_ATTEMPTS && (error.is_timeout() || error.is_connect()) =>
                {
                    tokio::time::sleep(Duration::from_millis(1_000 * (1 << attempt))).await;
                    continue;
                }
                Err(error) => return Err(format!("Nightmail non raggiungibile: {error}")),
            };
            let status = response.status();
            let headers = response.headers().clone();
            let text = response.text().await.unwrap_or_default();
            let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if status.is_success() {
                return Ok(value);
            }
            let retryable = status.as_u16() == 429
                || status.is_server_error()
                || value["error"]["retryable"].as_bool() == Some(true);
            if retryable && attempt < MAX_ATTEMPTS {
                tokio::time::sleep(retry_wait(&headers, attempt)).await;
                continue;
            }
            return Err(error_message(status, &value));
        }
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        self.call(reqwest::Method::GET, path, None, false).await
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        self.call(reqwest::Method::POST, path, Some(body), true)
            .await
    }

    async fn patch(&self, path: &str, body: &Value) -> Result<Value, String> {
        self.call(reqwest::Method::PATCH, path, Some(body), false)
            .await
    }
}

async fn client(app: &tauri::AppHandle) -> Result<(Nightmail, LocalState), String> {
    let handle = app.clone();
    let state = crate::database::blocking(move || local_state(&handle)).await?;
    let key = state
        .key
        .clone()
        .ok_or("Collega prima Nightmail in Email › Impostazioni.")?;
    Ok((Nightmail::new(base_url(), key)?, state))
}

pub(crate) fn sender_domains(domains: &Value) -> Vec<SenderDomain> {
    domains["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|domain| domain["builtIn"].as_bool() != Some(true))
        .filter_map(|domain| {
            let dmarc = &domain["dmarc"];
            Some(SenderDomain {
                name: domain["name"].as_str()?.to_owned(),
                ready: domain["sending"].as_str() == Some("verified"),
                sending: domain["sending"].as_str().unwrap_or("pending").to_owned(),
                dmarc: dmarc["status"].as_str().map(|status| DmarcStatus {
                    status: status.to_owned(),
                    record: dmarc["record"]
                        .as_str()
                        .map(str::to_owned)
                        .filter(|record| !record.trim().is_empty()),
                    source: dmarc["source"].as_str().map(str::to_owned),
                    alignment_dkim: dmarc["alignment"]["dkim"].as_bool().unwrap_or_default(),
                    alignment_spf: dmarc["alignment"]["spf"].as_bool().unwrap_or_default(),
                }),
            })
        })
        .collect()
}

async fn load_setup(app: &tauri::AppHandle) -> Result<EmailSetup, String> {
    let handle = app.clone();
    let state = crate::database::blocking(move || local_state(&handle)).await?;
    let Some(key) = state.key.clone() else {
        return Ok(EmailSetup {
            key_from_env: state.key_from_env,
            sender: state.sender,
            ..EmailSetup::default()
        });
    };
    let nightmail = Nightmail::new(base_url(), key)?;
    let mut setup = EmailSetup {
        key_configured: true,
        key_from_env: state.key_from_env,
        sender: state.sender.clone(),
        ..EmailSetup::default()
    };
    let (workspace, domains) = tokio::join!(
        nightmail.get("/v1/settings/workspace"),
        nightmail.get("/v1/domains")
    );
    match (workspace, domains) {
        (Ok(workspace), Ok(domains)) => {
            setup.workspace_name = workspace["name"].as_str().map(str::to_owned);
            setup.postal_address = workspace["postalAddress"]
                .as_str()
                .map(str::to_owned)
                .filter(|value| !value.trim().is_empty());
            setup.domains = sender_domains(&domains);
        }
        (Err(error), _) | (_, Err(error)) => {
            setup.problem = Some(error);
            return Ok(setup);
        }
    }
    setup.problem = setup_problem(&setup);
    setup.ready = setup.problem.is_none();
    Ok(setup)
}

fn sender_domain_ready(setup: &EmailSetup, email: &str) -> bool {
    let domain = email
        .rsplit_once('@')
        .map(|(_, domain)| domain.to_lowercase());
    setup
        .domains
        .iter()
        .any(|candidate| candidate.ready && Some(candidate.name.to_lowercase()) == domain)
}

fn setup_problem(setup: &EmailSetup) -> Option<String> {
    if !setup.domains.iter().any(|domain| domain.ready) {
        return Some("Nessun dominio verificato su Nightmail.".to_owned());
    }
    let Some(sender) = &setup.sender else {
        return Some("Scegli il mittente delle email.".to_owned());
    };
    if !sender_domain_ready(setup, &sender.email) {
        return Some(format!(
            "Il dominio di {} non è verificato su Nightmail.",
            sender.email
        ));
    }
    None
}

#[tauri::command]
pub(crate) async fn get_email_setup(app: tauri::AppHandle) -> Result<EmailSetup, String> {
    load_setup(&app).await
}

#[tauri::command]
pub(crate) async fn set_nightmail_api_key(
    app: tauri::AppHandle,
    api_key: String,
) -> Result<EmailSetup, String> {
    let trimmed = api_key.trim().to_owned();
    if !trimmed.is_empty() {
        Nightmail::new(base_url(), trimmed.clone())?
            .get("/v1/domains")
            .await?;
    }
    let handle = app.clone();
    crate::database::blocking(move || {
        let db = open_db(&handle)?;
        if trimmed.is_empty() {
            db.execute(
                "DELETE FROM app_settings WHERE key=?1",
                params![KEY_SETTING],
            )
            .map_err(|error| error.to_string())?;
        } else {
            crate::ai_registry::save_setting(&db, KEY_SETTING, &trimmed)?;
        }
        Ok(())
    })
    .await?;
    load_setup(&app).await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmailProfile {
    sender_email: String,
    sender_name: String,
    #[serde(default)]
    postal_address: Option<String>,
}

pub(crate) fn clean_postal_address(value: &str) -> Result<String, String> {
    let lines: Vec<&str> = value
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let joined = lines.join("\n");
    if joined.is_empty() {
        return Err("Scrivi l'indirizzo postale.".to_owned());
    }
    if lines.len() > 6 || joined.chars().count() > 300 || joined.contains(['<', '>']) {
        return Err("L'indirizzo postale può avere al massimo 6 righe e 300 caratteri.".to_owned());
    }
    Ok(joined)
}

#[tauri::command]
pub(crate) async fn save_email_profile(
    app: tauri::AppHandle,
    profile: EmailProfile,
) -> Result<EmailSetup, String> {
    let (nightmail, _) = client(&app).await?;
    let email = profile.sender_email.trim().to_lowercase();
    if !crate::parsing::is_valid_email_syntax(&email) {
        return Err("L'indirizzo del mittente non è valido.".to_owned());
    }
    let name = profile.sender_name.trim().to_owned();
    if name.is_empty() {
        return Err("Scrivi il nome del mittente.".to_owned());
    }
    let postal = profile
        .postal_address
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .map(clean_postal_address)
        .transpose()?;
    let domains = sender_domains(&nightmail.get("/v1/domains").await?);
    let probe = EmailSetup {
        domains,
        ..EmailSetup::default()
    };
    if !sender_domain_ready(&probe, &email) {
        return Err(format!(
            "Il dominio di {email} non è verificato su Nightmail: scegli un indirizzo su un dominio verificato."
        ));
    }
    if let Some(postal) = postal {
        nightmail
            .patch(
                "/v1/settings/workspace",
                &json!({ "postalAddress": postal }),
            )
            .await?;
    }
    let sender = Sender { email, name };
    let handle = app.clone();
    crate::database::blocking(move || {
        let db = open_db(&handle)?;
        crate::ai_registry::save_json_setting(&db, SENDER_SETTING, &sender)
    })
    .await?;
    load_setup(&app).await
}

#[tauri::command]
pub(crate) async fn preview_campaign_audience(
    app: tauri::AppHandle,
    audience: CampaignAudience,
) -> Result<AudiencePreview, String> {
    crate::database::blocking(move || preview_audience(&*open_db(&app)?, &audience)).await
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CampaignPlan {
    audience: CampaignAudience,
    name: String,
    subject: String,
    preview_text: String,
    html: String,
    summary: String,
}

fn canonical<'a>(wanted: &str, options: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let wanted = crate::gazetteer::norm(wanted);
    options
        .into_iter()
        .find(|option| crate::gazetteer::norm(option) == wanted)
        .map(str::to_owned)
}

fn pick(value: &Value, options: &[&str]) -> Selection {
    let mut selection = Selection::default();
    for (key, target) in [
        ("include", &mut selection.include),
        ("exclude", &mut selection.exclude),
    ] {
        for item in value[key].as_array().into_iter().flatten() {
            if let Some(found) = item
                .as_str()
                .and_then(|text| canonical(text, options.iter().copied()))
                && !target.contains(&found)
            {
                target.push(found);
            }
        }
    }
    selection
}

fn text(value: &Value, key: &str, fallback: &str, limit: usize) -> String {
    value[key]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(fallback)
        .chars()
        .take(limit)
        .collect()
}

fn taxonomy_lists(taxonomy: &crate::lead_ai::Taxonomy) -> (Vec<&str>, Vec<&str>) {
    let categories: Vec<&str> = taxonomy.iter().map(|(name, _)| name.as_str()).collect();
    let subcategories: Vec<&str> = taxonomy
        .iter()
        .flat_map(|(_, names)| names.iter().map(String::as_str))
        .collect();
    (categories, subcategories)
}

fn parse_audience_group(
    value: &Value,
    categories: &[&str],
    subcategories: &[&str],
) -> AudienceGroup {
    AudienceGroup {
        category: pick(&value["category"], categories),
        subcategory: pick(&value["subcategory"], subcategories),
        contact_kind: pick(&value["contactKind"], &CONTACT_KINDS),
        macroarea: pick(&value["macroarea"], &MACROAREAS),
        regione: pick(&value["regione"], crate::parsing::REGIONS),
        include_unknown_area: value["includeUnknownArea"].as_bool().unwrap_or(false),
        exclude_unknown_area: value["excludeUnknownArea"].as_bool().unwrap_or(false),
    }
}

fn parse_groups(groups: &[Value], taxonomy: &crate::lead_ai::Taxonomy) -> Vec<AudienceGroup> {
    let (categories, subcategories) = taxonomy_lists(taxonomy);
    let mut parsed: Vec<AudienceGroup> = groups
        .iter()
        .filter(|group| group.is_object())
        .map(|group| parse_audience_group(group, &categories, &subcategories))
        .collect();
    if parsed.is_empty() {
        parsed.push(AudienceGroup::default());
    }
    parsed
}

fn parse_audience_groups(
    answer: &Value,
    taxonomy: &crate::lead_ai::Taxonomy,
) -> Vec<AudienceGroup> {
    if let Some(groups) = answer["groups"].as_array() {
        return parse_groups(groups, taxonomy);
    }
    let (categories, subcategories) = taxonomy_lists(taxonomy);
    vec![parse_audience_group(answer, &categories, &subcategories)]
}

pub(crate) fn parse_campaign_plan(
    answer: &Value,
    taxonomy: &crate::lead_ai::Taxonomy,
    request: &str,
) -> CampaignPlan {
    CampaignPlan {
        audience: CampaignAudience {
            groups: parse_audience_groups(answer, taxonomy),
            ..CampaignAudience::default()
        },
        name: text(answer, "name", request, 120),
        subject: text(answer, "subject", "", 200),
        preview_text: text(answer, "previewText", "", 150),
        html: match text(answer, "html", "", 200_000) {
            html if !html.is_empty() => html,
            _ => body_html(&text(answer, "body", "", 20_000)),
        },
        summary: text(answer, "summary", "", 600),
    }
}

const PLANNER_SYSTEM: &str = "Prepari campagne email per un database di contatti di enti italiani. \
La richiesta arriva da una persona non tecnica. Rispondi solo con un oggetto JSON valido, senza commenti. \
Ragiona il minimo indispensabile: decidi subito, non scrivere bozze nel ragionamento e non \
ricontrollare le regole una per una; scrivi direttamente la risposta finale.";

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn plan_email_campaign(
    app: tauri::AppHandle,
    request: String,
    message: Option<String>,
    keep_layout: Option<bool>,
    recipients: Option<RecipientList>,
    combine: Option<bool>,
    audience: Option<CampaignAudience>,
    ai_model: Option<String>,
    ai_effort: Option<String>,
) -> Result<CampaignPlan, String> {
    let request = request.trim().to_owned();
    let message = message
        .map(|message| message.trim().to_owned())
        .filter(|message| !message.is_empty());
    if request.is_empty() && audience.is_none() {
        return Err(if message.is_some() {
            "Scrivi a chi vuoi mandare il messaggio.".to_owned()
        } else {
            "Scrivi a chi vuoi mandare l'email e cosa vuoi dire.".to_owned()
        });
    }
    let handle = app.clone();
    let (taxonomy, sender) = crate::database::blocking(move || {
        let db = open_db(&handle)?;
        Ok((
            crate::lead_ai::target_taxonomy(crate::lead_ai::load_taxonomy(&db)?),
            stored_sender(&db)?,
        ))
    })
    .await?;
    let signature = sender
        .map(|sender| sender.name)
        .unwrap_or_else(|| "il mittente".to_owned());
    plan_campaign(
        &taxonomy,
        &signature,
        PlanInput {
            request: &request,
            message: message.as_deref(),
            keep_layout: keep_layout.unwrap_or(false),
            recipients,
            combine: combine.unwrap_or(false),
            audience: audience.as_ref(),
        },
        ai_model.as_deref().unwrap_or(""),
        ai_effort.as_deref(),
    )
    .await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AudienceChangeInput {
    audience: CampaignAudience,
    #[serde(default)]
    summary: String,
    instruction: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AudienceChange {
    audience: CampaignAudience,
    summary: String,
}

#[tauri::command]
pub(crate) async fn change_email_audience(
    app: tauri::AppHandle,
    input: AudienceChangeInput,
    ai_model: Option<String>,
    ai_effort: Option<String>,
) -> Result<AudienceChange, String> {
    let instruction = input.instruction.trim().to_owned();
    if instruction.is_empty() {
        return Err("Scrivi come cambiare i destinatari.".to_owned());
    }
    let handle = app.clone();
    let taxonomy = crate::database::blocking(move || {
        let db = open_db(&handle)?;
        Ok(crate::lead_ai::target_taxonomy(
            crate::lead_ai::load_taxonomy(&db)?,
        ))
    })
    .await?;
    change_audience(
        &taxonomy,
        &input.audience,
        &input.summary,
        &instruction,
        ai_model.as_deref().unwrap_or(""),
        ai_effort.as_deref(),
    )
    .await
}

const KIND_GUIDE: &str = "contactKind è il tipo di contatto: «contatti personali», «personali», \
«privati» e «tipo di contatto personale» sono contactKind personale; «istituzionali» è contactKind \
istituzionale. Non è una categoria né una zona: usalo solo se la richiesta parla del tipo di contatto.";

fn audience_change_prompt(
    taxonomy: &crate::lead_ai::Taxonomy,
    current: &CampaignAudience,
    summary: &str,
    instruction: &str,
) -> Result<String, String> {
    let listing = taxonomy_listing(taxonomy);
    let filters = serde_json::to_string(&CampaignAudience {
        groups: current.groups.clone(),
        ..CampaignAudience::default()
    })
    .map_err(|error| error.to_string())?;
    let uploaded = current.list.as_ref().map_or_else(String::new, |list| {
        format!(
            "\nI destinatari comprendono già l'elenco caricato «{}», che resta com'è: i filtri \
             scelgono solo quali contatti del database aggiungere all'elenco. Un gruppo senza \
             filtri non aggiunge nessuno.",
            list.name
        )
    });
    Ok(format!(
        "Stai modificando i destinatari di una campagna email già impostata. Non riscrivere \
         l'email.\nFiltri attuali: {filters}\nDescrizione attuale: {summary}{uploaded}\nNuova \
         richiesta: {instruction}\n\nCategorie e sottocategorie del database:\n{listing}\n\
         Tipi di contatto: {kinds}\nMacroaree: {macro}\nRegioni: {regions}\n\nI filtri sono una \
         lista `groups` di gruppi uniti tra loro: basta che un contatto rispetti UN gruppo. Ogni \
         gruppo ha category, subcategory, contactKind, macroarea e regione (ognuno con include \
         ed exclude), più includeUnknownArea e excludeUnknownArea.\n{KIND_GUIDE} «anche» o \
         «aggiungi» + un tipo di contatto aggiunge persone: se ci sono già gruppi con filtri \
         lasciali come sono e crea un gruppo nuovo con solo contactKind.\n\
         Parti dai filtri attuali e cambia solo quello che chiede la richiesta. Se la richiesta \
         chiede condizioni diverse per categorie o sottocategorie diverse (per esempio «solo i \
         salesiani del nord ma anche tutte le scuole primarie d'Italia»), crea un gruppo per \
         ciascuna condizione: il primo con subcategory Salesiani e macroarea Nord, il secondo \
         con subcategory Primaria senza filtri di zona. Altrimenti tieni un solo gruppo.\n\
         «niente», «senza», «tranne» ed «escludi» + una zona vanno in exclude del campo giusto. \
         Escludere una zona NON esclude chi non ha zona: non mettere excludeUnknownArea e non \
         toccare includeUnknownArea. «anche», «aggiungi», «metti» e «includi» + una zona tolgono \
         la voce da exclude e, se serve, la mettono in include. «solo» + una zona la mette in \
         include e svuota include ed exclude dello stesso campo: chi non ha zona resta fuori \
         automaticamente. Metti excludeUnknownArea=true solo se la richiesta dice esplicitamente \
         di escludere anche chi non ha zona o ha zona sconosciuta (per esempio «non voglio le \
         isole e neanche quelle con sconosciute»). Metti includeUnknownArea=true solo se la \
         richiesta chiede esplicitamente di includere anche chi non ha zona o sconosciute. Se la \
         richiesta parla di zone, non toccare categoria e sottocategoria. Usa solo nomi presenti \
         negli elenchi.\n\
         Rispondi solo con un oggetto JSON valido che contiene TUTTI i gruppi aggiornati: \
         {{{PLAN_GROUPS}\"summary\": \"una frase aggiornata\"}}.",
        kinds = CONTACT_KINDS.join(", "),
        macro = MACROAREAS.join(", "),
        regions = crate::parsing::REGIONS.join(", "),
    ))
}

fn unchanged_audience(current: &CampaignAudience, next: &CampaignAudience) -> Option<String> {
    if next.chosen() != current.chosen() {
        return None;
    }
    Some(match &current.list {
        Some(_) if current.chosen().1.is_empty() => {
            "Non ho capito chi aggiungere. Prova «contatti personali» o «parrocchie del Nord»."
                .to_owned()
        }
        _ => format!(
            "I destinatari sono già questi: {}. Prova a dire cosa aggiungere o togliere.",
            audience_description(current)
        ),
    })
}

pub(crate) async fn change_audience(
    taxonomy: &crate::lead_ai::Taxonomy,
    current: &CampaignAudience,
    summary: &str,
    instruction: &str,
    model: &str,
    effort: Option<&str>,
) -> Result<AudienceChange, String> {
    let prompt = audience_change_prompt(taxonomy, current, summary, instruction)?;
    let provider = OpenCodeProvider::new(model, effort, model_timeout(effort))
        .map_err(|error| format!("IA non disponibile: {error}"))?
        .warm();
    let answer = complete_with_retry_detailed(
        &provider,
        InferenceRequest {
            system_prompt: PLANNER_SYSTEM.to_owned(),
            user_prompt: prompt,
        },
        2,
    )
    .await
    .map_err(|error| ai_error(error, effort))?;
    let answer = json_answer(&answer)?;
    let next = parse_audience_change(&answer, taxonomy, current);
    if let Some(problem) = unchanged_audience(current, &next) {
        return Err(problem);
    }
    let summary = audience_description(&next);
    Ok(AudienceChange {
        audience: next,
        summary,
    })
}

pub(crate) fn parse_audience_change(
    answer: &Value,
    taxonomy: &crate::lead_ai::Taxonomy,
    current: &CampaignAudience,
) -> CampaignAudience {
    let Some(groups) = answer["groups"].as_array() else {
        return current.clone();
    };
    CampaignAudience {
        groups: parse_groups(groups, taxonomy),
        list: current.list.clone(),
        combine: current.list.is_some(),
        include_pec: current.include_pec,
        include_recent: current.include_recent,
    }
}

fn kind_label(kind: &str) -> &str {
    match kind {
        "personale" => "Contatti personali",
        "istituzionale" => "Contatti istituzionali",
        "non_determinato" => "Contatti di tipo non determinato",
        other => other,
    }
}

fn group_description(group: &AudienceGroup) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut excluded: Vec<&str> = Vec::new();
    for selection in [
        &group.category,
        &group.subcategory,
        &group.macroarea,
        &group.regione,
    ] {
        if !selection.include.is_empty() {
            parts.push(selection.include.join(", "));
        }
        excluded.extend(selection.exclude.iter().map(String::as_str));
    }
    if !group.contact_kind.include.is_empty() {
        let kinds: Vec<&str> = group
            .contact_kind
            .include
            .iter()
            .map(|kind| kind_label(kind))
            .collect();
        parts.push(kinds.join(", "));
    }
    excluded.extend(
        group
            .contact_kind
            .exclude
            .iter()
            .map(|kind| kind_label(kind)),
    );
    let mut description = if parts.is_empty() {
        "Tutti i contatti".to_owned()
    } else {
        parts.join(" · ")
    };
    if group.include_unknown_area {
        description.push_str(" + senza zona");
    }
    if group.exclude_unknown_area {
        excluded.push("senza zona");
    }
    if !excluded.is_empty() {
        description.push_str(&format!(", tranne {}", excluded.join(", ")));
    }
    description
}

fn audience_description(audience: &CampaignAudience) -> String {
    let groups: Vec<&AudienceGroup> = audience
        .groups
        .iter()
        .filter(|group| group.has_filters())
        .collect();
    let uploaded = audience
        .list
        .as_ref()
        .map(|list| format!("Elenco caricato: {}", list.name));
    if groups.is_empty() || !audience.uses_database() {
        return uploaded.unwrap_or_else(|| "Tutti i contatti".to_owned());
    }
    uploaded
        .into_iter()
        .chain(groups.iter().map(|group| group_description(group)))
        .collect::<Vec<_>>()
        .join("; ")
}

pub(crate) struct PlanInput<'a> {
    request: &'a str,
    message: Option<&'a str>,
    keep_layout: bool,
    recipients: Option<RecipientList>,
    combine: bool,
    audience: Option<&'a CampaignAudience>,
}

impl PlanInput<'_> {
    fn needs_filters(&self) -> bool {
        self.audience.is_none() && (self.recipients.is_none() || self.combine)
    }
}

fn finish_plan(plan: &mut CampaignPlan, input: PlanInput<'_>) {
    if input.keep_layout
        && let Some(message) = input.message
    {
        plan.html = message.to_owned();
    }
    if let Some(audience) = input.audience {
        plan.audience = audience.clone();
        plan.summary = audience_description(&plan.audience);
    } else if let Some(list) = input.recipients {
        plan.audience = CampaignAudience {
            groups: if input.combine {
                std::mem::take(&mut plan.audience.groups)
            } else {
                vec![AudienceGroup::default()]
            },
            list: Some(list),
            combine: input.combine,
            ..CampaignAudience::default()
        };
        plan.summary = audience_description(&plan.audience);
    }
}

fn html_words(html: &str) -> String {
    static TAGS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"<[^>]+>").expect("regex"));
    let text = TAGS.replace_all(html, " ");
    decode_entities(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn readable_text(html: &str) -> String {
    html_words(html).chars().take(LAYOUT_TEXT_CHARS).collect()
}

const LAYOUT_TEXT_CHARS: usize = 4_000;

fn audience_prompt(taxonomy: &crate::lead_ai::Taxonomy, request: &str) -> String {
    format!(
        "{filters}\nRispondi solo con {{{PLAN_GROUPS}\"summary\": \"una frase che spiega a chi andrà\"}}. \
         Non scrivere l'email: servono solo i filtri.\n\nRichiesta: {request}",
        filters = filter_guide(taxonomy),
    )
}

const FIELDS: &str = "\"name\": \"nome breve della campagna\", \"subject\": \"oggetto\", \
    \"previewText\": \"una frase che compare accanto all'oggetto nella casella, diversa dall'inizio del testo\"";

fn writing_prompt(signature: &str, input: &PlanInput<'_>) -> String {
    match (input.message, input.keep_layout) {
        (Some(message), true) => format!(
            "L'email è già scritta e impaginata e verrà inviata così com'è: non riscriverla e non \
             restituirla. Leggi il suo testo, qui sotto tra le righe ---, solo per scrivere nome, \
             oggetto breve e concreto e frase di anteprima, senza inventare fatti. È un compito \
             semplice: rispondi subito.\nRispondi solo con {{{FIELDS}}}.\n---\n{}\n---",
            readable_text(message)
        ),
        (Some(message), false) => format!(
            "{BLOCK_GUIDE}\n{DESIGN_GUIDE}\n\
             Il messaggio da mandare è già scritto, qui sotto tra le righe ---. Non riscriverlo: \
             tieni parole, tono, link e firma così come sono e correggi solo refusi evidenti. \
             Tieni tutte le immagini <img src=\"cid:…\">, con lo stesso src e nello stesso ordine \
             rispetto al testo. Impaginalo in block HTML seguendo la guida di design: \
             puoi aggiungere titoli, sezioni colorate, colonne e un pulsante per il link principale. \
             Se è già HTML, portalo nel vocabolario ammesso. Se manca l'oggetto, scrivine uno breve \
             e concreto.\nRispondi solo con {{{FIELDS}, \"html\": \"block HTML\"}}.\n---\n{message}\n---"
        ),
        (None, _) => format!(
            "{BLOCK_GUIDE}\n{DESIGN_GUIDE}\n\
             Scrivi una prima bozza in italiano, cortese e breve, firmata «{signature}», \
             seguendo la guida di design. Niente immagini e niente link inventati: se la \
             richiesta dà un link, usalo per il pulsante. Se la richiesta non dice cosa comunicare, \
             scrivi una presentazione generica che l'utente completerà.\n\
             Rispondi solo con {{{FIELDS}, \"html\": \"block HTML\"}}.\n\nRichiesta: {request}",
            request = input.request,
        ),
    }
}

const PLAN_GROUPS: &str = "\"groups\": [{\"category\": {\"include\": [], \"exclude\": []}, \
    \"subcategory\": {\"include\": [], \"exclude\": []}, \"contactKind\": {\"include\": [], \
    \"exclude\": []}, \"macroarea\": {\"include\": [], \"exclude\": []}, \"regione\": {\"include\": [], \"exclude\": []}, \
    \"includeUnknownArea\": false, \"excludeUnknownArea\": false}], ";

fn taxonomy_listing(taxonomy: &crate::lead_ai::Taxonomy) -> String {
    taxonomy
        .iter()
        .map(|(category, subcategories)| format!("- {category}: {}\n", subcategories.join(", ")))
        .collect()
}

fn filter_guide(taxonomy: &crate::lead_ai::Taxonomy) -> String {
    let listing = taxonomy_listing(taxonomy);
    format!(
        "Categorie e sottocategorie del database:\n{listing}\n\
         Tipi di contatto: {kinds}\nMacroaree: {macro}\nRegioni: {regions}\n\n{KIND_GUIDE} \
         Traduci la richiesta in filtri. Usa solo nomi presenti negli elenchi. «Sud e isole» \
         sono le macroaree Sud e Isole; «Sicilia» e «Sardegna» sono regioni della macroarea \
         Isole. I filtri sono una lista `groups` di gruppi uniti tra loro: basta che un contatto \
         rispetti UN gruppo. Ogni gruppo ha category, subcategory, contactKind, macroarea e \
         regione (ognuno con include ed exclude), più includeUnknownArea e excludeUnknownArea. \
         Le parti della richiesta separate da «;» sono destinatari diversi da unire: crea un \
         gruppo per ciascuna. Se la richiesta \
         chiede condizioni diverse per categorie o sottocategorie diverse (per esempio «solo i \
         salesiani del nord ma anche tutte le scuole primarie d'Italia»), crea un gruppo per \
         ciascuna condizione; altrimenti usa un solo gruppo. «niente», «senza», «tranne» ed \
         «escludi» + una zona vanno in exclude e NON escludono chi non ha zona: non mettere \
         excludeUnknownArea. «solo» + una zona va in include. Metti excludeUnknownArea=true solo \
         se la richiesta chiede esplicitamente di escludere anche chi non ha zona o ha zona \
         sconosciuta; includeUnknownArea=true solo se chiede esplicitamente di includere anche \
         chi non ha zona. Se la richiesta non dice un filtro lascia include ed exclude vuoti.",
        kinds = CONTACT_KINDS.join(", "),
        macro = MACROAREAS.join(", "),
        regions = crate::parsing::REGIONS.join(", "),
    )
}

pub(crate) async fn plan_campaign(
    taxonomy: &crate::lead_ai::Taxonomy,
    signature: &str,
    input: PlanInput<'_>,
    model: &str,
    effort: Option<&str>,
) -> Result<CampaignPlan, String> {
    let provider = OpenCodeProvider::new(model, effort, model_timeout(effort))
        .map_err(|error| format!("IA non disponibile: {error}"))?
        .warm();
    let filters = async {
        if input.needs_filters() {
            ask_planner(&provider, audience_prompt(taxonomy, input.request), effort).await
        } else {
            Ok(json!({}))
        }
    };
    let writing = ask_planner(&provider, writing_prompt(signature, &input), effort);
    let (filters, mut answer) = tokio::try_join!(filters, writing)?;
    for key in ["groups", "summary"] {
        answer[key] = filters[key].clone();
    }
    let mut plan = parse_campaign_plan(&answer, taxonomy, input.request);
    finish_plan(&mut plan, input);
    Ok(plan)
}

async fn ask_planner(
    provider: &OpenCodeProvider,
    prompt: String,
    effort: Option<&str>,
) -> Result<Value, String> {
    let answer = complete_with_retry_detailed(
        provider,
        InferenceRequest {
            system_prompt: PLANNER_SYSTEM.to_owned(),
            user_prompt: prompt,
        },
        2,
    )
    .await
    .map_err(|error| ai_error(error, effort))?;
    json_answer(&answer)
}

fn json_answer(answer: &str) -> Result<Value, String> {
    let start = answer
        .find('{')
        .ok_or("L'IA non ha risposto come previsto.")?;
    let end = answer
        .rfind('}')
        .ok_or("L'IA non ha risposto come previsto.")?;
    answer
        .get(start..=end)
        .and_then(|json| serde_json::from_str(json).ok())
        .ok_or_else(|| "L'IA ha risposto in modo non valido: riprova.".to_owned())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RevisionInput {
    subject: String,
    #[serde(default)]
    preview_text: String,
    html: String,
    #[serde(default)]
    images: Vec<ImageRef>,
    #[serde(default)]
    instruction: String,
    #[serde(default)]
    problems: Vec<String>,
    #[serde(default)]
    polish: bool,
    #[serde(default)]
    audience: String,
    #[serde(default)]
    campaign_id: Option<String>,
}

impl RevisionInput {
    fn is_retouch(&self) -> bool {
        !self.polish && !self.problems.is_empty() && self.instruction.trim().is_empty()
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImageRef {
    src: String,
    name: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Revision {
    subject: String,
    preview_text: String,
    html: String,
    changes: Vec<String>,
    images: Vec<UploadedImage>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RevisionContext {
    guide: Option<String>,
    check: Option<Value>,
    previews: Vec<ClientPreview>,
    sender: Option<Value>,
    domains: Option<Value>,
    workspace: Option<Value>,
    campaign: Option<Value>,
    photos: Vec<crate::email_photos::Photo>,
}

fn apply_edits(html: &str, edits: &[Value]) -> Option<String> {
    let mut html = html.to_owned();
    for edit in edits {
        let find = edit["find"].as_str().filter(|find| !find.is_empty())?;
        let replace = edit["replace"].as_str()?;
        if html.matches(find).count() != 1 {
            return None;
        }
        html = html.replacen(find, replace, 1);
    }
    Some(html)
}

pub(crate) fn parse_revision(answer: &Value, input: &RevisionInput) -> Option<Revision> {
    let edited = match answer["edits"].as_array() {
        Some(edits)
            if answer["html"]
                .as_str()
                .is_none_or(|html| html.trim().is_empty()) =>
        {
            apply_edits(&without_note(&input.html), edits)?
        }
        _ => input.html.clone(),
    };
    Some(Revision {
        subject: text(answer, "subject", &input.subject, 200),
        preview_text: text(answer, "previewText", &input.preview_text, 150),
        html: text(answer, "html", &edited, 200_000),
        changes: answer["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|change| change.as_str().map(str::trim))
            .filter(|change| !change.is_empty())
            .take(6)
            .map(|change| change.chars().take(200).collect())
            .collect(),
        images: Vec::new(),
    })
}

pub(crate) fn revision_changed(input: &RevisionInput, revision: &Revision) -> bool {
    let html_changed = revision.html.trim() != without_note(&input.html).trim();
    if input.polish {
        return html_changed;
    }
    revision.subject != input.subject || revision.preview_text != input.preview_text || html_changed
}

fn fix_in_label(fix_in: &str) -> &'static str {
    match fix_in {
        "domain" => "DNS del dominio",
        "workspace" => "impostazioni di Nightmail",
        "sending" => "modo di inviare",
        _ => "testo dell'email",
    }
}

fn feature_action(feature: &str) -> &'static str {
    match feature {
        "html-lists" => {
            "Gli elenchi sono ammessi ma possono apparire diversi: tienili brevi; se il testo deve restare identico usa righe separate con <br>."
        }
        "html-semantics" => {
            "Sezioni e liste sono ammesse: evita struttura troppo annidata e usa titoli e paragrafi per il resto."
        }
        "css-border-radius" => {
            "Outlook classico non arrotonda gli angoli: non affidare il senso al solo bordo arrotondato."
        }
        "css-padding" | "css-margin" => {
            "Gli spazi interni possono cambiare: lascia respiro anche senza padding perfetto."
        }
        "css-font-size" | "css-font-weight" | "css-line-height" | "css-letter-spacing" => {
            "Dimensioni e spaziatura possono cambiare: usa valori semplici e leggibili."
        }
        "css-background-color" | "css-background" | "css-color" => {
            "Alcuni colori possono non comparire: mantieni il contrasto anche senza sfondo."
        }
        "css-border" | "css-width" | "css-height" | "css-text-decoration" => {
            "Il dettaglio può apparire diverso: non usarlo per comunicare informazioni essenziali."
        }
        _ => "Riscrivi quella parte con soluzioni più semplici e supportate.",
    }
}

fn check_evidence_feature(finding: &Value) -> Option<&str> {
    finding["evidence"]["feature"].as_str()
}

const MIN_KEPT_WORDS: f64 = 0.8;

fn overdone(input: &RevisionInput, revision: &Revision) -> bool {
    if !input.is_retouch() {
        return false;
    }
    let images = all_image_sources(&revision.html);
    if all_image_sources(&input.html)
        .iter()
        .any(|source| !images.contains(source))
    {
        return true;
    }
    let mut after: BTreeMap<String, usize> = BTreeMap::new();
    let revised = html_words(&revision.html);
    for word in revised.split_whitespace() {
        *after.entry(word.to_lowercase()).or_default() += 1;
    }
    let before = html_words(&without_note(&input.html));
    let total = before.split_whitespace().count();
    let kept = before
        .split_whitespace()
        .filter(|word| match after.get_mut(&word.to_lowercase()) {
            Some(left) if *left > 0 => {
                *left -= 1;
                true
            }
            _ => false,
        })
        .count();
    let limit = MIN_KEPT_WORDS * total as f64;
    (kept as f64) < limit || revised.split_whitespace().count() as f64 > total as f64 * 1.3 + 12.0
}

fn context_prompt(context: &RevisionContext) -> String {
    let mut out = String::new();
    if let Some(check) = &context.check {
        out.push_str(&format!(
            "Voto attuale della campagna su Nightmail: {}/100 ({}).\n",
            check["score"].as_i64().unwrap_or_default(),
            check["grade"].as_str().unwrap_or("senza voto")
        ));
        if let Some(categories) = check["categories"].as_array() {
            out.push_str("Categorie (punteggio su 100, peso):\n");
            for category in categories {
                let id = category["id"].as_str().unwrap_or_default();
                out.push_str(&format!(
                    "- {}: {}, peso {}\n",
                    category_label(id),
                    category["score"].as_i64().unwrap_or_default(),
                    category["weight"].as_i64().unwrap_or_default()
                ));
            }
        }
        if let Some(findings) = check["findings"].as_array() {
            out.push_str("Segnalazioni:\n");
            for finding in findings {
                let rule = finding["ruleId"].as_str().unwrap_or_default();
                if HIDDEN_FINDINGS.contains(&rule) {
                    continue;
                }
                let fix_in = finding["fixIn"].as_str().unwrap_or("message");
                let in_message = fix_in == "message"
                    && !NOT_IN_TEXT.contains(&rule)
                    && check_evidence_feature(finding) != Some("html-meta-color-scheme");
                out.push_str(&format!(
                    "- [{}] {} ({}, {}): {} Correzione: {}\n",
                    finding["severity"].as_str().unwrap_or("info"),
                    finding["title"].as_str().unwrap_or(rule),
                    rule,
                    fix_in_label(fix_in),
                    finding["detail"].as_str().unwrap_or_default(),
                    finding["fix"].as_str().unwrap_or_default(),
                ));
                if check_evidence_feature(finding) == Some("html-meta-color-scheme") {
                    out.push_str(
                        "  Il meta color-scheme (html-meta-color-scheme) lo aggiunge Nightmail: non dipende dal block HTML.\n",
                    );
                } else if !in_message {
                    out.push_str(
                        "  Questa parte è fuori dal messaggio: non provare a risolverla riscrivendo l'HTML.\n",
                    );
                }
            }
        }
    }
    let issues: Vec<&ClientPreview> = context
        .previews
        .iter()
        .filter(|preview| !preview.issues.is_empty())
        .collect();
    if !issues.is_empty() {
        out.push_str("Resa nei programmi di posta:\n");
        for preview in issues {
            out.push_str(&format!(
                "- {} ({}, {}): {}\n",
                preview.label,
                preview.client,
                preview.device,
                preview.issues.join(", ")
            ));
            for issue in &preview.issues {
                out.push_str(&format!("  {}: {}\n", issue, feature_action(issue)));
            }
        }
    }
    if let Some(sender) = &context.sender {
        out.push_str(&format!(
            "Mittente: {}, punteggio {}. Fattori:\n",
            sender["state"].as_str().unwrap_or("sconosciuto"),
            sender["score"]
                .as_f64()
                .map(|score| format!("{score:.1}"))
                .unwrap_or_else(|| "in rodaggio".to_owned())
        ));
        if let Some(factors) = sender["factors"].as_array() {
            for factor in factors {
                out.push_str(&format!(
                    "- {}: {} (peso {})\n",
                    factor["label"].as_str().unwrap_or_default(),
                    factor["score"]
                        .as_f64()
                        .map(|score| format!("{score:.0}"))
                        .unwrap_or_else(|| "non misurato".to_owned()),
                    factor["weight"].as_i64().unwrap_or_default()
                ));
            }
        }
    }
    if let Some(domains) = &context.domains {
        out.push_str("Domini:\n");
        for domain in domains["data"].as_array().into_iter().flatten() {
            if domain["builtIn"].as_bool() == Some(true) {
                continue;
            }
            let dmarc = &domain["dmarc"];
            out.push_str(&format!(
                "- {}: DMARC {}, record «{}»\n",
                domain["name"].as_str().unwrap_or_default(),
                dmarc["status"].as_str().unwrap_or("sconosciuto"),
                dmarc["record"].as_str().unwrap_or("nessuno")
            ));
        }
    }
    if let Some(workspace) = &context.workspace {
        out.push_str(&format!(
            "Indirizzo postale del workspace: {}.\n",
            workspace["postalAddress"]
                .as_str()
                .filter(|value| !value.trim().is_empty())
                .unwrap_or("assente")
        ));
    }
    if let Some(campaign) = &context.campaign {
        out.push_str(&format!(
            "Conteggio aperture e clic nella campagna: {}.\n",
            if campaign["draft"]["tracking"].as_bool().unwrap_or(true) {
                "attivo"
            } else {
                "spento"
            }
        ));
    }
    out
}

pub(crate) fn revision_prompt(input: &RevisionInput, context: &RevisionContext) -> String {
    let mut tasks = String::new();
    tasks.push_str(&crate::email_photos::prompt_list(&context.photos));
    if !input.problems.is_empty() {
        tasks.push_str(if input.polish {
            "Il controllo di Nightmail e le anteprime nei programmi di posta segnalano:\n"
        } else {
            "Correggi solo queste segnalazioni del controllo di Nightmail:\n"
        });
        for problem in &input.problems {
            tasks.push_str(&format!("- {problem}\n"));
        }
    }
    if !input.instruction.trim().is_empty() {
        tasks.push_str(&format!(
            "La persona chiede: {}\n",
            input.instruction.trim()
        ));
    }
    let images: String = input
        .images
        .iter()
        .map(|image| format!("- {} (src=\"{}\")\n", image.name, image.src))
        .collect();
    let images = if images.is_empty() {
        "Nessuna immagine caricata.".to_owned()
    } else {
        format!("Immagini caricate che puoi usare con il loro src:\n{images}")
    };
    let goal = if input.polish {
        format!(
            "Migliora l'email in modo deciso, non a ritocchi: deve diventare visibilmente diversa, \
             molto più bella ed efficace, e prendere il voto più alto possibile da Nightmail. Usa \
             tutta la guida di Nightmail qui sopra: titoli, paragrafi brevi, colonne, sezioni \
             colorate, elenchi, citazioni, separatori, pulsanti e immagini. Rifai la struttura e \
             l'impaginazione, migliora oggetto e frase di anteprima, riscrivi le frasi per renderle \
             più chiare, calde e convincenti. Risolvi tutti i problemi che si possono correggere nel \
             messaggio. Tieni tutte le immagini con il loro src, tutti i link reali, la firma e le \
             informazioni vere. Non restituire l'HTML di partenza: deve esserci almeno un \
             cambiamento visibile. Non aggiungere segnaposto {{{{...}}}} (per esempio \
             {{{{name}}}}): questa campagna non ha valori predefiniti. Mantieni la lingua italiana. \
             Non inventare fatti, date, prezzi o link. Niente maiuscole gridate, niente punti \
             esclamativi multipli, niente parole da spam. Le immagini da sole non bastano: serve \
             sempre abbastanza testo.\n{DESIGN_GUIDE}"
        )
    } else if input.is_retouch() {
        "Alza il voto di Nightmail con il minor numero possibile di ritocchi. L'email deve restare \
         la stessa: stesse frasi, stesso ordine, stessi colori, immagini, link e firma. Tocca solo \
         i pezzi che causano le segnalazioni indicate in fondo e ignora le altre. Se riguardano la \
         resa nei programmi di posta, sostituisci solo lo stile o l'elemento poco supportato con \
         l'equivalente ammesso più semplice, senza cambiare le parole. Se riguardano il testo, \
         cambia solo le parole segnalate. Usa sempre \"edits\", mai \"html\". Non inventare fatti, \
         date, prezzi o link."
            .to_owned()
    } else {
        "Correggi l'email cambiando solo quello che serve. Parti dall'HTML attuale: \
         struttura, colori, dimensioni, immagini e parti non coinvolte restano identici, non \
         riscriverla da capo. Mantieni il senso, il tono cortese, la firma e la lingua italiana. Non inventare fatti, date, prezzi o link. Non \
         aggiungere segnaposto {{...}}. Niente maiuscole gridate, niente punti esclamativi \
         multipli. Le immagini da sole non bastano: serve sempre abbastanza testo."
            .to_owned()
    };
    let guide = context.guide.as_deref().unwrap_or(BLOCK_GUIDE);
    let answer = if input.polish {
        "Rispondi solo con un oggetto JSON valido: {\"subject\": \"oggetto\", \"previewText\": \
         \"frase di anteprima\", \"html\": \"block HTML completo\", \"changes\": [\"cosa hai cambiato, \
         in una frase semplice per una persona non tecnica\"]}."
    } else {
        "Rispondi solo con un oggetto JSON valido: {\"edits\": [{\"find\": \"pezzo dell'HTML attuale\", \
         \"replace\": \"HTML che lo sostituisce\"}], \"changes\": [\"cosa hai cambiato, in una frase \
         semplice per una persona non tecnica\"]}. Ogni find è copiato carattere per carattere \
         dall'HTML attuale, compare una sola volta ed è il più corto possibile; replace vuoto \
         toglie quel pezzo. Non riportare le parti che restano uguali. Aggiungi \"subject\" o \
         \"previewText\" solo se cambiano. Solo se cambi più di metà dell'email usa \"html\" con il \
         block HTML completo al posto di \"edits\"."
    };
    format!(
        "{guide}\n{goal}\n{answer} Se un problema è fuori dal messaggio, non inserirlo nei cambi: \
         l'HTML deve restare block HTML di Nightmail, senza <html>, <head> o <body>.\n\n\
         Email attuale.\nOggetto: {subject}\nFrase di anteprima: {preview}\nDestinatari: {audience}\n\
         HTML:\n{html}\n\n{images}\n\n{context}\n{tasks}",
        subject = input.subject,
        preview = input.preview_text,
        audience = if input.audience.trim().is_empty() {
            "non indicati"
        } else {
            input.audience.trim()
        },
        html = without_note(&input.html),
        context = context_prompt(context),
    )
}

fn asks_about_score(instruction: &str) -> bool {
    let instruction = instruction.to_lowercase();
    ["voto", "punteggio", "spam", "nightmail", "score"]
        .iter()
        .any(|word| instruction.contains(word))
}

async fn score_context(nightmail: &Nightmail, campaign_id: &str) -> RevisionContext {
    RevisionContext {
        check: nightmail
            .call(
                reqwest::Method::POST,
                "/v1/emails/check",
                Some(&json!({ "campaignId": campaign_id })),
                false,
            )
            .await
            .ok(),
        ..RevisionContext::default()
    }
}

async fn retouch_context(nightmail: &Nightmail, campaign_id: Option<&str>) -> RevisionContext {
    let guide = async {
        nightmail
            .get("/v1/campaign-content-guide")
            .await
            .ok()
            .and_then(|value| guide_markdown(&value))
    };
    let Some(id) = campaign_id else {
        return RevisionContext {
            guide: guide.await,
            ..RevisionContext::default()
        };
    };
    let (guide, score, previews) = tokio::join!(
        guide,
        score_context(nightmail, id),
        mail_client_previews(nightmail, id, false),
    );
    RevisionContext {
        guide,
        previews: previews.unwrap_or_default(),
        ..score
    }
}

fn guide_markdown(value: &Value) -> Option<String> {
    value["markdown"]
        .as_str()
        .map(str::to_owned)
        .filter(|guide| !guide.trim().is_empty())
}

pub(crate) async fn revision_context(
    nightmail: &Nightmail,
    campaign_id: Option<&str>,
) -> RevisionContext {
    let (guide, sender, domains, workspace, campaign) = tokio::join!(
        nightmail.get("/v1/campaign-content-guide"),
        nightmail.get("/v1/sender-score"),
        nightmail.get("/v1/domains"),
        nightmail.get("/v1/settings/workspace"),
        async {
            match campaign_id {
                Some(id) => nightmail.get(&format!("/v1/campaigns/{id}")).await.ok(),
                None => None,
            }
        }
    );
    let mut context = RevisionContext {
        guide: guide.ok().and_then(|value| guide_markdown(&value)),
        sender: sender.ok(),
        domains: domains.ok(),
        workspace: workspace.ok(),
        campaign,
        ..RevisionContext::default()
    };
    if let Some(id) = campaign_id {
        let check_body = json!({ "campaignId": id });
        let (check, previews) = tokio::join!(
            nightmail.call(
                reqwest::Method::POST,
                "/v1/emails/check",
                Some(&check_body),
                false
            ),
            mail_client_previews(nightmail, id, false),
        );
        context.check = check.ok();
        context.previews = previews.unwrap_or_default();
    }
    context
}

#[tauri::command]
pub(crate) async fn revise_email_campaign(
    app: tauri::AppHandle,
    input: RevisionInput,
    ai_model: Option<String>,
    ai_effort: Option<String>,
) -> Result<Revision, String> {
    if !input.polish && input.problems.is_empty() && input.instruction.trim().is_empty() {
        return Err("Scrivi cosa vuoi cambiare.".to_owned());
    }
    let provider = OpenCodeProvider::new(
        ai_model.as_deref().unwrap_or(""),
        ai_effort.as_deref(),
        model_timeout(ai_effort.as_deref()),
    )
    .map_err(|error| format!("IA non disponibile: {error}"))?
    .warm();
    let campaign_id = input.campaign_id.as_deref();
    let mut context = if input.polish {
        match client(&app).await {
            Ok((nightmail, _)) => revision_context(&nightmail, campaign_id).await,
            Err(_) => RevisionContext::default(),
        }
    } else if input.is_retouch() {
        match client(&app).await {
            Ok((nightmail, _)) => retouch_context(&nightmail, campaign_id).await,
            Err(_) => RevisionContext::default(),
        }
    } else {
        match campaign_id.filter(|_| asks_about_score(&input.instruction)) {
            Some(id) => match client(&app).await {
                Ok((nightmail, _)) => score_context(&nightmail, id).await,
                Err(_) => RevisionContext::default(),
            },
            None => RevisionContext::default(),
        }
    };
    context.photos = crate::email_photos::find(&app, &input.instruction).await;
    let mut revision = revise(&provider, &input, &context, ai_effort.as_deref())
        .await
        .map_err(|error| {
            crate::email_photos::explain(&input.instruction, &context.photos, error)
        })?;
    attach_photos(&app, &mut revision, &context.photos).await?;
    Ok(revision)
}

async fn attach_photos(
    app: &tauri::AppHandle,
    revision: &mut Revision,
    photos: &[crate::email_photos::Photo],
) -> Result<(), String> {
    let chosen = crate::email_photos::chosen(&revision.html, photos);
    for photo in chosen {
        let (nightmail, _) = client(app).await?;
        let (bytes, content_type) = crate::email_photos::read(photo)?;
        let name = photo.name();
        let image = upload_image_bytes(&nightmail, name, content_type, &bytes).await?;
        revision.html = crate::email_photos::place(&revision.html, photo, &image.src);
        revision
            .changes
            .push(format!("Foto presa dal computer: {}", photo.label));
        revision.images.push(image);
    }
    if !photos.is_empty() {
        revision.html = crate::email_photos::drop_missing(&revision.html);
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn email_image_data(
    app: tauri::AppHandle,
    attachment_ids: Vec<String>,
) -> Result<BTreeMap<String, String>, String> {
    let (nightmail, _) = client(&app).await?;
    Ok(inline_images(&nightmail, &attachment_ids)
        .await
        .into_iter()
        .map(|(content_id, data_url)| (format!("cid:{content_id}"), data_url))
        .collect())
}

#[tauri::command]
pub(crate) async fn warm_email_ai() {
    let _ = tauri::async_runtime::spawn_blocking(crate::ai_opencode::warm_up).await;
}

async fn revise(
    provider: &OpenCodeProvider,
    input: &RevisionInput,
    context: &RevisionContext,
    effort: Option<&str>,
) -> Result<Revision, String> {
    let prompt = revision_prompt(input, context);
    let first = parse_revision(&ask_planner(provider, prompt.clone(), effort).await?, input);
    let push = match &first {
        Some(revision) if overdone(input, revision) => {
            "cambiava troppo l'email. Ritocca solo i pezzi segnalati e lascia uguale tutto il resto"
        }
        Some(revision) if revision_changed(input, revision) => {
            return Ok(revision.clone());
        }
        None => {
            "uno dei pezzi in \"find\" non compare una sola volta nell'HTML attuale. Rispondi di \
             nuovo senza \"edits\", con \"html\" che contiene il block HTML completo già modificato"
        }
        Some(_) if input.polish => {
            "era identica all'email attuale. Non è accettabile: riscrivi davvero il contenuto, \
             cambiando struttura e frasi, e restituisci un HTML diverso dall'originale"
        }
        Some(_) => {
            "era identica all'email attuale. Non è accettabile: applica davvero la modifica \
             chiesta, lasciando invariato tutto il resto"
        }
    };
    let retry = format!("{prompt}\n\nProblema della tua risposta precedente: {push}.");
    parse_revision(&ask_planner(provider, retry, effort).await?, input)
        .filter(|revision| revision_changed(input, revision) && !overdone(input, revision))
        .ok_or_else(|| {
            if input.is_retouch() {
                "L'IA non ha trovato un ritocco utile: l'email è rimasta com'era.".to_owned()
            } else {
                "L'IA non ha proposto modifiche. Scegli un altro modello in Impostazioni o scrivi \
                 cosa vuoi cambiare."
                    .to_owned()
            }
        })
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CampaignSummary {
    id: String,
    name: String,
    state: String,
    url: Option<String>,
    subject: Option<String>,
    recipients: Option<i64>,
    counts: BTreeMap<String, i64>,
    created_at: Option<String>,
    finish_at: Option<String>,
    waiting: Option<String>,
    pause_reason: Option<String>,
    error: Option<String>,
    eligible: Option<i64>,
    skipped: Option<i64>,
    verdict: Option<String>,
    advice: Option<String>,
    plan_days: Option<usize>,
    pacing: Option<CampaignPacingInfo>,
    stats: Option<CampaignStats>,
    guard: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CampaignPacingInfo {
    per_day: Option<i64>,
    rate_share: Option<f64>,
    window_expanded: i64,
    next_window_at: Option<String>,
    plan_days: Option<usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CampaignStats {
    accepted: i64,
    delivered: i64,
    bounced: i64,
    complained: i64,
    opened: i64,
    clicked: i64,
    tracking: bool,
    delivery_rate: Option<f64>,
    bounce_rate: Option<f64>,
    complaint_rate: Option<f64>,
    open_rate: Option<f64>,
    click_rate: Option<f64>,
}

pub(crate) fn campaign_stats(value: &Value) -> CampaignStats {
    let totals = &value["totals"];
    let rates = &value["rates"];
    let count = |key: &str| totals[key].as_i64().unwrap_or_default();
    let rate = |key: &str| rates[key]["value"].as_f64();
    CampaignStats {
        accepted: count("accepted"),
        delivered: count("delivered"),
        bounced: count("bounced"),
        complained: count("complained"),
        opened: count("opened"),
        clicked: count("clicked"),
        tracking: value["tracking"].as_bool().unwrap_or_default(),
        delivery_rate: rate("delivery"),
        bounce_rate: rate("bounce"),
        complaint_rate: rate("complaint"),
        open_rate: rate("open"),
        click_rate: rate("click"),
    }
}

fn reason_text(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => other["message"]
            .as_str()
            .or_else(|| other["reason"].as_str())
            .or_else(|| other["code"].as_str())
            .map(str::to_owned),
    }
}

fn waiting_label(reason: &str) -> &str {
    match reason {
        "pacing_window" => "Lotto di oggi completato",
        "ses_daily_quota" | "hosted_daily_quota" => "Limite giornaliero raggiunto",
        "list_probe" => "Verifica dei primi invii",
        "balance" => "Credito Nightmail esaurito",
        "feedback_lag" => "In attesa degli esiti",
        "ramp" => "Aumento graduale",
        "link_record" => "Link in attivazione",
        other => other,
    }
}

pub(crate) fn campaign_summary(campaign: &Value) -> CampaignSummary {
    let delivery = &campaign["delivery"];
    let counts = campaign["counts"]["byStatus"]
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| Some((key.clone(), value.as_i64()?)))
                .filter(|(_, value)| *value > 0)
                .collect()
        })
        .unwrap_or_default();
    let pacing = &delivery["pacing"];
    let pacing = pacing.as_object().map(|_| CampaignPacingInfo {
        per_day: pacing["perDay"].as_i64(),
        rate_share: pacing["rateShare"].as_f64(),
        window_expanded: pacing["windowExpanded"].as_i64().unwrap_or_default(),
        next_window_at: pacing["nextWindowAt"].as_str().map(str::to_owned),
        plan_days: pacing["plan"]
            .as_array()
            .map(Vec::len)
            .filter(|days| *days > 1),
    });
    CampaignSummary {
        id: campaign["id"].as_str().unwrap_or_default().to_owned(),
        name: campaign["draft"]["name"]
            .as_str()
            .or_else(|| campaign["name"].as_str())
            .unwrap_or_default()
            .to_owned(),
        state: campaign["state"].as_str().unwrap_or("draft").to_owned(),
        url: campaign["url"].as_str().map(str::to_owned),
        subject: campaign["draft"]["subject"].as_str().map(str::to_owned),
        recipients: delivery["total"]
            .as_i64()
            .or_else(|| campaign["sendEstimate"]["recipients"].as_i64()),
        counts,
        created_at: campaign["createdAt"].as_str().map(str::to_owned),
        finish_at: campaign["sendEstimate"]["finishAt"]
            .as_str()
            .map(str::to_owned),
        waiting: reason_text(&delivery["waiting"]["reason"])
            .or_else(|| reason_text(&delivery["waiting"]))
            .map(|reason| waiting_label(&reason).to_owned()),
        pause_reason: reason_text(&delivery["pauseReason"]),
        error: reason_text(&delivery["error"]),
        pacing,
        ..CampaignSummary::default()
    }
}

fn apply_audience(summary: &mut CampaignSummary, audience: &Value) {
    summary.eligible = audience["eligible"].as_i64();
    summary.skipped = Some(
        ["suppressed", "unsubscribed", "risky"]
            .iter()
            .filter_map(|key| audience[key].as_i64())
            .sum(),
    );
    summary.verdict = audience["readiness"]["verdict"].as_str().map(str::to_owned);
    summary.advice = audience["readiness"]["summary"].as_str().map(str::to_owned);
    summary.plan_days = audience["readiness"]["plan"]["batches"]
        .as_array()
        .map(Vec::len)
        .filter(|days| *days > 1);
}

async fn import_emails(
    nightmail: &Nightmail,
    list_id: &str,
    emails: &[String],
    evidence: &str,
) -> Result<i64, String> {
    let mut imported = 0;
    for csv in csv_chunks(emails, IMPORT_CHUNK_ROWS) {
        let preview = nightmail
            .post(
                "/v1/contact-imports",
                &json!({ "csv": csv, "listId": list_id, "mapping": { "email": "email" } }),
            )
            .await?;
        let import_id = preview["id"]
            .as_str()
            .ok_or("Nightmail non ha restituito l'importazione.")?;
        let committed = nightmail
            .post(
                &format!("/v1/contact-imports/{import_id}/commit"),
                &json!({ "consent": { "status": "subscribed", "evidence": evidence } }),
            )
            .await?;
        imported += committed["imported"].as_i64().unwrap_or_default();
    }
    Ok(imported)
}

async fn campaign_with_audience(
    nightmail: &Nightmail,
    campaign_id: &str,
) -> Result<CampaignSummary, String> {
    let campaign = nightmail
        .get(&format!("/v1/campaigns/{campaign_id}"))
        .await?;
    let mut summary = campaign_summary(&campaign);
    if summary.state == "draft"
        && campaign["draft"]["audience"]["listId"].is_string()
        && let Ok(audience) = nightmail
            .get(&format!(
                "/v1/campaigns/{campaign_id}/audience?readiness=true"
            ))
            .await
    {
        apply_audience(&mut summary, &audience);
    }
    Ok(summary)
}

#[derive(Clone)]
pub(crate) struct CampaignContent {
    name: String,
    subject: String,
    preview_text: String,
    html: String,
    attachments: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DraftContent {
    id: Option<String>,
    name: String,
    subject: String,
    #[serde(default)]
    preview_text: String,
    html: String,
    #[serde(default)]
    attachments: Vec<String>,
}

impl DraftContent {
    fn content(&self) -> CampaignContent {
        let subject = self.subject.trim().to_owned();
        CampaignContent {
            name: match self.name.trim() {
                "" if subject.is_empty() => "Nuova campagna".to_owned(),
                "" => subject.clone(),
                name => name.to_owned(),
            },
            subject,
            preview_text: self.preview_text.trim().chars().take(200).collect(),
            html: campaign_html(&self.html),
            attachments: self.attachments.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DraftState {
    id: Option<String>,
    url: Option<String>,
    revision: Option<i64>,
    content_error: Option<String>,
}

pub(crate) fn draft_json(
    base: &Value,
    sender: Option<&Sender>,
    content: &CampaignContent,
) -> Value {
    let mut draft = serde_json::Map::new();
    if let Some(fields) = base.as_object() {
        for (key, value) in fields {
            if !value.is_null() {
                draft.insert(key.clone(), value.clone());
            }
        }
    }
    draft.insert("name".to_owned(), json!(content.name));
    draft.insert("subject".to_owned(), json!(content.subject));
    draft.insert("html".to_owned(), json!(content.html));
    draft.insert("attachments".to_owned(), json!(content.attachments));
    draft.insert("tracking".to_owned(), json!(true));
    if content.preview_text.is_empty() {
        draft.remove("previewText");
    } else {
        draft.insert("previewText".to_owned(), json!(content.preview_text));
    }
    if let Some(sender) = sender {
        draft.insert("from".to_owned(), json!(sender.email));
        draft.insert("fromName".to_owned(), json!(sender.name));
        draft.insert("replyTo".to_owned(), json!([sender.email]));
    }
    Value::Object(draft)
}

async fn editable_campaign(
    nightmail: &Nightmail,
    campaign_id: &str,
) -> Result<(Value, i64), String> {
    let campaign = nightmail
        .get(&format!("/v1/campaigns/{campaign_id}"))
        .await?;
    if campaign["state"].as_str() != Some("draft") {
        return Err("La campagna non è più una bozza: non si può modificare.".to_owned());
    }
    let revision = campaign["revision"]
        .as_i64()
        .ok_or("Revisione della campagna mancante.")?;
    Ok((campaign, revision))
}

pub(crate) async fn save_draft(
    nightmail: &Nightmail,
    sender: Option<&Sender>,
    campaign_id: Option<&str>,
    content: &CampaignContent,
) -> Result<DraftState, String> {
    let mut content = content.clone();
    loop {
        let error = match send_draft(nightmail, sender, campaign_id, &content).await {
            Ok(saved) => return Ok(saved),
            Err(error) => error,
        };
        match relaxed_html(&content.html, &error) {
            Some(html) => content.html = html,
            None => return Err(error),
        }
    }
}

async fn send_draft(
    nightmail: &Nightmail,
    sender: Option<&Sender>,
    campaign_id: Option<&str>,
    content: &CampaignContent,
) -> Result<DraftState, String> {
    let campaign = match campaign_id {
        None => {
            nightmail
                .post("/v1/campaigns", &draft_json(&Value::Null, sender, content))
                .await?
        }
        Some(id) => {
            let (current, revision) = editable_campaign(nightmail, id).await?;
            nightmail
                .patch(
                    &format!("/v1/campaigns/{id}"),
                    &json!({ "revision": revision, "draft": draft_json(&current["draft"], sender, content) }),
                )
                .await?
        }
    };
    let id = campaign["id"]
        .as_str()
        .or(campaign_id)
        .ok_or("Nightmail non ha restituito la campagna.")?
        .to_owned();
    Ok(DraftState {
        url: campaign["url"].as_str().map(str::to_owned),
        revision: campaign["revision"].as_i64(),
        id: Some(id),
        content_error: None,
    })
}

const CONTENT_ERROR_CODES: [&str; 3] = [
    "(CAMPAIGN_CONTENT_INVALID)",
    "(VALIDATION_ERROR)",
    "(CONTENT_TOO_LARGE)",
];

pub(crate) fn is_content_error(error: &str) -> bool {
    CONTENT_ERROR_CODES.iter().any(|code| error.ends_with(code))
}

fn content_problem(error: &str) -> String {
    let Some(message) = error
        .strip_prefix("Nightmail: ")
        .and_then(|error| error.strip_suffix(" (CAMPAIGN_CONTENT_INVALID)"))
    else {
        return error.to_owned();
    };
    let detail = message
        .split(" Email content is block HTML")
        .next()
        .unwrap_or(message);
    format!("Bozza non salvata, Nightmail non accetta questo HTML: {detail}")
}

#[tauri::command]
pub(crate) async fn save_email_draft(
    app: tauri::AppHandle,
    draft: DraftContent,
) -> Result<DraftState, String> {
    let (nightmail, state) = client(&app).await?;
    if state.sender.is_none() {
        return Err("Manca il mittente: scegli chi firma le email.".to_owned());
    }
    match save_draft(
        &nightmail,
        state.sender.as_ref(),
        draft.id.as_deref(),
        &draft.content(),
    )
    .await
    {
        Err(error) if is_content_error(&error) => Ok(DraftState {
            id: draft.id.clone(),
            content_error: Some(content_problem(&error)),
            ..DraftState::default()
        }),
        other => other,
    }
}

static SELF_CLOSING_VOID: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)<(br|hr|img)\b([^>]*?)\s*/>").expect("regex")
});

fn oxfmt_binary() -> Result<PathBuf, String> {
    let name = format!("oxfmt{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|executable| {
            executable
                .ancestors()
                .skip(1)
                .take(5)
                .map(|folder| folder.join(&name))
                .find(|candidate| candidate.is_file())
        })
        .ok_or_else(|| "oxfmt non è presente nell'installazione.".to_owned())
}

pub(crate) fn format_html_with_oxfmt(html: &str) -> Result<String, String> {
    let mut command = Command::new(oxfmt_binary()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("oxfmt non si avvia: {error}"))?;
    let mut stdin = child.stdin.take().ok_or("oxfmt non accetta l'HTML.")?;
    let source = html.to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(source.as_bytes()));
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    let _ = writer.join();
    let formatted = String::from_utf8(output.stdout).map_err(|error| error.to_string())?;
    if !output.status.success() || formatted.trim().is_empty() {
        return Err("HTML non valido: non riesco a formattarlo.".to_owned());
    }
    Ok(SELF_CLOSING_VOID
        .replace_all(&formatted, "<$1$2>")
        .trim_end()
        .to_owned())
}

#[tauri::command]
pub(crate) async fn format_email_html(html: String) -> Result<String, String> {
    if html.len() > 200_000 {
        return Err("HTML troppo grande da formattare.".to_owned());
    }
    tauri::async_runtime::spawn_blocking(move || format_html_with_oxfmt(&html))
        .await
        .map_err(|error| error.to_string())?
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LoadedDraft {
    revision: Option<i64>,
    name: String,
    subject: String,
    preview_text: String,
    html: String,
    attachments: Vec<String>,
}

pub(crate) fn loaded_draft(campaign: &Value) -> LoadedDraft {
    let draft = &campaign["draft"];
    let field = |key: &str| draft[key].as_str().unwrap_or_default().to_owned();
    let mut attachments: Vec<String> = Vec::new();
    let collect = |value: &Value, into: &mut Vec<String>| {
        if let Some(items) = value.as_array() {
            for item in items {
                let id = item
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| item["id"].as_str().map(str::to_owned));
                if let Some(id) = id.filter(|id| !id.is_empty())
                    && !into.contains(&id)
                {
                    into.push(id);
                }
            }
        }
    };
    collect(&draft["attachments"], &mut attachments);
    collect(&draft["attachmentIds"], &mut attachments);
    LoadedDraft {
        revision: campaign["revision"].as_i64(),
        name: field("name"),
        subject: field("subject"),
        preview_text: field("previewText"),
        html: without_note(&field("html")),
        attachments,
    }
}

#[tauri::command]
pub(crate) async fn load_email_draft(
    app: tauri::AppHandle,
    campaign_id: String,
) -> Result<LoadedDraft, String> {
    let (nightmail, _) = client(&app).await?;
    Ok(loaded_draft(
        &nightmail
            .get(&format!("/v1/campaigns/{campaign_id}"))
            .await?,
    ))
}

const IMAGE_LIMIT_BYTES: u64 = 8 * 1024 * 1024;

pub(crate) fn image_type(path: &std::path::Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UploadedImage {
    attachment_id: String,
    src: String,
    name: String,
}

#[tauri::command]
pub(crate) async fn upload_email_image(
    app: tauri::AppHandle,
    path: String,
) -> Result<UploadedImage, String> {
    let path = std::path::PathBuf::from(path);
    let content_type =
        image_type(&path).ok_or("Usa un'immagine PNG, JPG, GIF o WebP.".to_owned())?;
    let size = std::fs::metadata(&path)
        .map_err(|error| format!("Immagine non leggibile: {error}"))?
        .len();
    if size > IMAGE_LIMIT_BYTES {
        return Err("L'immagine è troppo grande: al massimo 8 MB.".to_owned());
    }
    let bytes = std::fs::read(&path).map_err(|error| format!("Immagine non leggibile: {error}"))?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("immagine")
        .to_owned();
    let (nightmail, _) = client(&app).await?;
    upload_image_bytes(&nightmail, name, content_type, &bytes).await
}

pub(crate) fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else if bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn image_extension(content_type: &str) -> &'static str {
    match content_type {
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "jpg",
    }
}

pub(crate) fn decode_data_image(src: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let (head, data) = src.strip_prefix("data:")?.split_once(',')?;
    if !head.ends_with(";base64") {
        return None;
    }
    let cleaned: String = data.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(cleaned)
        .ok()
}

async fn download_image(url: &str) -> Result<Vec<u8>, String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Indirizzo dell'immagine non valido.".to_owned());
    }
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("Mozilla/5.0 (Macintosh) DatabaseContatti/1.0")
        .build()
        .map_err(|error| error.to_string())?;
    let response = http
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| "Immagine non scaricabile.".to_owned())?;
    if response
        .content_length()
        .is_some_and(|size| size > IMAGE_LIMIT_BYTES)
    {
        return Err("L'immagine è troppo grande: al massimo 8 MB.".to_owned());
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| "Immagine non scaricabile.".to_owned())?;
    if bytes.len() as u64 > IMAGE_LIMIT_BYTES {
        return Err("L'immagine è troppo grande: al massimo 8 MB.".to_owned());
    }
    Ok(bytes.to_vec())
}

async fn image_source_bytes(src: &str) -> Result<(Vec<u8>, &'static str), String> {
    let bytes = match decode_data_image(src) {
        Some(bytes) => bytes,
        None => download_image(src).await?,
    };
    if bytes.len() as u64 > IMAGE_LIMIT_BYTES {
        return Err("L'immagine è troppo grande: al massimo 8 MB.".to_owned());
    }
    let content_type = sniff_image(&bytes).ok_or("Usa un'immagine PNG, JPG, GIF o WebP.")?;
    Ok((bytes, content_type))
}

#[tauri::command]
pub(crate) async fn fetch_email_image(url: String) -> Result<String, String> {
    use base64::Engine;
    let (bytes, content_type) = image_source_bytes(&decode_entities(url.trim())).await?;
    Ok(format!(
        "data:{content_type};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    ))
}

static IMG_TAG: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"(?is)<img\b[^>]*?\ssrc\s*=\s*(?:"([^"]*)"|'([^']*)')[^>]*>"#)
        .expect("valid img regex")
});

pub(crate) fn all_image_sources(html: &str) -> Vec<String> {
    let mut sources: Vec<String> = Vec::new();
    for captures in IMG_TAG.captures_iter(html) {
        let src = captures
            .get(1)
            .or_else(|| captures.get(2))
            .map_or("", |value| value.as_str())
            .to_owned();
        if !src.is_empty() && !sources.contains(&src) {
            sources.push(src);
        }
    }
    sources
}

pub(crate) fn image_sources(html: &str) -> Vec<String> {
    let mut sources = all_image_sources(html);
    sources.retain(|src| !src.starts_with("cid:"));
    sources
}

static IMG_SRC_ATTR: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"(?is)(\ssrc\s*=\s*)(?:"[^"]*"|'[^']*')"#).expect("valid src regex")
});

pub(crate) fn swap_image_sources(html: &str, swapped: &BTreeMap<String, String>) -> String {
    IMG_TAG
        .replace_all(html, |captures: &regex::Captures| {
            let tag = &captures[0];
            let src = captures
                .get(1)
                .or_else(|| captures.get(2))
                .map_or("", |value| value.as_str());
            if src.starts_with("cid:") {
                return tag.to_owned();
            }
            match swapped.get(src) {
                Some(target) => IMG_SRC_ATTR
                    .replace(tag, |attr: &regex::Captures| {
                        let original = &attr[0];
                        let quote = if original[attr[1].len()..].starts_with('\'') {
                            '\''
                        } else {
                            '"'
                        };
                        let value = if quote == '"' {
                            target.replace('"', "&quot;")
                        } else {
                            target.replace('\'', "&#39;")
                        };
                        format!("{}{}{}{}", &attr[1], quote, value, quote)
                    })
                    .into_owned(),
                None => String::new(),
            }
        })
        .into_owned()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImportedImages {
    html: String,
    images: Vec<UploadedImage>,
    dropped: usize,
}

#[tauri::command]
pub(crate) async fn import_email_images(
    app: tauri::AppHandle,
    html: String,
) -> Result<ImportedImages, String> {
    let sources = image_sources(&html);
    if sources.is_empty() {
        return Ok(ImportedImages {
            html,
            images: Vec::new(),
            dropped: 0,
        });
    }
    let (nightmail, _) = client(&app).await?;
    let mut swapped = BTreeMap::new();
    let mut images = Vec::new();
    let mut refused = None;
    for (index, src) in sources.iter().enumerate() {
        let Ok((bytes, content_type)) = image_source_bytes(&decode_entities(src)).await else {
            continue;
        };
        let name = format!("immagine-{}.{}", index + 1, image_extension(content_type));
        match upload_image_bytes(&nightmail, name, content_type, &bytes).await {
            Ok(image) => {
                swapped.insert(src.clone(), image.src.clone());
                images.push(image);
            }
            Err(error) => refused = Some(error),
        }
    }
    if images.is_empty()
        && let Some(error) = refused
    {
        return Err(error);
    }
    Ok(ImportedImages {
        html: swap_image_sources(&html, &swapped),
        dropped: sources.len() - images.len(),
        images,
    })
}

async fn upload_image_bytes(
    nightmail: &Nightmail,
    name: String,
    content_type: &str,
    bytes: &[u8],
) -> Result<UploadedImage, String> {
    use base64::Engine;
    let content_id = format!("img-{}", uuid::Uuid::now_v7().simple());
    let data_url = format!(
        "data:{content_type};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    );
    let uploaded = nightmail
        .post(
            "/v1/attachments",
            &json!({
                "filename": name,
                "contentType": content_type,
                "disposition": "inline",
                "contentId": content_id,
                "content": base64::engine::general_purpose::STANDARD.encode(bytes),
            }),
        )
        .await?;
    let attachment_id = uploaded["id"]
        .as_str()
        .ok_or("Nightmail non ha restituito l'immagine.")?
        .to_owned();
    remember_image(&attachment_id, &content_id, data_url);
    Ok(UploadedImage {
        attachment_id,
        src: format!("cid:{content_id}"),
        name,
    })
}

static IMAGE_CACHE: std::sync::LazyLock<std::sync::Mutex<BTreeMap<String, (String, String)>>> =
    std::sync::LazyLock::new(Default::default);

fn remember_image(attachment_id: &str, content_id: &str, data_url: String) {
    if let Ok(mut cache) = IMAGE_CACHE.lock() {
        cache.insert(attachment_id.to_owned(), (content_id.to_owned(), data_url));
    }
}

fn cached_image(attachment_id: &str) -> Option<(String, String)> {
    IMAGE_CACHE.lock().ok()?.get(attachment_id).cloned()
}

async fn inline_images(nightmail: &Nightmail, attachment_ids: &[String]) -> Vec<(String, String)> {
    let mut images = Vec::new();
    for id in attachment_ids {
        if let Some(found) = cached_image(id) {
            images.push(found);
            continue;
        }
        let Ok(asset) = nightmail
            .get(&format!("/v1/attachments/{id}/content"))
            .await
        else {
            continue;
        };
        let field = |keys: &[&str]| keys.iter().find_map(|key| asset[*key].as_str());
        let (Some(content_id), Some(content_type), Some(content)) = (
            field(&["contentId", "content_id", "contentID"]).or_else(|| asset["id"].as_str()),
            field(&["contentType", "content_type", "mimeType"]),
            field(&["content", "data", "base64"]),
        ) else {
            continue;
        };
        let data_url = format!("data:{content_type};base64,{content}");
        remember_image(id, content_id, data_url.clone());
        images.push((content_id.to_owned(), data_url));
    }
    images
}

static DOUBLE_QUOTED_ALT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"(?is)\salt\s*=\s*"([^"]*)""#).expect("valid alt regex")
});

static MARKED_IMAGE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"(?is)<img\b([^>]*?\salt=")cid:([\w.@-]+)\|([^>]*>)"#)
        .expect("valid marked image regex")
});

pub(crate) fn mark_cid_images(html: &str) -> String {
    IMG_TAG
        .replace_all(html, |captures: &regex::Captures| {
            let tag = &captures[0];
            let Some(content_id) = captures
                .get(1)
                .or_else(|| captures.get(2))
                .and_then(|src| src.as_str().trim().strip_prefix("cid:"))
            else {
                return tag.to_owned();
            };
            let alt = DOUBLE_QUOTED_ALT
                .captures(tag)
                .map_or_else(String::new, |alt| alt[1].to_owned());
            let rest = DOUBLE_QUOTED_ALT.replace(&tag[4..], "");
            format!("<img alt=\"cid:{content_id}|{alt}\"{rest}")
        })
        .into_owned()
}

pub(crate) fn restore_cid_images(html: &str, images: &[(String, String)]) -> String {
    let restored = MARKED_IMAGE.replace_all(html, |captures: &regex::Captures| {
        let (before, content_id, after) = (&captures[1], &captures[2], &captures[3]);
        match images.iter().find(|(id, _)| id == content_id) {
            Some((_, data_url)) => format!("<img src=\"{data_url}\"{before}{after}"),
            None => format!("<img{before}{after}"),
        }
    });
    resolve_cid_images(&restored, images)
}

pub(crate) fn resolve_cid_images(html: &str, images: &[(String, String)]) -> String {
    images
        .iter()
        .fold(html.to_owned(), |html, (content_id, data_url)| {
            let pattern = format!(
                r#"cid:{}(?:@[^"'\s>]*)?(["'\s>])"#,
                regex::escape(content_id)
            );
            let regex = regex::Regex::new(&pattern).expect("regex");
            regex
                .replace_all(&html, format!("{data_url}$1").as_str())
                .into_owned()
        })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CheckCategory {
    id: String,
    label: String,
    score: i64,
    weight: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CheckFinding {
    rule_id: String,
    category: String,
    severity: String,
    title: String,
    area: String,
    fixable: bool,
    hint: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContentCheck {
    score: i64,
    grade: String,
    categories: Vec<CheckCategory>,
    findings: Vec<CheckFinding>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DraftReview {
    html: String,
    text: String,
    check: Option<ContentCheck>,
    check_error: Option<String>,
}

const NOT_IN_TEXT: [&str; 7] = [
    "redirect",
    "text-part",
    "unsubscribe-header",
    "unsubscribe-post",
    "unsubscribe-link",
    "postal-address",
    "warmup",
];
const HIDDEN_FINDINGS: [&str; 3] = ["screen-bytes", "mime-size", "shared-pool"];
const MESSAGE_CATEGORIES: [&str; 3] = ["content", "size", "rendering"];

fn message_score(categories: &[CheckCategory]) -> Option<i64> {
    let weight: i64 = categories.iter().map(|category| category.weight).sum();
    let points: i64 = categories
        .iter()
        .map(|category| category.score * category.weight)
        .sum();
    (weight > 0).then(|| (points + weight / 2) / weight)
}

fn message_grade(score: i64) -> &'static str {
    match score {
        97.. => "A+",
        90.. => "A",
        80.. => "B",
        70.. => "C",
        60.. => "D",
        _ => "F",
    }
}

fn category_label(id: &str) -> &str {
    match id {
        "authentication" => "Autenticazione del dominio",
        "content" => "Contenuto",
        "headers" => "Disiscrizione e indirizzo",
        "size" => "Peso del messaggio",
        "rendering" => "Resa nei programmi di posta",
        "reputation" => "Reputazione del mittente",
        other => other,
    }
}

fn finding_text(rule_id: &str) -> Option<&'static str> {
    Some(match rule_id {
        "dmarc-monitor" => "Il dominio non blocca ancora le email contraffatte",
        "dmarc-reports" => "Nessun rapporto DMARC",
        "client-support" => "Alcuni programmi di posta la mostrano diversa",
        "redirect" => "I link passano dal conteggio dei clic",
        "postal-address" => "Manca l'indirizzo postale",
        "warmup" => "Il mittente è in rodaggio",
        "text-part" => "Manca la versione solo testo",
        "unsubscribe-header" | "unsubscribe-post" | "unsubscribe-link" => {
            "Manca il link per disiscriversi"
        }
        _ => return None,
    })
}

fn area_label(fix_in: &str) -> &'static str {
    match fix_in {
        "message" => "testo",
        "domain" => "dominio",
        "workspace" => "impostazioni",
        _ => "invio",
    }
}

pub(crate) fn content_check(value: &Value) -> Option<ContentCheck> {
    let score = value["score"].as_i64()?;
    let categories: Vec<CheckCategory> = value["categories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|category| {
            let id = category["id"]
                .as_str()
                .filter(|id| MESSAGE_CATEGORIES.contains(id))?;
            Some(CheckCategory {
                id: id.to_owned(),
                label: category_label(id).to_owned(),
                score: category["score"].as_i64()?,
                weight: category["weight"].as_i64().unwrap_or_default(),
            })
        })
        .collect();
    let found: Vec<CheckFinding> = value["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|finding| {
            let rule_id = finding["ruleId"].as_str()?;
            let about_sender = finding["category"]
                .as_str()
                .is_some_and(|category| !MESSAGE_CATEGORIES.contains(&category));
            if about_sender || HIDDEN_FINDINGS.contains(&rule_id) {
                return None;
            }
            let title = finding_text(rule_id)
                .or_else(|| finding["title"].as_str())
                .unwrap_or(rule_id)
                .to_owned();
            let fix_in = finding["fixIn"].as_str().unwrap_or_default();
            let meta_only = finding["ruleId"].as_str() == Some("client-support")
                && finding["evidence"]["feature"].as_str() == Some("html-meta-color-scheme");
            let hint = format!(
                "{}: {} {}",
                finding["title"].as_str().unwrap_or(rule_id),
                finding["detail"].as_str().unwrap_or_default(),
                finding["fix"].as_str().unwrap_or_default(),
            );
            Some(CheckFinding {
                fixable: fix_in == "message" && !NOT_IN_TEXT.contains(&rule_id) && !meta_only,
                hint: hint.trim().to_owned(),
                rule_id: rule_id.to_owned(),
                category: finding["category"].as_str().unwrap_or_default().to_owned(),
                severity: finding["severity"].as_str().unwrap_or("info").to_owned(),
                title,
                area: area_label(finding["fixIn"].as_str().unwrap_or_default()).to_owned(),
            })
        })
        .collect();
    let rank = |severity: &str| match severity {
        "error" => 0,
        "warning" => 1,
        _ => 2,
    };
    let mut findings: Vec<CheckFinding> = Vec::new();
    for finding in found {
        let Some(known) = findings
            .iter_mut()
            .find(|known| known.title == finding.title && known.category == finding.category)
        else {
            findings.push(finding);
            continue;
        };
        if rank(&finding.severity) < rank(&known.severity) {
            known.severity = finding.severity;
        }
        if finding.fixable && known.fixable {
            known.hint = format!("{}\n{}", known.hint, finding.hint);
        } else if finding.fixable {
            known.fixable = true;
            known.hint = finding.hint;
        }
    }
    findings.sort_by_key(|finding| rank(&finding.severity));
    let (score, grade) = match message_score(&categories) {
        Some(score) => (score, message_grade(score).to_owned()),
        None => (
            score,
            value["grade"].as_str().unwrap_or_default().to_owned(),
        ),
    };
    Some(ContentCheck {
        score,
        grade,
        categories,
        findings,
    })
}

#[tauri::command]
pub(crate) async fn review_email_draft(
    app: tauri::AppHandle,
    campaign_id: String,
) -> Result<DraftReview, String> {
    let (nightmail, _) = client(&app).await?;
    let check_body = json!({ "campaignId": campaign_id });
    let preview_path = format!("/v1/campaigns/{campaign_id}/preview");
    let campaign_path = format!("/v1/campaigns/{campaign_id}");
    let (preview, check, campaign) = tokio::join!(
        nightmail.get(&preview_path),
        nightmail.call(
            reqwest::Method::POST,
            "/v1/emails/check",
            Some(&check_body),
            false
        ),
        nightmail.get(&campaign_path),
    );
    let preview = preview?;
    let attachments = campaign
        .map(|campaign| loaded_draft(&campaign).attachments)
        .unwrap_or_default();
    let images = inline_images(&nightmail, &attachments).await;
    let (check, check_error) = match check {
        Ok(value) => (content_check(&value), None),
        Err(error) => (None, Some(error)),
    };
    Ok(DraftReview {
        html: resolve_cid_images(preview["html"].as_str().unwrap_or_default(), &images),
        text: preview["text"].as_str().unwrap_or_default().to_owned(),
        check,
        check_error,
    })
}

const MAIL_CLIENTS: [(&str, &str, &str); 14] = [
    ("gmail-web", "Gmail", "Gmail"),
    ("gmail-ios", "Gmail su iPhone", "Gmail"),
    ("gmail-android", "Gmail su Android", "Gmail"),
    ("gmail-ios-non-google", "Gmail su iPhone (altri)", "Gmail"),
    (
        "gmail-android-non-google",
        "Gmail su Android (altri)",
        "Gmail",
    ),
    ("apple-mail-macos", "Mail su Mac", "Apple Mail"),
    ("apple-mail-ios", "Mail su iPhone", "Apple Mail"),
    ("outlook-web", "Outlook", "Outlook"),
    ("outlook-new-windows", "Nuovo Outlook", "Outlook"),
    ("outlook-mac", "Outlook su Mac", "Outlook"),
    ("outlook-classic-windows", "Outlook classico", "Outlook"),
    ("yahoo-web", "Yahoo", "Yahoo"),
    ("samsung-email", "Samsung", "Samsung"),
    ("aol-web", "AOL", "Altri"),
];

const MOBILE_CLIENTS: [&str; 6] = [
    "gmail-ios",
    "gmail-android",
    "gmail-ios-non-google",
    "gmail-android-non-google",
    "apple-mail-ios",
    "samsung-email",
];

fn default_device(client: &str) -> &'static str {
    if MOBILE_CLIENTS.contains(&client) {
        "mobile"
    } else {
        "desktop"
    }
}

fn client_meta(client: &str) -> Option<(&'static str, &'static str)> {
    MAIL_CLIENTS
        .iter()
        .find(|(id, _, _)| *id == client)
        .map(|(_, label, family)| (*label, *family))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClientPreview {
    client: String,
    label: String,
    family: String,
    device: String,
    theme: String,
    mobile: bool,
    html: String,
    severity: Option<String>,
    issues: Vec<String>,
    notes: Vec<String>,
    hints: Vec<String>,
}

fn feature_note(feature: &str) -> &'static str {
    match feature {
        "css-border-radius" => "Gli angoli arrotondati appaiono squadrati.",
        "css-padding" | "css-margin" => "Gli spazi interni possono cambiare.",
        "css-border" => "I bordi possono apparire diversi.",
        "css-width" | "css-max-width" | "css-height" => "Larghezze e altezze possono cambiare.",
        "css-background-color" | "css-background" => "Il colore di sfondo può non comparire.",
        "css-color" => "Alcuni colori del testo possono non comparire.",
        "css-font-size" | "css-font-weight" | "css-line-height" | "css-letter-spacing" => {
            "Dimensioni e spaziatura del testo possono cambiare."
        }
        "css-text-decoration" => "Le sottolineature possono cambiare.",
        "html-lists" => "Gli elenchi possono apparire senza pallini o con spazi diversi.",
        "html-semantics" => "La struttura dell'email può essere semplificata dal programma.",
        feature if feature.starts_with("image") || feature.starts_with("html-img") => {
            "Alcune immagini possono non comparire."
        }
        _ => "Alcuni dettagli grafici possono apparire diversi.",
    }
}

fn feature_hint(label: &str, client: &str, feature: &str) -> String {
    format!(
        "{label} ({client}) non gestisce bene {feature}: riscrivi quella parte con soluzioni supportate, così l'email resta bella anche lì"
    )
}

fn actionable_issue(issue: &Value) -> bool {
    issue["feature"]
        .as_str()
        .is_some_and(|feature| feature != "html-meta-color-scheme")
}

pub(crate) fn client_preview(
    rendered: &Value,
    linted: &Value,
    client: &str,
    device: &str,
    theme: &str,
) -> ClientPreview {
    let (label, family) = client_meta(client).unwrap_or((client, "Altri"));
    let find = |value: &Value| {
        value["previews"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|row| row["client"].as_str() == Some(client))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let rendered = find(rendered);
    let linted = find(linted);
    let issues: Vec<Value> = linted["issues"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(actionable_issue)
        .collect();
    let severity = ["error", "warning"]
        .into_iter()
        .find(|level| issues.iter().any(|issue| issue["severity"] == *level))
        .map(str::to_owned);
    let mut notes: Vec<String> = Vec::new();
    for issue in &issues {
        let note = feature_note(issue["feature"].as_str().unwrap_or_default()).to_owned();
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    let features = issues
        .iter()
        .filter_map(|issue| issue["feature"].as_str().map(str::to_owned))
        .collect();
    let hints = issues
        .iter()
        .filter_map(|issue| issue["feature"].as_str())
        .map(|feature| feature_hint(label, client, feature))
        .collect();
    ClientPreview {
        client: client.to_owned(),
        label: label.to_owned(),
        family: family.to_owned(),
        device: device.to_owned(),
        theme: theme.to_owned(),
        mobile: device == "mobile",
        hints,
        issues: features,
        html: rendered["html"].as_str().unwrap_or_default().to_owned(),
        severity,
        notes,
    }
}

fn client_request(html: &str, clients: &[&str], theme: &str, device: Option<&str>) -> Value {
    let mut body = json!({ "html": html, "clients": clients, "theme": theme });
    if let Some(device) = device {
        body["device"] = json!(device);
    }
    body
}

async fn mail_preview_bundle(
    nightmail: &Nightmail,
    campaign_id: &str,
    clients: &[&str],
    theme: &str,
    device: Option<&str>,
) -> Result<(Value, Value, Vec<(String, String)>), String> {
    let preview_path = format!("/v1/campaigns/{campaign_id}/preview");
    let campaign_path = format!("/v1/campaigns/{campaign_id}");
    let (preview, campaign) =
        tokio::join!(nightmail.get(&preview_path), nightmail.get(&campaign_path));
    let preview = preview?;
    let campaign = campaign?;
    let rendered_body = client_request(
        &mark_cid_images(preview["html"].as_str().unwrap_or_default()),
        clients,
        theme,
        device,
    );
    let linted_body = client_request(
        campaign["draft"]["html"].as_str().unwrap_or("<p></p>"),
        clients,
        theme,
        device,
    );
    let (rendered, linted) = tokio::join!(
        nightmail.post("/v1/emails/preview", &rendered_body),
        nightmail.post("/v1/emails/preview", &linted_body),
    );
    let images = inline_images(nightmail, &loaded_draft(&campaign).attachments).await;
    Ok((rendered?, linted.unwrap_or(Value::Null), images))
}

pub(crate) async fn mail_client_preview(
    nightmail: &Nightmail,
    campaign_id: &str,
    client: &str,
    device: &str,
    theme: &str,
) -> Result<ClientPreview, String> {
    if client_meta(client).is_none() {
        return Err("Programma di posta non riconosciuto.".to_owned());
    }
    if !["desktop", "mobile"].contains(&device) {
        return Err("Schermo non riconosciuto.".to_owned());
    }
    if !["light", "dark"].contains(&theme) {
        return Err("Tema non riconosciuto.".to_owned());
    }
    let (rendered, linted, images) =
        mail_preview_bundle(nightmail, campaign_id, &[client], theme, Some(device)).await?;
    let mut preview = client_preview(&rendered, &linted, client, device, theme);
    preview.html = restore_cid_images(&preview.html, &images);
    Ok(preview)
}

#[tauri::command]
pub(crate) async fn preview_email_client(
    app: tauri::AppHandle,
    campaign_id: String,
    client: String,
    device: String,
    theme: String,
) -> Result<ClientPreview, String> {
    let (nightmail, _) = crate::email_campaigns::client(&app).await?;
    mail_client_preview(&nightmail, &campaign_id, &client, &device, &theme).await
}

pub(crate) async fn mail_client_previews(
    nightmail: &Nightmail,
    campaign_id: &str,
    dark: bool,
) -> Result<Vec<ClientPreview>, String> {
    let clients: Vec<&str> = MAIL_CLIENTS.iter().map(|(client, _, _)| *client).collect();
    let theme = if dark { "dark" } else { "light" };
    let (rendered, linted, images) =
        mail_preview_bundle(nightmail, campaign_id, &clients, theme, None).await?;
    Ok(MAIL_CLIENTS
        .iter()
        .map(|(client, _, _)| {
            let mut preview =
                client_preview(&rendered, &linted, client, default_device(client), theme);
            preview.html = restore_cid_images(&preview.html, &images);
            preview
        })
        .collect())
}

#[tauri::command]
pub(crate) async fn attach_email_audience(
    app: tauri::AppHandle,
    campaign_id: String,
    audience: CampaignAudience,
) -> Result<CampaignSummary, String> {
    let (nightmail, state) = client(&app).await?;
    if state.sender.is_none() {
        return Err("Scegli il mittente in Invio Email › Impostazioni.".to_owned());
    }
    editable_campaign(&nightmail, &campaign_id).await?;
    pull_suppressions(&app, &nightmail).await?;
    let sender = sender_status(&nightmail.get("/v1/sender-score").await?);
    if let Some(problem) = sending_blocked(&sender) {
        return Err(problem);
    }
    let handle = app.clone();
    let id = campaign_id.clone();
    let count = crate::database::blocking(move || {
        let mut db = open_db(&handle)?;
        let (uploaded, database) = audience_sources(&db, &audience)?;
        let personal = personal_among(&db, &database)?;
        let recipients: Vec<(String, delivery::Kind)> = uploaded
            .into_iter()
            .map(|email| (email, delivery::Kind::Uploaded))
            .chain(database.into_iter().map(|email| {
                let kind = if personal.contains(&email) {
                    delivery::Kind::Person
                } else {
                    delivery::Kind::Institution
                };
                (email, kind)
            }))
            .collect();
        if recipients.is_empty() {
            return Err("Nessun contatto corrisponde a questi filtri.".to_owned());
        }
        delivery::enqueue(&mut db, &id, &recipients)?;
        Ok(recipients.len())
    })
    .await?;
    let mut summary = campaign_with_audience(&nightmail, &campaign_id).await?;
    summary.eligible = Some(count as i64);
    summary.skipped = None;
    summary.verdict = None;
    summary.advice = None;
    summary.plan_days = None;
    Ok(summary)
}

pub(crate) fn sending_blocked(sender: &SenderStatus) -> Option<String> {
    match sender.standing.as_deref() {
        Some("restrict") | Some("pause") => Some(
            "Nightmail ha messo in pausa gli invii dell'account per proteggere la reputazione. \
             Aspetta che il punteggio risalga prima di mandare altre campagne."
                .to_owned(),
        ),
        _ => None,
    }
}

pub(crate) fn record_attached(
    db: &Connection,
    campaign_id: &str,
    emails: &[String],
) -> Result<(), String> {
    ensure_send_log(db)?;
    let now = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
    db.execute(
        "DELETE FROM email_campaign_sends WHERE campaign_id=?1",
        params![campaign_id],
    )
    .map_err(|error| error.to_string())?;
    let mut statement = db
        .prepare(
            "INSERT OR IGNORE INTO email_campaign_sends(campaign_id,email,attached_at) VALUES(?1,?2,?3)",
        )
        .map_err(|error| error.to_string())?;
    for email in emails {
        statement
            .execute(params![campaign_id, email, now])
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

pub(crate) fn mark_launched(db: &Connection, campaign_id: &str) -> Result<(), String> {
    ensure_send_log(db)?;
    db.execute(
        "UPDATE email_campaign_sends SET launched_at=datetime('now') WHERE campaign_id=?1 AND launched_at IS NULL",
        params![campaign_id],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

pub(crate) fn forget_attached(db: &Connection, campaign_id: &str) -> Result<(), String> {
    delivery::forget(db, campaign_id)?;
    db.execute(
        "DELETE FROM email_campaign_sends WHERE campaign_id=?1 AND launched_at IS NULL",
        params![campaign_id],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

const UNSENT_STATUSES: [&str; 5] = [
    "queued",
    "canceled",
    "suppressed",
    "rejected",
    "rendering_failed",
];

fn reached_count(counts: &BTreeMap<String, i64>) -> usize {
    counts
        .iter()
        .filter(|(status, _)| !UNSENT_STATUSES.contains(&status.as_str()))
        .map(|(_, count)| (*count).max(0) as usize)
        .sum()
}

fn launched_count(db: &Connection, campaign_id: &str) -> Result<usize, String> {
    ensure_send_log(db)?;
    db.query_row(
        "SELECT COUNT(*) FROM email_campaign_sends WHERE campaign_id=?1 AND launched_at IS NOT NULL",
        params![campaign_id],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count.max(0) as usize)
    .map_err(|error| error.to_string())
}

fn release_unsent(
    db: &mut Connection,
    campaign_id: &str,
    reached: &std::collections::HashSet<String>,
) -> Result<(), String> {
    let tx = db.transaction().map_err(|error| error.to_string())?;
    let logged = {
        let mut statement = tx
            .prepare(
                "SELECT email FROM email_campaign_sends WHERE campaign_id=?1 AND launched_at IS NOT NULL",
            )
            .map_err(|error| error.to_string())?;
        statement
            .query_map(params![campaign_id], |row| row.get::<_, String>(0))
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?
    };
    for email in logged.iter().filter(|email| !reached.contains(*email)) {
        tx.execute(
            "UPDATE email_campaign_sends SET launched_at=NULL WHERE campaign_id=?1 AND email=?2",
            params![campaign_id, email],
        )
        .map_err(|error| error.to_string())?;
    }
    tx.commit().map_err(|error| error.to_string())
}

async fn reached_recipients(
    nightmail: &Nightmail,
    campaign_id: &str,
) -> Result<std::collections::HashSet<String>, String> {
    let mut reached = std::collections::HashSet::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = recipient_page(nightmail, campaign_id, None, cursor.as_deref()).await?;
        reached.extend(
            page.recipients
                .into_iter()
                .filter(|recipient| !UNSENT_STATUSES.contains(&recipient.status.as_str()))
                .map(|recipient| recipient.email),
        );
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(reached);
        }
    }
}

async fn release_canceled(
    app: &tauri::AppHandle,
    nightmail: &Nightmail,
    campaign: &CampaignSummary,
) -> Result<(), String> {
    let expected = reached_count(&campaign.counts);
    let handle = app.clone();
    let id = campaign.id.clone();
    let logged =
        crate::database::blocking(move || launched_count(&*open_db(&handle)?, &id)).await?;
    if logged <= expected {
        return Ok(());
    }
    let reached = reached_recipients(nightmail, &campaign.id).await?;
    if reached.len() < expected {
        return Ok(());
    }
    let handle = app.clone();
    let id = campaign.id.clone();
    crate::database::blocking(move || {
        let mut db = open_db(&handle)?;
        release_unsent(&mut db, &id, &reached)
    })
    .await
}

pub(crate) async fn attach_audience(
    nightmail: &Nightmail,
    campaign_id: &str,
    sources: &[(&[String], &str)],
) -> Result<CampaignSummary, String> {
    if sources.iter().all(|(emails, _)| emails.is_empty()) {
        return Err("Nessun contatto corrisponde a questi filtri.".to_owned());
    }
    let (current, _) = editable_campaign(nightmail, campaign_id).await?;
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M");
    let name = current["draft"]["name"].as_str().unwrap_or("Campagna");
    let list = nightmail
        .post(
            "/v1/lists",
            &json!({ "name": format!("{name} · {stamp}"), "description": "Creata da Database Contatti" }),
        )
        .await?;
    let list_id = list["id"]
        .as_str()
        .ok_or("Nightmail non ha restituito la lista.")?
        .to_owned();
    for (emails, evidence) in sources {
        import_emails(nightmail, &list_id, emails, evidence).await?;
    }
    let (current, revision) = editable_campaign(nightmail, campaign_id).await?;
    let mut draft = current["draft"].clone();
    draft["audience"] = json!({ "listId": list_id });
    let draft = strip_nulls(draft);
    nightmail
        .patch(
            &format!("/v1/campaigns/{campaign_id}"),
            &json!({ "revision": revision, "draft": draft }),
        )
        .await?;
    campaign_with_audience(nightmail, campaign_id).await
}

fn strip_nulls(value: Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .filter(|(_, value)| !value.is_null())
                .collect(),
        ),
        other => other,
    }
}

#[tauri::command]
pub(crate) async fn discard_email_draft(
    app: tauri::AppHandle,
    campaign_id: String,
) -> Result<(), String> {
    let (nightmail, _) = client(&app).await?;
    discard_draft(&nightmail, &campaign_id).await?;
    crate::database::blocking(move || forget_attached(&*open_db(&app)?, &campaign_id)).await
}

pub(crate) async fn discard_draft(nightmail: &Nightmail, campaign_id: &str) -> Result<(), String> {
    let campaign = nightmail
        .get(&format!("/v1/campaigns/{campaign_id}"))
        .await?;
    if campaign["state"].as_str() != Some("draft") {
        return Ok(());
    }
    nightmail
        .call(
            reqwest::Method::DELETE,
            &format!("/v1/campaigns/{campaign_id}"),
            None,
            false,
        )
        .await?;
    if let Some(list_id) = campaign["draft"]["audience"]["listId"].as_str() {
        let _ = nightmail
            .call(
                reqwest::Method::DELETE,
                &format!("/v1/lists/{list_id}"),
                None,
                false,
            )
            .await;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SenderFactor {
    key: String,
    label: String,
    score: Option<f64>,
    weight: i64,
    measured: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SenderStatus {
    warming_up: bool,
    sent: i64,
    needed: i64,
    score: Option<f64>,
    grade: Option<String>,
    estimate: Option<f64>,
    target: Option<f64>,
    daily_limit: Option<i64>,
    unlimited: bool,
    per_hour: Option<i64>,
    standing: Option<String>,
    factors: Vec<SenderFactor>,
}

fn factor_label(key: &str) -> &str {
    match key {
        "complaints" => "Segnalazioni di spam",
        "content" => "Filtro antispam",
        "bounces" => "Indirizzi inesistenti",
        "hygiene" => "Qualità della lista",
        "auth" => "Autenticazione",
        "engagement" => "Interesse dei destinatari",
        other => other,
    }
}

pub(crate) fn sender_status(value: &Value) -> SenderStatus {
    let limit = &value["limit"];
    SenderStatus {
        warming_up: value["state"].as_str() == Some("warmup"),
        sent: value["emails"]["firstEmails"].as_i64().unwrap_or_default(),
        needed: value["needed"].as_i64().unwrap_or_default(),
        score: value["score"].as_f64(),
        grade: value["grade"].as_str().map(str::to_owned),
        estimate: value["raw"].as_f64(),
        target: value["target"].as_f64(),
        daily_limit: limit["daily"].as_i64(),
        unlimited: limit["unlimited"].as_bool().unwrap_or_default(),
        per_hour: limit["marketingPerHour"].as_i64(),
        standing: value["standing"]["step"]
            .as_str()
            .filter(|step| *step != "ok")
            .map(str::to_owned),
        factors: value["factors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|factor| {
                let key = factor["key"].as_str()?;
                Some(SenderFactor {
                    key: key.to_owned(),
                    label: factor_label(key).to_owned(),
                    score: factor["score"].as_f64(),
                    weight: factor["weight"].as_i64().unwrap_or_default(),
                    measured: factor["source"].as_str() == Some("measured"),
                })
            })
            .collect(),
    }
}

#[tauri::command]
pub(crate) async fn get_sender_status(app: tauri::AppHandle) -> Result<SenderStatus, String> {
    let (nightmail, _) = client(&app).await?;
    Ok(sender_status(&nightmail.get("/v1/sender-score").await?))
}

#[tauri::command]
pub(crate) async fn send_email_campaign_test(
    app: tauri::AppHandle,
    campaign_id: String,
    to: String,
) -> Result<(), String> {
    let to = to.trim().to_lowercase();
    if !crate::parsing::is_valid_email_syntax(&to) {
        return Err("Indirizzo per la prova non valido.".to_owned());
    }
    let (nightmail, _) = client(&app).await?;
    nightmail
        .post(
            &format!("/v1/campaigns/{campaign_id}/test"),
            &json!({ "to": to }),
        )
        .await
        .map(|_| ())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CampaignPacingChoice {
    mode: String,
    #[serde(default)]
    per_day: Option<i64>,
    #[serde(default)]
    rate_share: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CampaignPacingUpdate {
    #[serde(default)]
    per_day: Option<i64>,
    #[serde(default)]
    rate_share: Option<f64>,
    #[serde(default)]
    auto_pause: Option<bool>,
}

fn validate_rate_share(rate_share: Option<f64>) -> Result<f64, String> {
    let rate = rate_share.unwrap_or(0.5);
    if !(0.05..=1.0).contains(&rate) {
        return Err("La velocità di invio deve essere tra 5% e 100%.".to_owned());
    }
    Ok(rate)
}

fn validate_per_day(per_day: i64) -> Result<i64, String> {
    if !(100..=10_000_000).contains(&per_day) {
        return Err("Il limite giornaliero deve essere tra 100 e 10.000.000.".to_owned());
    }
    Ok(per_day)
}

#[tauri::command]
pub(crate) async fn launch_email_campaign(
    app: tauri::AppHandle,
    campaign_id: String,
    pacing: Option<CampaignPacingChoice>,
) -> Result<CampaignSummary, String> {
    let (nightmail, _) = client(&app).await?;
    let (campaign, _) = editable_campaign(&nightmail, &campaign_id).await?;
    let pacing = pacing.unwrap_or(CampaignPacingChoice {
        mode: "recommended".to_owned(),
        per_day: None,
        rate_share: None,
    });
    crate::database::blocking(move || delivery::start(&*open_db(&app)?, &campaign_id, &pacing))
        .await?;
    let mut summary = campaign_summary(&campaign);
    summary.state = "preparing".to_owned();
    Ok(summary)
}

#[tauri::command]
pub(crate) async fn set_email_campaign_pacing(
    app: tauri::AppHandle,
    campaign_id: String,
    update: CampaignPacingUpdate,
) -> Result<CampaignSummary, String> {
    let mut body = serde_json::Map::new();
    if let Some(per_day) = update.per_day {
        body.insert("perDay".to_owned(), json!(validate_per_day(per_day)?));
    }
    if let Some(rate_share) = update.rate_share {
        body.insert(
            "rateShare".to_owned(),
            json!(validate_rate_share(Some(rate_share))?),
        );
    }
    if update.auto_pause == Some(false) {
        return Err("Nightmail richiede la pausa automatica per la reputazione.".to_owned());
    }
    if body.is_empty() {
        return Err("Scegli un nuovo ritmo di invio.".to_owned());
    }
    let (nightmail, _) = client(&app).await?;
    let handle = app.clone();
    let id = campaign_id.clone();
    let guided = crate::database::blocking(move || {
        delivery::set_pace(&*open_db(&handle)?, &id, update.per_day, update.rate_share)
    })
    .await?;
    if guided {
        return campaign_with_audience(&nightmail, &campaign_id).await;
    }
    nightmail
        .post(
            &format!("/v1/campaigns/{campaign_id}/pacing"),
            &Value::Object(body),
        )
        .await?;
    campaign_with_audience(&nightmail, &campaign_id).await
}

#[tauri::command]
pub(crate) async fn control_email_campaign(
    app: tauri::AppHandle,
    campaign_id: String,
    action: String,
) -> Result<CampaignSummary, String> {
    let action = match action.as_str() {
        "pause" | "resume" | "cancel" => action,
        _ => return Err("Azione non valida.".to_owned()),
    };
    let (nightmail, _) = client(&app).await?;
    if !delivery::control(&app, &nightmail, &campaign_id, &action).await? {
        nightmail
            .post(&format!("/v1/campaigns/{campaign_id}/{action}"), &json!({}))
            .await?;
    }
    campaign_with_audience(&nightmail, &campaign_id).await
}

async fn recent_campaigns(
    nightmail: &Nightmail,
    groups: &[delivery::Group],
) -> Result<Vec<CampaignSummary>, String> {
    let mut found: Vec<CampaignSummary> = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..5 {
        let mut path = format!("/v1/campaigns?limit={SYNC_PAGE_LIMIT}");
        if let Some(cursor) = &cursor {
            path.push_str(&format!("&cursor={}", urlencode(cursor)));
        }
        let page = nightmail.get(&path).await?;
        found.extend(
            page["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|campaign| campaign["archivedAt"].is_null())
                .map(campaign_summary),
        );
        cursor = page["nextCursor"].as_str().map(str::to_owned);
        let own = found
            .iter()
            .filter(|summary| !groups.iter().any(|group| group.owns(&summary.id)))
            .count();
        if cursor.is_none() || own >= 50 {
            break;
        }
    }
    Ok(found)
}

#[tauri::command]
pub(crate) async fn list_email_campaigns(
    app: tauri::AppHandle,
) -> Result<Vec<CampaignSummary>, String> {
    let (nightmail, _) = client(&app).await?;
    let handle = app.clone();
    let groups = crate::database::blocking(move || delivery::groups(&*open_db(&handle)?)).await?;
    let mut summaries = recent_campaigns(&nightmail, &groups).await?;
    let stats = futures::future::join_all(
        summaries
            .iter()
            .filter(|summary| {
                summary.state != "draft" && delivery::needs_stats(&groups, &summary.id)
            })
            .map(|summary| {
                let path = format!("/v1/campaigns/{}/stats", summary.id);
                let nightmail = nightmail.clone();
                let id = summary.id.clone();
                async move { (id, nightmail.get(&path).await) }
            }),
    )
    .await;
    for (id, result) in stats {
        if let (Ok(value), Some(summary)) = (result, summaries.iter_mut().find(|s| s.id == id)) {
            summary.stats = Some(campaign_stats(&value));
        }
    }
    let (mut summaries, results) = delivery::merge(summaries, &groups);
    let handle = app.clone();
    crate::database::blocking(move || delivery::save_results(&*open_db(&handle)?, &results))
        .await?;
    for summary in summaries
        .iter()
        .filter(|s| s.state == "canceled" && !groups.iter().any(|group| group.owns(&s.id)))
    {
        let _ = release_canceled(&app, &nightmail, summary).await;
    }
    let handle = app.clone();
    let mut guarded =
        crate::database::blocking(move || guarded_campaigns(&*open_db(&handle)?)).await?;
    let before = guarded.len();
    for summary in summaries.iter_mut() {
        if groups.iter().any(|group| group.owns(&summary.id)) {
            continue;
        }
        let Some(reason) = summary.stats.as_ref().and_then(guard_reason) else {
            continue;
        };
        summary.guard = Some(reason.to_owned());
        if guarded.contains(&summary.id) {
            continue;
        }
        if matches!(
            summary.state.as_str(),
            "sending" | "preparing" | "scheduled"
        ) && nightmail
            .post(&format!("/v1/campaigns/{}/pause", summary.id), &json!({}))
            .await
            .is_ok()
        {
            summary.state = "paused".to_owned();
            summary.pause_reason = Some(format!("Messa in pausa dall'app: {reason}"));
            guarded.insert(summary.id.clone());
        }
    }
    if guarded.len() != before {
        crate::database::blocking(move || save_guarded_campaigns(&*open_db(&app)?, &guarded))
            .await?;
    }
    Ok(summaries)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CampaignDetails {
    subject: String,
    html: String,
    categories: Vec<AreaCount>,
    areas: Vec<AreaCount>,
}

fn sorted_counts(counts: BTreeMap<String, i64>) -> Vec<AreaCount> {
    let mut groups: Vec<AreaCount> = counts
        .into_iter()
        .map(|(name, count)| AreaCount {
            name,
            count: count.max(0) as usize,
        })
        .collect();
    groups.sort_by_key(|group| std::cmp::Reverse(group.count));
    groups
}

fn campaign_breakdown(
    db: &Connection,
    campaign_id: &str,
) -> Result<(Vec<AreaCount>, Vec<AreaCount>), String> {
    ensure_send_log(db)?;
    let mut statement = db
        .prepare(
            "SELECT max(coalesce(category,'')), max(coalesce(subcategory,'')), \
             max(coalesce(nullif(regione,''),macroarea,'')) FROM contacts \
             WHERE lower(email) IN (SELECT email FROM email_campaign_sends WHERE campaign_id=?1) \
             GROUP BY lower(email)",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map(params![campaign_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|error| error.to_string())?;
    let mut categories = BTreeMap::new();
    let mut areas = BTreeMap::new();
    for row in rows {
        let (category, subcategory, area) = row.map_err(|error| error.to_string())?;
        let category = match (category.is_empty(), subcategory.is_empty()) {
            (true, _) => "Senza categoria".to_owned(),
            (false, true) => category,
            (false, false) => format!("{category} › {subcategory}"),
        };
        let area = if area.is_empty() {
            "Zona sconosciuta".to_owned()
        } else {
            area
        };
        *categories.entry(category).or_insert(0) += 1;
        *areas.entry(area).or_insert(0) += 1;
    }
    Ok((sorted_counts(categories), sorted_counts(areas)))
}

#[tauri::command]
pub(crate) async fn get_email_campaign_details(
    app: tauri::AppHandle,
    campaign_id: String,
) -> Result<CampaignDetails, String> {
    let (nightmail, _) = client(&app).await?;
    let campaign_path = format!("/v1/campaigns/{campaign_id}");
    let preview_path = format!("{campaign_path}/preview");
    let (campaign, preview) =
        tokio::join!(nightmail.get(&campaign_path), nightmail.get(&preview_path));
    let message = loaded_draft(&campaign?);
    let html = match preview {
        Ok(preview) => {
            let images = inline_images(&nightmail, &message.attachments).await;
            resolve_cid_images(preview["html"].as_str().unwrap_or_default(), &images)
        }
        Err(_) => String::new(),
    };
    let (categories, areas) =
        crate::database::blocking(move || campaign_breakdown(&*open_db(&app)?, &campaign_id))
            .await?;
    Ok(CampaignDetails {
        subject: message.subject,
        html,
        categories,
        areas,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CampaignRecipient {
    id: String,
    email: String,
    status: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CampaignRecipientPage {
    recipients: Vec<CampaignRecipient>,
    next_cursor: Option<String>,
}

async fn recipient_page(
    nightmail: &Nightmail,
    campaign_id: &str,
    status: Option<&str>,
    cursor: Option<&str>,
) -> Result<CampaignRecipientPage, String> {
    let mut path = format!(
        "/v1/emails?limit={SYNC_PAGE_LIMIT}&campaignId={}",
        urlencode(campaign_id)
    );
    for (key, value) in [("status", status), ("cursor", cursor)] {
        if let Some(value) = value {
            path.push_str(&format!("&{key}={}", urlencode(value)));
        }
    }
    let page = nightmail.get(&path).await?;
    let recipients = page["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|email| {
            Some(CampaignRecipient {
                id: email["id"].as_str()?.to_owned(),
                email: email["to"][0].as_str()?.to_lowercase(),
                status: email["status"].as_str()?.to_owned(),
            })
        })
        .collect();
    Ok(CampaignRecipientPage {
        recipients,
        next_cursor: page["nextCursor"].as_str().map(str::to_owned),
    })
}

#[tauri::command]
pub(crate) async fn list_email_campaign_recipients(
    app: tauri::AppHandle,
    campaign_id: String,
    status: Option<String>,
    cursor: Option<String>,
) -> Result<CampaignRecipientPage, String> {
    let (nightmail, _) = client(&app).await?;
    let id = campaign_id.clone();
    let mut campaigns =
        crate::database::blocking(move || delivery::lot_ids(&*open_db(&app)?, &id)).await?;
    if campaigns.is_empty() {
        campaigns.push(campaign_id);
    }
    recipients_across(&nightmail, &campaigns, status.as_deref(), cursor.as_deref()).await
}

async fn recipients_across(
    nightmail: &Nightmail,
    campaigns: &[String],
    status: Option<&str>,
    cursor: Option<&str>,
) -> Result<CampaignRecipientPage, String> {
    let (mut index, mut inner) = match cursor.and_then(|cursor| cursor.split_once('|')) {
        Some((index, inner)) => (
            index.parse().unwrap_or(0),
            Some(inner.to_owned()).filter(|inner| !inner.is_empty()),
        ),
        None => (0_usize, None),
    };
    loop {
        let Some(campaign) = campaigns.get(index) else {
            return Ok(CampaignRecipientPage {
                recipients: Vec::new(),
                next_cursor: None,
            });
        };
        let mut page = recipient_page(nightmail, campaign, status, inner.as_deref()).await?;
        page.next_cursor = match page.next_cursor {
            Some(next) => Some(format!("{index}|{next}")),
            None if index + 1 < campaigns.len() => Some(format!("{}|", index + 1)),
            None => None,
        };
        if !page.recipients.is_empty() || page.next_cursor.is_none() {
            return Ok(page);
        }
        index += 1;
        inner = None;
    }
}

pub(crate) const GUARD_MIN_ACCEPTED: i64 = 50;
const GUARDED_KEY: &str = "email_guarded_campaigns";

fn guarded_campaigns(db: &Connection) -> Result<std::collections::BTreeSet<String>, String> {
    let value: Option<String> = db
        .query_row(
            "SELECT value FROM app_settings WHERE key=?1",
            params![GUARDED_KEY],
            |row| row.get(0),
        )
        .ok();
    Ok(value
        .and_then(|value| serde_json::from_str(&value).ok())
        .unwrap_or_default())
}

fn save_guarded_campaigns(
    db: &Connection,
    ids: &std::collections::BTreeSet<String>,
) -> Result<(), String> {
    db.execute(
        "INSERT INTO app_settings(key,value,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
        params![
            GUARDED_KEY,
            serde_json::to_string(ids).map_err(|error| error.to_string())?,
            chrono::Utc::now().to_rfc3339()
        ],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

pub(crate) fn guard_reason(stats: &CampaignStats) -> Option<&'static str> {
    if stats.accepted < GUARD_MIN_ACCEPTED {
        return None;
    }
    let accepted = stats.accepted as f64;
    if stats.bounced as f64 / accepted > 0.03 {
        return Some(
            "troppi indirizzi inesistenti (oltre il 3%). Controlla la lista prima di riprendere.",
        );
    }
    if stats.complained >= 2 && stats.complained as f64 / accepted > 0.001 {
        return Some(
            "più di una persona l'ha segnata come spam. Rivedi testo e destinatari prima di riprendere.",
        );
    }
    None
}

pub(crate) async fn watch_campaigns(app: tauri::AppHandle) {
    loop {
        if client(&app).await.is_ok() {
            let _ = list_email_campaigns(app.clone()).await;
        }
        tokio::time::sleep(Duration::from_secs(15 * 60)).await;
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SuppressionSync {
    checked: usize,
    added: usize,
    pushed: usize,
}

pub(crate) fn record_suppressions(
    db: &mut Connection,
    emails: &[(String, String)],
    source: &str,
) -> Result<usize, String> {
    let tx = db.transaction().map_err(|error| error.to_string())?;
    let now = chrono::Utc::now().to_rfc3339();
    let mut added = 0;
    for (email, reason) in emails {
        let key = crate::parsing::canonicalize_email(email).to_lowercase();
        if !crate::parsing::is_valid_email_syntax(&key) {
            continue;
        }
        if crate::blacklist::is_fully_blacklisted(&tx, &key)? {
            continue;
        }
        added += tx
            .execute(
                "INSERT OR IGNORE INTO blacklist(normalized_email,source_file,imported_at,note)
                 VALUES (?1,?4,?2,?3)",
                params![key, now, reason, source],
            )
            .map_err(|error| error.to_string())?;
        if crate::address_repair::mailbox_gone(source, reason) {
            crate::address_repair::archive_contact(&tx, &key)?;
        }
        crate::blacklist::suppress_blacklisted_email(&tx, &key, source, &now)?;
    }
    tx.commit().map_err(|error| error.to_string())?;
    Ok(added)
}

fn suppression_note(reason: &str) -> String {
    match reason {
        "unsubscribed" => "Disiscritto da Nightmail".to_owned(),
        "complaint" => "Segnalata come spam su Nightmail".to_owned(),
        "hard_bounce" => "Indirizzo inesistente (bounce permanente) su Nightmail".to_owned(),
        "email_validation" => "Indirizzo non valido secondo Nightmail".to_owned(),
        "" | "suppressed" => "Bloccato da Nightmail".to_owned(),
        other => format!("Bloccato da Nightmail ({other})"),
    }
}

async fn collect_contacts(
    nightmail: &Nightmail,
    filter: &str,
    default_reason: &str,
    out: &mut Vec<(String, String)>,
) -> Result<(), String> {
    let mut cursor: Option<String> = None;
    loop {
        let mut path = format!("/v1/contacts?limit={SYNC_PAGE_LIMIT}&{filter}");
        if let Some(cursor) = &cursor {
            path.push_str(&format!("&cursor={}", urlencode(cursor)));
        }
        let page = nightmail.get(&path).await?;
        for contact in page["data"].as_array().into_iter().flatten() {
            if let Some(email) = contact["email"].as_str() {
                let reason = contact["suppressionReason"]
                    .as_str()
                    .unwrap_or(default_reason);
                out.push((email.to_owned(), suppression_note(reason)));
            }
        }
        cursor = page["nextCursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            return Ok(());
        }
    }
}

fn urlencode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub(crate) fn blacklisted_among(db: &Connection, emails: &[String]) -> Result<Vec<String>, String> {
    let mut statement = db
        .prepare_cached("SELECT 1 FROM blacklist WHERE normalized_email=?1 LIMIT 1")
        .map_err(|error| error.to_string())?;
    let mut found = Vec::new();
    for email in emails {
        let key = crate::parsing::canonicalize_email(email).to_lowercase();
        if statement
            .exists(params![key])
            .map_err(|error| error.to_string())?
        {
            found.push(email.clone());
        }
    }
    Ok(found)
}

async fn push_blacklist(app: &tauri::AppHandle, nightmail: &Nightmail) -> Result<usize, String> {
    let mut contacts: Vec<(String, String)> = Vec::new();
    for consent in ["subscribed", "unknown"] {
        let mut cursor: Option<String> = None;
        loop {
            let mut path = format!("/v1/contacts?limit={SYNC_PAGE_LIMIT}&consent={consent}");
            if let Some(cursor) = &cursor {
                path.push_str(&format!("&cursor={}", urlencode(cursor)));
            }
            let page = nightmail.get(&path).await?;
            for contact in page["data"].as_array().into_iter().flatten() {
                if let (Some(id), Some(email)) = (contact["id"].as_str(), contact["email"].as_str())
                {
                    contacts.push((id.to_owned(), email.to_owned()));
                }
            }
            cursor = page["nextCursor"].as_str().map(str::to_owned);
            if cursor.is_none() || page["data"].as_array().is_none_or(Vec::is_empty) {
                break;
            }
        }
    }
    let emails: Vec<String> = contacts.iter().map(|(_, email)| email.clone()).collect();
    let handle = app.clone();
    let blocked =
        crate::database::blocking(move || blacklisted_among(&*open_db(&handle)?, &emails)).await?;
    let mut pushed = 0;
    for (id, email) in contacts.iter().filter(|(_, email)| blocked.contains(email)) {
        nightmail
            .post(
                &format!("/v1/contacts/{id}/consent"),
                &json!({
                    "status": "unsubscribed",
                    "source": "Blacklist di Database Contatti",
                    "evidence": format!("{email} è nella blacklist locale"),
                }),
            )
            .await?;
        pushed += 1;
    }
    Ok(pushed)
}

pub(crate) async fn sync_blacklist(
    app: &tauri::AppHandle,
    nightmail: &Nightmail,
) -> Result<SuppressionSync, String> {
    let mut sync = pull_suppressions(app, nightmail).await?;
    let now = chrono::Utc::now().timestamp();
    if now - PUSHED_AT.load(std::sync::atomic::Ordering::Relaxed) > 60 * 60 {
        sync.pushed = push_blacklist(app, nightmail).await?;
        PUSHED_AT.store(now, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(sync)
}

#[tauri::command]
pub(crate) async fn sync_email_suppressions(
    app: tauri::AppHandle,
) -> Result<SuppressionSync, String> {
    let (nightmail, _) = client(&app).await?;
    sync_blacklist(&app, &nightmail).await
}

async fn pull_suppressions(
    app: &tauri::AppHandle,
    nightmail: &Nightmail,
) -> Result<SuppressionSync, String> {
    let mut emails = Vec::new();
    collect_contacts(
        nightmail,
        "consent=unsubscribed",
        "unsubscribed",
        &mut emails,
    )
    .await?;
    collect_contacts(nightmail, "suppressed=true", "suppressed", &mut emails).await?;
    let checked = emails.len();
    let handle = app.clone();
    let added = crate::database::blocking(move || {
        let mut db = open_db(&handle)?;
        record_suppressions(&mut db, &emails, "nightmail")
    })
    .await?;
    Ok(SuppressionSync {
        checked,
        added,
        pushed: 0,
    })
}

#[cfg(test)]
mod live_tests {
    use super::*;

    fn live_client() -> Option<Nightmail> {
        Nightmail::new(base_url(), env_key()?).ok()
    }

    #[tokio::test]
    #[ignore = "usa OpenCode e una copia del database reale indicata da DATABASE_CONTATTI_COPY"]
    async fn campaign_agent_live_on_database_copy() {
        let path = std::env::var("DATABASE_CONTATTI_COPY").expect("DATABASE_CONTATTI_COPY");
        let db = Connection::open(path).expect("database");
        let taxonomy = crate::lead_ai::target_taxonomy(crate::lead_ai::load_taxonomy(&db).unwrap());
        let request = std::env::var("CAMPAIGN_REQUEST").unwrap_or_else(|_| {
            "voglio mandare email a tutte le proloco italiane tranne il sud e isole".to_owned()
        });
        let model = std::env::var("CAMPAIGN_MODEL").unwrap_or_default();
        let effort = std::env::var("CAMPAIGN_EFFORT").ok();
        let message = std::env::var("CAMPAIGN_MESSAGE").ok();
        let started = std::time::Instant::now();
        let plan = plan_campaign(
            &taxonomy,
            "Sergio Procopio",
            PlanInput {
                request: &request,
                message: message.as_deref(),
                keep_layout: message.is_some(),
                recipients: None,
                combine: false,
                audience: None,
            },
            &model,
            effort.as_deref(),
        )
        .await
        .expect("piano");
        println!("tempo: {:.1}s", started.elapsed().as_secs_f64());
        println!("{}", serde_json::to_string_pretty(&plan).unwrap());
        let preview = preview_audience(&db, &plan.audience).unwrap();
        println!("{}", serde_json::to_string_pretty(&preview).unwrap());
        let group = &plan.audience.groups[0];
        assert_eq!(group.subcategory.include, vec!["Pro Loco"]);
        let mut excluded = group.macroarea.exclude.clone();
        excluded.sort();
        assert_eq!(excluded, vec!["Isole", "Sud"]);
        assert!(!group.exclude_unknown_area);
        assert!(preview.total > 0);
        assert!(
            preview
                .by_area
                .iter()
                .all(|area| area.name != "Sud" && area.name != "Isole")
        );
    }

    #[tokio::test]
    #[ignore = "usa OpenCode: l'IA deve riconoscere il tipo di contatto"]
    async fn personal_contacts_are_understood_live() {
        let model = std::env::var("CAMPAIGN_MODEL").unwrap_or_default();
        let taxonomy: crate::lead_ai::Taxonomy = vec![
            (
                "Turismo e promozione territoriale".to_owned(),
                vec!["Pro Loco".to_owned()],
            ),
            ("Religione".to_owned(), vec!["Parrocchie".to_owned()]),
        ];
        let list = Some(RecipientList {
            id: "l1".to_owned(),
            name: "elenco.csv".to_owned(),
            skip_recent: true,
        });
        let empty = CampaignAudience {
            groups: vec![AudienceGroup::default()],
            list: list.clone(),
            combine: true,
            include_pec: false,
            include_recent: false,
        };
        let mut filtered = empty.clone();
        filtered.groups[0].subcategory.include = vec!["Parrocchie".to_owned()];
        let request = "aggiungi anche quelli con tipo di contatto personale";
        let (from_list, from_filters, plan) = tokio::join!(
            change_audience(&taxonomy, &empty, "", request, &model, None),
            change_audience(&taxonomy, &filtered, "Parrocchie", request, &model, None),
            plan_campaign(
                &taxonomy,
                "Il mittente",
                PlanInput {
                    request: "contatti personali; parrocchie",
                    message: Some("<p>Buon Natale</p>"),
                    keep_layout: true,
                    recipients: list,
                    combine: true,
                    audience: None,
                },
                &model,
                None,
            )
        );
        let only_personal = |group: &AudienceGroup| {
            group.contact_kind.include == ["personale"]
                && group.category.is_empty()
                && group.subcategory.is_empty()
        };
        let from_list = from_list.expect("aggiunta all'elenco").audience;
        println!("{}", audience_description(&from_list));
        assert_eq!(from_list.groups.len(), 1);
        assert!(only_personal(&from_list.groups[0]));
        for audience in [
            from_filters.expect("aggiunta ai filtri").audience,
            plan.expect("piano").audience,
        ] {
            println!("{}", audience_description(&audience));
            assert_eq!(audience.groups.len(), 2);
            assert!(audience.groups.iter().any(only_personal));
            assert!(
                audience
                    .groups
                    .iter()
                    .any(|group| group.contact_kind.is_empty() && group.has_filters())
            );
        }
    }

    #[tokio::test]
    #[ignore = "usa OpenCode: il ritocco per il voto deve restare piccolo"]
    async fn score_retouch_stays_small_live() {
        let model = std::env::var("CAMPAIGN_MODEL").unwrap_or_default();
        let provider = OpenCodeProvider::new(&model, None, model_timeout(None)).expect("IA");
        let html = r##"<h1 style="color:#8a1c1c">Concerto di Natale</h1><p>Gentili amici, vi aspettiamo sabato sera nella chiesa di San Francesco per il nostro concerto.</p><section style="background-color:#faf7f0;padding:24px;border-radius:16px"><p>Ingresso libero, posti limitati.</p></section><a data-button href="https://example.com" style="background-color:#8a1c1c;color:#ffffff;border-radius:8px">Prenota</a><p>Cordiali saluti</p>"##;
        let input = RevisionInput {
            subject: "Concerto di Natale".to_owned(),
            preview_text: "Vi aspettiamo sabato".to_owned(),
            html: html.to_owned(),
            images: Vec::new(),
            instruction: String::new(),
            problems: vec![
                "Some clients need a fallback: css-border-radius is not supported by Outlook. Remove it or provide a fallback.".to_owned(),
            ],
            polish: false,
            audience: String::new(),
            campaign_id: None,
        };
        let revision = revise(&provider, &input, &RevisionContext::default(), None)
            .await
            .expect("ritocco");
        println!("{}\n{:?}", revision.html, revision.changes);
        assert_eq!(html_words(&revision.html), html_words(html));
        assert_eq!(revision.subject, input.subject);
        assert!(!revision.html.contains("border-radius"));
        assert!(revision.html.contains("background-color:#faf7f0"));
    }

    #[tokio::test]
    #[ignore = "usa OpenCode e Nightmail: l'HTML scritto dall'IA deve essere accettato"]
    async fn ai_block_html_is_accepted_by_nightmail() {
        let nightmail = live_client().expect("NIGHTMAIL_API_KEY");
        let model = std::env::var("CAMPAIGN_MODEL").unwrap_or_default();
        let taxonomy: crate::lead_ai::Taxonomy = vec![(
            "Turismo e promozione territoriale".to_owned(),
            vec!["Pro Loco".to_owned()],
        )];
        let message = std::env::var("CAMPAIGN_MESSAGE").ok();
        let plan = plan_campaign(
            &taxonomy,
            "Sergio Procopio",
            PlanInput {
                request: "manda alle Pro Loco del nord la presentazione del nuovo spettacolo teatrale, link sergioprocopio.it",
                message: message.as_deref(),
                keep_layout: false,
                recipients: None,
                combine: false,
                audience: None,
            },
            &model,
            None,
        )
        .await
        .expect("piano");
        println!("{}", plan.html);
        let sender = Sender {
            email: std::env::var("NIGHTMAIL_LIVE_FROM").expect("NIGHTMAIL_LIVE_FROM"),
            name: "Sergio Procopio".to_owned(),
        };
        let content = |subject: &str, preview: &str, html: &str| CampaignContent {
            name: "Prova HTML IA".to_owned(),
            subject: subject.to_owned(),
            preview_text: preview.to_owned(),
            html: campaign_html(html),
            attachments: Vec::new(),
        };
        let saved = save_draft(
            &nightmail,
            Some(&sender),
            None,
            &content(&plan.subject, &plan.preview_text, &plan.html),
        )
        .await
        .expect("HTML della bozza accettato");
        let id = saved.id.expect("id");
        let input = RevisionInput {
            subject: plan.subject.clone(),
            preview_text: plan.preview_text.clone(),
            html: plan.html.clone(),
            images: Vec::new(),
            instruction: "Rendila più bella, con colori eleganti e un pulsante".to_owned(),
            problems: Vec::new(),
            polish: false,
            audience: String::new(),
            campaign_id: Some(id.clone()),
        };
        let provider = OpenCodeProvider::new(&model, None, model_timeout(None)).expect("IA");
        let answer = complete_with_retry_detailed(
            &provider,
            InferenceRequest {
                system_prompt: PLANNER_SYSTEM.to_owned(),
                user_prompt: revision_prompt(&input, &RevisionContext::default()),
            },
            2,
        )
        .await
        .expect("revisione");
        let revision =
            parse_revision(&json_answer(&answer).expect("json"), &input).expect("modifiche");
        println!("{}\n{:?}", revision.html, revision.changes);
        let result = save_draft(
            &nightmail,
            Some(&sender),
            Some(&id),
            &content(&revision.subject, &revision.preview_text, &revision.html),
        )
        .await;
        let check = nightmail
            .call(
                reqwest::Method::POST,
                "/v1/emails/check",
                Some(&json!({ "campaignId": id })),
                false,
            )
            .await
            .ok()
            .and_then(|value| content_check(&value));
        println!("{check:#?}");
        let clients = mail_client_previews(&nightmail, &id, true).await;
        if let Ok(clients) = &clients {
            for preview in clients {
                println!(
                    "{} {} {:?} {:?}",
                    preview.label,
                    preview.html.len(),
                    preview.severity,
                    preview.notes
                );
            }
        }
        discard_draft(&nightmail, &id)
            .await
            .expect("bozza eliminata");
        let clients = clients.expect("anteprime per programma");
        assert!(
            clients
                .iter()
                .filter(|preview| !preview.html.is_empty())
                .count()
                >= 7
        );
        result.expect("HTML rivisto accettato");
        assert!(revision.html.contains("<section") || revision.html.contains("style="));
    }

    #[tokio::test]
    #[ignore = "chiama Nightmail con NIGHTMAIL_API_KEY e indirizzi simulatori"]
    async fn nightmail_live_draft_with_simulator_audience() {
        let nightmail = live_client().expect("NIGHTMAIL_API_KEY");
        let sender_email = std::env::var("NIGHTMAIL_LIVE_FROM").expect("NIGHTMAIL_LIVE_FROM");
        let test_to = std::env::var("NIGHTMAIL_LIVE_TEST_TO").expect("NIGHTMAIL_LIVE_TEST_TO");
        let sender = Sender {
            email: sender_email,
            name: "Database Contatti".to_owned(),
        };
        let emails: Vec<String> = ["success", "bounce", "complaint", "ooto", "suppressionlist"]
            .map(|local| format!("{local}@simulator.amazonses.com"))
            .to_vec();
        let content = CampaignContent {
            name: "Prova automatica simulatori".to_owned(),
            subject: "Prova del collegamento con il database contatti".to_owned(),
            preview_text: "Nessuna azione richiesta".to_owned(),
            html: campaign_html(
                "<section style=\"background-color:#f3efe6;padding:24px\"><h1>Prova</h1><p>Buongiorno,</p><p>questa è una prova automatica dell'invio campagne, nessuna azione richiesta. Serve soltanto a controllare che bozza, anteprima e voto funzionino come previsto.</p><p>Grazie</p></section>",
            ),
            attachments: Vec::new(),
        };
        let saved = save_draft(&nightmail, Some(&sender), None, &content)
            .await
            .expect("bozza salvata");
        let id = saved.id.expect("id bozza");
        let updated = save_draft(&nightmail, Some(&sender), Some(&id), &content)
            .await
            .expect("bozza aggiornata");
        assert_eq!(updated.id.as_deref(), Some(id.as_str()));
        let check = nightmail
            .call(
                reqwest::Method::POST,
                "/v1/emails/check",
                Some(&json!({ "campaignId": id })),
                false,
            )
            .await
            .expect("controllo");
        let check = content_check(&check).expect("punteggio");
        println!("{check:#?}");
        assert!(check.score > 0);
        let preview = nightmail
            .get(&format!("/v1/campaigns/{id}/preview"))
            .await
            .expect("anteprima");
        assert!(preview["html"].as_str().unwrap().contains("Unsubscribe"));
        let summary = attach_audience(&nightmail, &id, &[(&emails, CONSENT_EVIDENCE)])
            .await
            .expect("destinatari collegati");
        println!("{summary:#?}");
        assert_eq!(summary.state, "draft");
        assert!(summary.eligible.unwrap_or_default() >= 1);
        nightmail
            .post(
                &format!("/v1/campaigns/{}/test", summary.id),
                &json!({ "to": test_to }),
            )
            .await
            .expect("prova inviata");
        let listed = nightmail
            .get("/v1/campaigns?limit=50")
            .await
            .expect("elenco");
        assert!(
            listed["data"]
                .as_array()
                .unwrap()
                .iter()
                .any(|campaign| campaign["id"] == summary.id.as_str())
        );

        discard_draft(&nightmail, &summary.id)
            .await
            .expect("bozza eliminata");
        let status = sender_status(
            &nightmail
                .get("/v1/sender-score")
                .await
                .expect("punteggio mittente"),
        );
        println!("{status:#?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taxonomy() -> crate::lead_ai::Taxonomy {
        vec![
            (
                "Turismo e promozione territoriale".to_owned(),
                vec!["Pro Loco".to_owned(), "Ufficio turistico".to_owned()],
            ),
            ("Cultura".to_owned(), vec!["Teatro".to_owned()]),
            ("Enti religiosi".to_owned(), vec!["Salesiani".to_owned()]),
            ("Istruzione".to_owned(), vec!["Primaria".to_owned()]),
        ]
    }

    #[test]
    fn sending_stops_when_nightmail_restricts_the_account() {
        let mut sender = SenderStatus::default();
        assert!(sending_blocked(&sender).is_none());
        sender.standing = Some("warn".to_owned());
        assert!(sending_blocked(&sender).is_none());
        sender.standing = Some("restrict".to_owned());
        assert!(sending_blocked(&sender).is_some());
    }

    #[test]
    fn guard_pauses_on_bounces_or_repeated_complaints() {
        let stats = |accepted, bounced, complained| CampaignStats {
            accepted,
            bounced,
            complained,
            ..CampaignStats::default()
        };
        assert!(guard_reason(&stats(40, 20, 0)).is_none());
        assert!(guard_reason(&stats(100, 3, 1)).is_none());
        assert!(guard_reason(&stats(100, 4, 0)).is_some());
        assert!(guard_reason(&stats(500, 0, 2)).is_some());
    }

    #[test]
    fn recently_mailed_contacts_are_left_out_for_a_month() {
        let db = crate::test_support::migrated_db();
        ensure_send_log(&db).unwrap();
        record_attached(&db, "c1", &["x@example.it".to_owned()]).unwrap();
        let launched = |db: &Connection| -> i64 {
            db.query_row(
                "SELECT count(*) FROM email_campaign_sends WHERE launched_at IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(launched(&db), 0);
        mark_launched(&db, "c1").unwrap();
        assert_eq!(launched(&db), 1);
        record_attached(&db, "c2", &["y@example.it".to_owned()]).unwrap();
        forget_attached(&db, "c2").unwrap();
        forget_attached(&db, "c1").unwrap();
        let rows: i64 = db
            .query_row("SELECT count(*) FROM email_campaign_sends", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(rows, 1);
        db.execute(
            "INSERT INTO contacts(id,email,email_local_part,email_domain,email_tld,status,
                validation_notes,source_file,category)
             VALUES('x','X@example.it','x','example','.it','valid','[]','f.csv','Istruzione')",
            [],
        )
        .unwrap();
        let skipping = preview_audience(&db, &CampaignAudience::default()).unwrap();
        assert_eq!((skipping.total, skipping.recently_mailed), (0, 1));
        let everyone = CampaignAudience {
            include_recent: true,
            ..CampaignAudience::default()
        };
        let all = preview_audience(&db, &everyone).unwrap();
        assert_eq!((all.total, all.recently_mailed), (1, 1));
        assert_eq!(audience_emails(&db, &everyone).unwrap(), ["x@example.it"]);
    }

    #[test]
    fn client_previews_report_rendering_issues() {
        let rendered = json!({ "previews": [
            { "client": "gmail-web", "html": "<html>g</html>", "issues": [] },
            { "client": "apple-mail-ios", "html": "<html>i</html>", "issues": [] },
            { "client": "outlook-classic-windows", "html": "", "issues": [] }
        ]});
        let linted = json!({ "previews": [
            { "client": "gmail-web", "html": "", "issues": [
                { "feature": "html-semantics", "clients": ["gmail-web"], "severity": "warning" },
                { "feature": "html-meta-color-scheme", "clients": ["gmail-web"], "severity": "warning" }
            ]},
            { "client": "apple-mail-ios", "html": "", "issues": [] },
            { "client": "outlook-classic-windows", "html": "", "issues": [
                { "feature": "css-border-radius", "clients": [], "severity": "error" },
                { "feature": "css-padding", "clients": [], "severity": "warning" },
                { "feature": "css-margin", "clients": [], "severity": "warning" }
            ]}
        ]});
        let gmail = client_preview(&rendered, &linted, "gmail-web", "desktop", "light");
        assert_eq!(
            (gmail.html.as_str(), gmail.severity.clone()),
            ("<html>g</html>", Some("warning".to_owned()))
        );
        assert_eq!(gmail.issues, vec!["html-semantics"]);
        let outlook = client_preview(
            &rendered,
            &linted,
            "outlook-classic-windows",
            "desktop",
            "light",
        );
        assert_eq!(outlook.severity.as_deref(), Some("error"));
        assert_eq!(
            outlook.notes,
            vec![
                "Gli angoli arrotondati appaiono squadrati.".to_owned(),
                "Gli spazi interni possono cambiare.".to_owned()
            ]
        );
        let ios = client_preview(&rendered, &linted, "apple-mail-ios", "mobile", "dark");
        assert!(ios.mobile);
        assert_eq!(ios.theme, "dark");
    }

    #[test]
    fn unsupported_styles_are_rewritten_for_nightmail() {
        assert_eq!(
            safe_styles(r#"<hr style="border:none;border-top:2px solid #d4af37;margin:24px 0">"#),
            r#"<hr style="border-style:none;border-top-width:2px;border-top-style:solid;border-top-color:#d4af37">"#
        );
        assert_eq!(
            safe_styles(
                r#"<p style="text-align:center;font-family:Georgia;font-size:60px;font-weight:bold">a</p>"#
            ),
            r#"<p style="font-size:48px;font-weight:700">a</p>"#
        );
        assert_eq!(safe_styles(r#"<p style="margin:0">a</p>"#), "<p>a</p>");
        assert_eq!(
            safe_styles(r#"<section style="border-width:0 0 0 4px;border-radius:8px 8px 0 0">"#),
            r#"<section style="border-top-width:0px;border-right-width:0px;border-bottom-width:0px;border-left-width:4px;border-radius:8px">"#
        );
        assert_eq!(
            safe_styles(
                r#"<section style="padding:24px 80px;border-radius:30px;background:#faf7f0;background-image:url(x)">"#
            ),
            r#"<section style="padding:24px 64px;border-radius:24px;background-color:#faf7f0">"#
        );
        let kept = r#"<a data-button href="https://example.com" style="background-color:#8a1c1c;color:#ffffff;border-radius:6px;padding:12px 24px">Vai</a>"#;
        assert_eq!(safe_styles(kept), kept);
        assert!(campaign_html(r#"<hr style="margin:4px">"#).starts_with("<hr>"));
        assert_eq!(
            safe_styles(
                r#"<p align="center"><a data-button href="https://example.com" align="center">Vai</a></p><p>Ciao <strong style="color:#000">Sergio</strong> <a href="https://example.com" style="color:#8a1c1c">sito</a></p>"#
            ),
            r#"<a data-button href="https://example.com" align="center">Vai</a><p>Ciao <strong>Sergio</strong> <a href="https://example.com" style="color:#8a1c1c">sito</a></p>"#
        );
    }

    #[test]
    fn style_values_are_normalised_before_nightmail_sees_them() {
        for (style, expected) in [
            ("color:RGB(192, 0, 0)", "color:#c00000"),
            ("color:rgba(0,0,0,.5)", "color:#808080"),
            (
                "color:#ABC;background:White",
                "color:#aabbcc;background-color:#ffffff",
            ),
            ("color:inherit;background-color:transparent", ""),
            ("line-height:normal;letter-spacing:normal", ""),
            (
                "font-size:20px;line-height:30px",
                "font-size:20px;line-height:1.5",
            ),
            ("line-height:160%", "line-height:1.6"),
            ("line-height:0.4", "line-height:1"),
            ("line-height:4.17", "line-height:2"),
            ("letter-spacing:-0.5px", ""),
            ("letter-spacing:0.1em", "letter-spacing:1.6px"),
            (
                "text-decoration:underline solid rgb(0, 0, 0)",
                "text-decoration:underline",
            ),
            ("width:auto;height:50%", ""),
            ("width:100%;height:12.4px", "width:100%;height:12px"),
            ("font-size:15.6px", "font-size:16px"),
            ("color:#000000;color:#ffffff", "color:#ffffff"),
            (
                "border:medium solid rgb(1, 2, 3)",
                "border-width:2px;border-style:solid;border-color:#010203",
            ),
            ("border-color:currentcolor", ""),
        ] {
            assert_eq!(safe_style(style), expected, "{style}");
            assert_eq!(safe_style(expected), expected, "{style}");
        }
    }

    #[test]
    fn refused_styles_are_dropped_only_where_nightmail_complains() {
        let error = "Nightmail: Invalid style value on <p>. Email content is block HTML; call getContentGuide in MCP or GET /v1/campaign-content-guide for the vocabulary. (CAMPAIGN_CONTENT_INVALID)";
        let html = r##"<h1 style="line-height:1.2">A</h1><p align="center" style="color:#c00000;line-height:1.6">B</p><pre style="line-height:1">C</pre>"##;
        let plain = relaxed_html(html, error).unwrap();
        assert_eq!(
            plain,
            r##"<h1 style="line-height:1.2">A</h1><p align="center" style="color:#c00000">B</p><pre style="line-height:1">C</pre>"##
        );
        let bare = relaxed_html(&plain, error).unwrap();
        assert!(bare.contains(r#"<p align="center">B</p>"#), "{bare}");
        assert_eq!(relaxed_html(&bare, error), None);
        assert_eq!(
            relaxed_html(
                html,
                "Nightmail: Unsupported <table> in campaign content. (CAMPAIGN_CONTENT_INVALID)"
            ),
            None
        );
        assert_eq!(
            relaxed_html(
                r##"<p>Ciao <span style="color:#db2777">a colori</span></p>"##,
                "Nightmail: Invalid style value on <span>. (CAMPAIGN_CONTENT_INVALID)"
            )
            .as_deref(),
            Some("<p>Ciao a colori</p>")
        );
        let shown = content_problem(error);
        assert!(shown.contains("Invalid style value on <p>."), "{shown}");
        assert!(!shown.contains("getContentGuide"), "{shown}");
    }

    pub(super) async fn paged_server<const N: usize>(
        answers: [&'static str; N],
    ) -> (Nightmail, tokio::task::JoinHandle<Vec<String>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut targets: Vec<String> = Vec::new();
            for answer in answers {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    let mut chunk = [0_u8; 4096];
                    let read = socket.read(&mut chunk).await.unwrap();
                    assert!(read > 0);
                    request.extend_from_slice(&chunk[..read]);
                }
                let text = String::from_utf8(request).unwrap();
                targets.push(text.split_whitespace().nth(1).unwrap().to_owned());
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                            answer.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
            }
            targets
        });
        (Nightmail::new(base, "chiave".to_owned()).unwrap(), server)
    }

    #[tokio::test]
    async fn contact_sync_follows_pages_within_the_nightmail_limit() {
        let (nightmail, server) = paged_server([
            r#"{"data":[{"email":"a@example.it"}],"nextCursor":"p/2"}"#,
            r#"{"data":[{"email":"b@example.it"}],"nextCursor":null}"#,
        ])
        .await;
        let mut found = Vec::new();
        collect_contacts(&nightmail, "suppressed=true", "suppressed", &mut found)
            .await
            .unwrap();
        let emails: Vec<&str> = found.iter().map(|(email, _)| email.as_str()).collect();
        assert_eq!(emails, ["a@example.it", "b@example.it"]);
        assert_eq!(
            server.await.unwrap(),
            [
                "/v1/contacts?limit=100&suppressed=true",
                "/v1/contacts?limit=100&suppressed=true&cursor=p%2F2",
            ]
        );
    }

    #[tokio::test]
    async fn canceled_campaign_frees_only_who_received_nothing() {
        let (nightmail, server) = paged_server([
            r#"{"data":[{"id":"1","to":["A@example.it"],"status":"delivered"},{"id":"2","to":["b@example.it"],"status":"canceled"}],"nextCursor":"p2"}"#,
            r#"{"data":[{"id":"3","to":["c@example.it"],"status":"bounced"}],"nextCursor":null}"#,
        ])
        .await;
        let reached = reached_recipients(&nightmail, "c1").await.unwrap();
        assert_eq!(
            server.await.unwrap(),
            [
                "/v1/emails?limit=100&campaignId=c1",
                "/v1/emails?limit=100&campaignId=c1&cursor=p2",
            ]
        );
        let mut db = crate::test_support::migrated_db();
        let all = ["a", "b", "c", "d"].map(|name| format!("{name}@example.it"));
        for campaign in ["c1", "c2"] {
            record_attached(&db, campaign, &all).unwrap();
            mark_launched(&db, campaign).unwrap();
        }
        release_unsent(&mut db, "c1", &reached).unwrap();
        assert_eq!(launched_count(&db, "c1").unwrap(), 2);
        assert_eq!(launched_count(&db, "c2").unwrap(), 4);
        let counts = BTreeMap::from([
            ("delivered".to_owned(), 1),
            ("bounced".to_owned(), 1),
            ("canceled".to_owned(), 1),
        ]);
        assert_eq!(reached_count(&counts), 2);
    }

    #[test]
    fn campaign_breakdown_groups_recipients_even_after_cancellation() {
        let mut db = crate::test_support::migrated_db();
        for (email, region) in [
            ("a@example.it", "Lazio"),
            ("b@example.it", "Lazio"),
            ("c@example.it", ""),
        ] {
            db.execute(
                "INSERT INTO contacts(id,email,email_local_part,email_domain,email_tld,status,validation_notes,source_file,category,regione) \
                 VALUES(?1,?1,'x','example','.it','valid','[]','f.txt','Cultura',?2)",
                params![email, region],
            )
            .unwrap();
        }
        let sent = ["a", "b", "c"].map(|name| format!("{name}@example.it"));
        record_attached(&db, "c1", &sent).unwrap();
        mark_launched(&db, "c1").unwrap();
        release_unsent(&mut db, "c1", &std::collections::HashSet::new()).unwrap();
        let (categories, areas) = campaign_breakdown(&db, "c1").unwrap();
        let flat = |groups: Vec<AreaCount>| -> Vec<(String, usize)> {
            groups.into_iter().map(|g| (g.name, g.count)).collect()
        };
        assert_eq!(flat(categories), [("Cultura".to_owned(), 3)]);
        assert_eq!(
            flat(areas),
            [("Lazio".to_owned(), 2), ("Zona sconosciuta".to_owned(), 1)]
        );
    }

    #[test]
    fn waiting_campaigns_explain_themselves() {
        let summary = campaign_summary(&json!({
            "delivery": { "waiting": { "reason": "hosted_daily_quota", "until": "x" } }
        }));
        assert_eq!(
            summary.waiting.as_deref(),
            Some("Limite giornaliero raggiunto")
        );
    }

    #[tokio::test]
    async fn a_refused_style_does_not_stop_the_draft() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut bodies: Vec<String> = Vec::new();
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let body = loop {
                    let mut chunk = [0_u8; 4096];
                    let read = socket.read(&mut chunk).await.unwrap();
                    assert!(read > 0);
                    request.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length: usize = head
                        .lines()
                        .filter_map(|line| line.split_once(':'))
                        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                        .map(|(_, value)| value.trim().parse().unwrap())
                        .unwrap();
                    if body.len() >= length {
                        break body.to_owned();
                    }
                };
                let refused = body.contains("line-height");
                bodies.push(body);
                let (status, answer) = if refused {
                    (
                        "422 Unprocessable Entity",
                        r#"{"error":{"code":"CAMPAIGN_CONTENT_INVALID","message":"Invalid style value on <p>. Email content is block HTML"}}"#,
                    )
                } else {
                    ("201 Created", r#"{"id":"c1","revision":1}"#)
                };
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                            answer.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                if !refused {
                    return bodies;
                }
            }
        });
        let nightmail = Nightmail::new(base, "chiave".to_owned()).unwrap();
        let content = CampaignContent {
            name: "Auguri".to_owned(),
            subject: "Auguri".to_owned(),
            preview_text: String::new(),
            html: r##"<p style="color:#c00000;line-height:1.6">Buon Natale</p>"##.to_owned(),
            attachments: Vec::new(),
        };
        let saved = save_draft(&nightmail, None, None, &content).await.unwrap();
        assert_eq!(saved.id.as_deref(), Some("c1"));
        assert_eq!(saved.content_error, None);
        let bodies = server.await.unwrap();
        assert_eq!(bodies.len(), 2);
        assert!(bodies[1].contains("color:#c00000"), "{}", bodies[1]);
        assert!(bodies[1].contains("Buon Natale"), "{}", bodies[1]);
    }

    #[test]
    fn personal_contacts_can_be_added_to_an_uploaded_list() {
        let list = RecipientList {
            id: "l1".to_owned(),
            name: "elenco.csv".to_owned(),
            skip_recent: true,
        };
        let current = CampaignAudience {
            groups: vec![AudienceGroup::default()],
            list: Some(list),
            combine: true,
            include_pec: false,
            include_recent: false,
        };
        let request = "aggiungi anche quelli con tipo di contatto personale";
        let prompt = audience_change_prompt(&taxonomy(), &current, "", request).unwrap();
        assert!(prompt.contains("Tipi di contatto: istituzionale, personale, non_determinato"));
        assert!(
            prompt.contains("\"contactKind\": {\"include\": []"),
            "{prompt}"
        );
        assert!(prompt.contains("elenco caricato «elenco.csv»"));
        assert!(audience_prompt(&taxonomy(), request).contains("Tipi di contatto: istituzionale"));

        let answer =
            json!({ "groups": [{ "contactKind": { "include": ["Personale", "amici"] } }] });
        let next = parse_audience_change(&answer, &taxonomy(), &current);
        assert_eq!(next.groups[0].contact_kind.include, vec!["personale"]);
        assert_eq!(unchanged_audience(&current, &next), None);
        assert_eq!(
            audience_description(&next),
            "Elenco caricato: elenco.csv; Contatti personali"
        );

        for combine in [true, false] {
            let current = CampaignAudience {
                combine,
                include_pec: false,
                include_recent: false,
                ..current.clone()
            };
            let next = parse_audience_change(&json!({ "groups": [{}] }), &taxonomy(), &current);
            let problem = unchanged_audience(&current, &next).unwrap();
            assert!(problem.contains("contatti personali"), "{problem}");
        }
    }

    #[test]
    fn personal_contacts_are_selected_and_counted() {
        let db = seeded_db();
        db.execute(
            "UPDATE contacts SET contact_kind='personale', classification_state='not_applicable' \
             WHERE email='teatro@x.it'",
            [],
        )
        .unwrap();
        let mut audience = pro_loco_group();
        assert_eq!(preview_audience(&db, &audience).unwrap().personal, 0);
        audience.groups.push(AudienceGroup {
            contact_kind: Selection {
                include: vec!["personale".to_owned()],
                exclude: Vec::new(),
            },
            ..AudienceGroup::default()
        });
        let emails = audience_emails(&db, &audience).unwrap();
        assert_eq!(emails.len(), 6);
        assert!(emails.contains(&"teatro@x.it".to_owned()));
        assert_eq!(preview_audience(&db, &audience).unwrap().personal, 1);
        assert_eq!(
            personal_among(&db, &emails).unwrap(),
            std::collections::HashSet::from(["teatro@x.it".to_owned()])
        );
        audience.groups.remove(0);
        assert_eq!(
            audience_emails(&db, &audience).unwrap(),
            vec!["teatro@x.it"]
        );
    }

    #[test]
    fn plan_keeps_south_and_islands_as_exclusions() {
        let answer = json!({
            "groups": [{
                "subcategory": { "include": ["pro loco"], "exclude": [] },
                "macroarea": { "include": [], "exclude": ["sud", "Isole"] },
                "regione": { "include": ["Atlantide"], "exclude": [] },
                "includeUnknownArea": false,
                "excludeUnknownArea": false
            }],
            "name": "Pro Loco centro-nord",
            "subject": "Una proposta per la vostra Pro Loco",
            "body": "Buongiorno,\n\nvi scrivo per…",
            "summary": "Tutte le Pro Loco del Nord e del Centro"
        });
        let plan = parse_campaign_plan(&answer, &taxonomy(), "richiesta");
        let group = &plan.audience.groups[0];
        assert_eq!(group.subcategory.include, vec!["Pro Loco"]);
        assert!(group.macroarea.include.is_empty());
        assert_eq!(group.macroarea.exclude, vec!["Sud", "Isole"]);
        assert!(group.regione.is_empty());
        assert!(!group.include_unknown_area);
        assert!(!group.exclude_unknown_area);
        assert_eq!(plan.subject, "Una proposta per la vostra Pro Loco");
    }

    #[test]
    fn formatted_proposals_are_kept_and_only_described_to_the_ai() {
        let html = "<h1 style=\"color:#c00000\">Proposta &amp; programma</h1><p>Testo</p>";
        let list = RecipientList {
            id: "l1".to_owned(),
            name: "risposte.csv".to_owned(),
            skip_recent: true,
        };
        let input = PlanInput {
            request: "elenco caricato",
            message: Some(html),
            keep_layout: true,
            recipients: Some(list.clone()),
            combine: false,
            audience: None,
        };
        assert!(!input.needs_filters());
        let prompt = writing_prompt("Sergio", &input);
        assert!(prompt.contains("Proposta & programma Testo"), "{prompt}");
        assert!(!prompt.contains("c00000"));
        assert!(!prompt.contains(BLOCK_GUIDE));
        assert!(!prompt.contains("\"groups\""));
        let answer = json!({ "subject": "Oggetto", "html": "<p>riscritta</p>" });
        let mut plan = parse_campaign_plan(&answer, &taxonomy(), "x");
        finish_plan(&mut plan, input);
        assert_eq!(plan.html, html);
        assert_eq!(plan.audience.list, Some(list.clone()));
        assert!(!plan.audience.combine);
        assert_eq!(plan.summary, "Elenco caricato: risposte.csv");
        let answer = json!({ "groups": [{ "subcategory": { "include": ["Pro Loco"] } }] });
        let mut both = parse_campaign_plan(&answer, &taxonomy(), "x");
        finish_plan(
            &mut both,
            PlanInput {
                request: "Pro Loco",
                message: Some(html),
                keep_layout: true,
                recipients: Some(list),
                combine: true,
                audience: None,
            },
        );
        assert!(both.audience.combine);
        assert_eq!(both.summary, "Elenco caricato: risposte.csv; Pro Loco");
        let resolved = CampaignAudience {
            groups: vec![AudienceGroup {
                contact_kind: Selection {
                    include: vec!["personale".to_owned()],
                    exclude: Vec::new(),
                },
                ..AudienceGroup::default()
            }],
            list: Some(RecipientList {
                id: "l1".to_owned(),
                name: "risposte.csv".to_owned(),
                skip_recent: true,
            }),
            combine: true,
            include_pec: false,
            include_recent: false,
        };
        let chosen = PlanInput {
            request: "",
            message: Some(html),
            keep_layout: true,
            recipients: resolved.list.clone(),
            combine: true,
            audience: Some(&resolved),
        };
        assert!(!chosen.needs_filters());
        let mut already = parse_campaign_plan(&answer, &taxonomy(), "x");
        finish_plan(&mut already, chosen);
        assert_eq!(already.audience, resolved);
        assert_eq!(
            already.summary,
            "Elenco caricato: risposte.csv; Contatti personali"
        );
        let draft = PlanInput {
            request: "Pro Loco del nord",
            message: None,
            keep_layout: false,
            recipients: None,
            combine: false,
            audience: None,
        };
        assert!(draft.needs_filters());
        assert!(writing_prompt("Sergio", &draft).contains(BLOCK_GUIDE));
        let prompt = audience_prompt(&taxonomy(), draft.request);
        assert!(!prompt.contains(BLOCK_GUIDE));
        assert!(prompt.contains("\"groups\": [{\"category\": {\"include\": []"));
        assert!(prompt.contains("Pro Loco"));
    }

    #[test]
    fn model_time_grows_with_the_chosen_effort() {
        assert!(model_timeout(Some("max")) > model_timeout(Some("high")));
        assert!(model_timeout(Some("high")) > model_timeout(None));
        let message = ai_error(ProviderError::timeout("x"), Some("max"));
        assert!(
            message.contains("20 minuti") && message.contains("max"),
            "{message}"
        );
        assert_eq!(ai_error(ProviderError::terminal("altro"), None), "altro");
    }

    #[test]
    fn plan_falls_back_to_request_for_missing_name() {
        let plan = parse_campaign_plan(&json!({}), &taxonomy(), "teatri lombardi");
        assert_eq!(plan.name, "teatri lombardi");
        assert_eq!(
            plan.audience,
            CampaignAudience {
                list: None,
                combine: false,
                include_pec: false,
                include_recent: false,
                groups: vec![AudienceGroup::default()]
            }
        );
    }

    #[test]
    fn audience_change_uses_the_groups_returned_by_the_ai() {
        let current = CampaignAudience {
            list: None,
            combine: false,
            include_pec: false,
            include_recent: false,
            groups: vec![AudienceGroup {
                subcategory: Selection {
                    include: vec!["Salesiani".to_owned()],
                    exclude: Vec::new(),
                },
                ..AudienceGroup::default()
            }],
        };
        let answer = json!({
            "groups": [{
                "subcategory": { "include": ["Salesiani"], "exclude": [] },
                "macroarea": { "include": [], "exclude": ["Isole"] },
                "regione": { "include": [], "exclude": [] }
            }]
        });
        let next = parse_audience_change(&answer, &taxonomy(), &current);
        assert_eq!(next.groups.len(), 1);
        assert_eq!(next.groups[0].subcategory.include, vec!["Salesiani"]);
        assert_eq!(next.groups[0].macroarea.exclude, vec!["Isole"]);
        assert!(!next.groups[0].exclude_unknown_area);
        assert_eq!(audience_description(&next), "Salesiani, tranne Isole");
        assert_eq!(
            parse_audience_change(&json!({}), &taxonomy(), &current),
            current
        );
    }

    #[test]
    fn audience_change_supports_conditions_per_category() {
        let current = CampaignAudience::default();
        let answer = json!({
            "groups": [
                {
                    "subcategory": { "include": ["Salesiani"], "exclude": [] },
                    "macroarea": { "include": ["Nord"], "exclude": [] }
                },
                {
                    "subcategory": { "include": ["Primaria"], "exclude": [] },
                    "macroarea": { "include": [], "exclude": [] },
                    "regione": { "include": [], "exclude": [] }
                }
            ]
        });
        let next = parse_audience_change(&answer, &taxonomy(), &current);
        assert_eq!(next.groups.len(), 2);
        assert_eq!(next.groups[0].subcategory.include, vec!["Salesiani"]);
        assert_eq!(next.groups[0].macroarea.include, vec!["Nord"]);
        assert_eq!(next.groups[1].subcategory.include, vec!["Primaria"]);
        assert!(next.groups[1].macroarea.include.is_empty());
        assert!(next.groups[1].regione.include.is_empty());
        assert_eq!(audience_description(&next), "Salesiani · Nord; Primaria");
    }

    #[test]
    fn audience_change_reads_unknown_area_flags() {
        let current = CampaignAudience::default();
        let answer = json!({
            "groups": [
                {
                    "subcategory": { "include": ["Salesiani"], "exclude": [] },
                    "macroarea": { "include": [], "exclude": ["Isole"] },
                    "excludeUnknownArea": true
                }
            ]
        });
        let next = parse_audience_change(&answer, &taxonomy(), &current);
        assert!(next.groups[0].exclude_unknown_area);
        assert!(!next.groups[0].include_unknown_area);
        assert_eq!(
            audience_description(&next),
            "Salesiani, tranne Isole, senza zona"
        );
    }

    #[test]
    fn legacy_unsubscribe_note_is_removed_and_never_added() {
        let body = "<h1>Ciao</h1>\n<p>Grazie</p>";
        assert_eq!(campaign_html(body), body);
        for attributes in [
            "align=\"center\" style=\"font-size:13px;color:#6b6b6b\"",
            "style=\"font-size: 13px\" align=\"center\"",
        ] {
            let previous = format!("{body}\n<p {attributes}>{LEGACY_UNSUBSCRIBE_NOTE}</p>");
            assert_eq!(without_note(&previous), body);
            assert_eq!(campaign_html(&previous), body);
        }
        assert_eq!(campaign_html("  "), "");
    }

    #[test]
    fn cid_images_survive_a_client_preview_that_drops_their_source() {
        let sent = mark_cid_images(
            r#"<p>a</p><img src="cid:img-1" alt="Foto &quot;bella&quot;" width="300"><img src="cid:img-2"><img src="https://a.test/b.png" alt="Web">"#,
        );
        let answered = sent
            .replace(" src=\"cid:img-1\"", "")
            .replace(" src=\"cid:img-2\"", "");
        assert!(!answered.contains("src=\"cid:"), "{answered}");
        assert_eq!(
            restore_cid_images(
                &answered,
                &[("img-1".to_owned(), "data:image/png;base64,AAA".to_owned())],
            ),
            r#"<p>a</p><img src="data:image/png;base64,AAA" alt="Foto &quot;bella&quot;" width="300"><img alt=""><img src="https://a.test/b.png" alt="Web">"#
        );
    }

    #[test]
    fn cid_images_become_data_urls_for_the_preview() {
        let html = r#"<img src="cid:img-1" alt="a"><img src="cid:img-2">"#;
        let resolved = resolve_cid_images(
            html,
            &[("img-1".to_owned(), "data:image/png;base64,AAA".to_owned())],
        );
        assert_eq!(
            resolved,
            r#"<img src="data:image/png;base64,AAA" alt="a"><img src="cid:img-2">"#
        );
        let html = r#"<img src='cid:img-1'><img src="cid:img-2@nightmail">"#;
        let resolved = resolve_cid_images(
            html,
            &[
                ("img-1".to_owned(), "data:image/png;base64,AAA".to_owned()),
                ("img-2".to_owned(), "data:image/png;base64,BBB".to_owned()),
            ],
        );
        assert_eq!(
            resolved,
            r#"<img src='data:image/png;base64,AAA'><img src="data:image/png;base64,BBB">"#
        );
    }

    #[test]
    fn loaded_draft_strips_note_and_reads_attachments() {
        let draft = loaded_draft(&json!({
            "revision": 4,
            "draft": {
                "name": "N",
                "subject": "S",
                "html": format!("<p>Testo</p>\n<p align=\"center\">{LEGACY_UNSUBSCRIBE_NOTE}</p>"),
                "attachments": ["attachment_1"],
            },
        }));
        assert_eq!(draft.revision, Some(4));
        assert_eq!(draft.html, "<p>Testo</p>");
        assert_eq!(draft.preview_text, "");
        assert_eq!(draft.attachments, vec!["attachment_1"]);
        let draft = loaded_draft(&json!({
            "draft": {
                "attachments": [{"id": "a2"}, "a3"],
                "attachmentIds": ["a4"],
            },
        }));
        assert_eq!(draft.attachments, vec!["a2", "a3", "a4"]);
    }

    #[test]
    fn content_errors_are_recognised() {
        assert!(is_content_error(
            "Nightmail: Unsupported <table> in campaign content. (CAMPAIGN_CONTENT_INVALID)"
        ));
        assert!(!is_content_error("Nightmail non raggiungibile"));
    }

    #[tokio::test]
    #[ignore = "scarica un'immagine pubblica da internet"]
    async fn pasted_remote_image_becomes_inline_data() {
        let data = fetch_email_image(
            "https://www.google.com/images/branding/googlelogo/2x/googlelogo_color_272x92dp.png"
                .to_owned(),
        )
        .await
        .expect("immagine");
        assert!(data.starts_with("data:image/png;base64,"));
        assert!(
            fetch_email_image("https://example.com/".to_owned())
                .await
                .is_err()
        );
    }

    #[test]
    fn polish_asks_for_a_real_redesign() {
        let input = RevisionInput {
            subject: "Oggetto".to_owned(),
            preview_text: String::new(),
            html: "<p>Testo</p>".to_owned(),
            images: Vec::new(),
            instruction: String::new(),
            problems: vec!["Outlook does not support border-radius".to_owned()],
            polish: true,
            audience: String::new(),
            campaign_id: None,
        };
        let prompt = revision_prompt(&input, &RevisionContext::default());
        assert!(prompt.contains("in modo deciso"));
        assert!(prompt.contains(DESIGN_GUIDE));
        assert!(prompt.contains("anteprime nei programmi di posta"));
        assert!(prompt.contains("border-radius"));
        assert!(prompt.contains("{{name}}"));
        assert!(prompt.contains(BLOCK_GUIDE));
    }

    #[test]
    fn pasted_images_are_found_and_swapped() {
        let html = r#"<p>a</p><img alt="x" src="https://lh7.googleusercontent.com/a?b=1&amp;c=2"><img src='data:image/png;base64,iVBO'><img src="cid:img-9"><img src="https://bad.example/x.png">"#;
        let sources = image_sources(html);
        assert_eq!(
            sources,
            vec![
                "https://lh7.googleusercontent.com/a?b=1&amp;c=2".to_owned(),
                "data:image/png;base64,iVBO".to_owned(),
                "https://bad.example/x.png".to_owned(),
            ]
        );
        assert_eq!(
            decode_entities(&sources[0]),
            "https://lh7.googleusercontent.com/a?b=1&c=2"
        );
        let swapped = BTreeMap::from([
            (sources[0].clone(), "cid:img-1".to_owned()),
            (sources[1].clone(), "cid:img-2".to_owned()),
        ]);
        assert_eq!(
            swap_image_sources(html, &swapped),
            r#"<p>a</p><img alt="x" src="cid:img-1"><img src='cid:img-2'><img src="cid:img-9">"#
        );
    }

    #[test]
    fn image_sources_ignore_data_src_before_the_real_src() {
        let html = r#"<img data-src="https://a.test/finto.png" src="https://a.test/vero.png"><img src='https://a.test/altro.png'>"#;
        assert_eq!(
            image_sources(html),
            vec![
                "https://a.test/vero.png".to_owned(),
                "https://a.test/altro.png".to_owned(),
            ]
        );
        let swapped = BTreeMap::from([
            ("https://a.test/vero.png".to_owned(), "cid:img-1".to_owned()),
            (
                "https://a.test/altro.png".to_owned(),
                "cid:img-2".to_owned(),
            ),
        ]);
        assert_eq!(
            swap_image_sources(html, &swapped),
            r#"<img data-src="https://a.test/finto.png" src="cid:img-1"><img src='cid:img-2'>"#
        );
    }

    #[test]
    fn image_bytes_are_recognised() {
        assert_eq!(sniff_image(&[0x89, b'P', b'N', b'G', 0]), Some("image/png"));
        assert_eq!(sniff_image(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(sniff_image(b"GIF89a"), Some("image/gif"));
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff_image(b"<svg"), None);
        assert_eq!(
            decode_data_image("data:image/png;base64,iVBO Rw=="),
            Some(vec![0x89, 0x50, 0x4E, 0x47])
        );
        assert_eq!(decode_data_image("data:image/svg+xml,<svg/>"), None);
    }

    #[test]
    fn revision_keeps_old_fields_when_missing() {
        let input = RevisionInput {
            subject: "Oggetto".to_owned(),
            preview_text: "Anteprima".to_owned(),
            html: "<p>Vecchio</p>".to_owned(),
            images: vec![ImageRef {
                src: "cid:img-1".to_owned(),
                name: "foto.png".to_owned(),
            }],
            instruction: "più breve".to_owned(),
            problems: vec!["Spammy wording".to_owned()],
            polish: false,
            audience: String::new(),
            campaign_id: None,
        };
        let prompt = revision_prompt(&input, &RevisionContext::default());
        assert!(prompt.contains("cid:img-1"));
        assert!(prompt.contains("Spammy wording"));
        assert!(prompt.contains("più breve"));
        let revision = parse_revision(
            &json!({ "html": "<p>Nuovo</p>", "changes": ["Ho accorciato il testo", ""] }),
            &input,
        )
        .unwrap();
        assert_eq!(revision.subject, "Oggetto");
        assert_eq!(revision.html, "<p>Nuovo</p>");
        assert_eq!(revision.changes, vec!["Ho accorciato il testo"]);
    }

    #[test]
    fn small_edits_touch_only_the_requested_piece() {
        let html = "<h1 style=\"color:#c00000\">Festa</h1><p>Il 5 maggio</p><p>Ciao</p><p>Ciao</p>";
        let input = RevisionInput {
            subject: "Oggetto".to_owned(),
            preview_text: String::new(),
            html: html.to_owned(),
            images: Vec::new(),
            instruction: "cambia la data".to_owned(),
            problems: Vec::new(),
            polish: false,
            audience: String::new(),
            campaign_id: None,
        };
        let edit =
            |find: &str, replace: &str| json!({ "edits": [{ "find": find, "replace": replace }] });
        let revision = parse_revision(&edit("5 maggio", "6 maggio"), &input).unwrap();
        assert_eq!(revision.html, html.replace("5 maggio", "6 maggio"));
        assert_eq!(revision.subject, "Oggetto");
        assert!(parse_revision(&edit("<p>Ciao</p>", ""), &input).is_none());
        assert!(parse_revision(&edit("7 maggio", "x"), &input).is_none());
        assert!(parse_revision(&edit("", "x"), &input).is_none());
        let none = parse_revision(&json!({ "edits": [] }), &input).unwrap();
        assert!(!revision_changed(&input, &none));
        assert!(asks_about_score("Alza il voto"));
        assert!(!asks_about_score("Più breve"));
    }

    #[test]
    fn revision_must_change_something() {
        let input = RevisionInput {
            subject: "Oggetto".to_owned(),
            preview_text: "Anteprima".to_owned(),
            html: "<p>Vecchio</p>".to_owned(),
            images: Vec::new(),
            instruction: "più breve".to_owned(),
            problems: Vec::new(),
            polish: false,
            audience: String::new(),
            campaign_id: None,
        };
        let same = parse_revision(&json!({ "html": "<p>Vecchio</p>" }), &input).unwrap();
        assert!(!revision_changed(&input, &same));
        let changed = parse_revision(&json!({ "html": "<p>Nuovo</p>" }), &input).unwrap();
        assert!(revision_changed(&input, &changed));
        let subject = parse_revision(
            &json!({ "subject": "Nuovo oggetto", "html": "<p>Vecchio</p>" }),
            &input,
        )
        .unwrap();
        assert!(revision_changed(&input, &subject));
        let polish = RevisionInput {
            polish: true,
            ..input
        };
        assert!(!revision_changed(&polish, &subject));
    }

    #[test]
    fn revision_prompt_includes_nightmail_context_and_scope() {
        let context = RevisionContext {
            guide: Some("Guida ufficiale di prova".to_owned()),
            check: Some(json!({
                "score": 89,
                "grade": "B",
                "categories": [
                    { "id": "rendering", "score": 40, "weight": 5 },
                    { "id": "content", "score": 95, "weight": 33 }
                ],
                "findings": [
                    { "ruleId": "dmarc-reports", "severity": "info",
                      "title": "No DMARC aggregate reports", "detail": "No mailto reporting destination.",
                      "fix": "Add a rua mailbox.", "fixIn": "domain" },
                    { "ruleId": "client-support", "severity": "warning",
                      "title": "Some clients need a fallback", "detail": "The lint flags it.",
                      "fix": "Check each app.", "fixIn": "message",
                      "evidence": { "feature": "html-meta-color-scheme" } },
                    { "ruleId": "spam-words", "severity": "error",
                      "title": "Spammy wording", "detail": "Bad words.", "fix": "Rewrite it.",
                      "fixIn": "message" }
                ]
            })),
            previews: vec![ClientPreview {
                client: "gmail-web".to_owned(),
                label: "Gmail".to_owned(),
                family: "Gmail".to_owned(),
                device: "desktop".to_owned(),
                theme: "light".to_owned(),
                mobile: false,
                html: String::new(),
                severity: Some("warning".to_owned()),
                issues: vec!["html-lists".to_owned()],
                notes: Vec::new(),
                hints: Vec::new(),
            }],
            ..RevisionContext::default()
        };
        let input = RevisionInput {
            subject: "Oggetto".to_owned(),
            preview_text: "Anteprima".to_owned(),
            html: "<p>Testo</p>".to_owned(),
            images: Vec::new(),
            instruction: String::new(),
            problems: Vec::new(),
            polish: true,
            audience: "Parrocchie".to_owned(),
            campaign_id: Some("campaign_1".to_owned()),
        };
        let prompt = revision_prompt(&input, &context);
        assert!(prompt.contains("Voto attuale della campagna su Nightmail: 89/100 (B)"));
        assert!(prompt.contains("Guida ufficiale di prova"));
        assert!(prompt.contains("dmarc-reports"));
        assert!(prompt.contains("fuori dal messaggio"));
        assert!(prompt.contains("html-meta-color-scheme"));
        assert!(prompt.contains("html-lists"));
        assert!(prompt.contains("deve esserci almeno un cambiamento visibile"));
    }

    #[test]
    fn score_retouches_cannot_rewrite_the_email() {
        let html = r##"<p>Vi invitiamo al concerto di Natale in chiesa sabato sera</p><img src="cid:a"><p style="border-radius:8px">A presto</p>"##;
        let mut input = RevisionInput {
            subject: "Oggetto".to_owned(),
            preview_text: String::new(),
            html: html.to_owned(),
            images: Vec::new(),
            instruction: String::new(),
            problems: vec!["Fallback: Radius.".to_owned()],
            polish: false,
            audience: String::new(),
            campaign_id: None,
        };
        let prompt = revision_prompt(&input, &RevisionContext::default());
        assert!(prompt.contains("minor numero possibile di ritocchi"));
        assert!(prompt.contains("- Fallback: Radius."));
        assert!(!prompt.contains(DESIGN_GUIDE));
        let revision = |html: String| Revision {
            subject: "Oggetto".to_owned(),
            preview_text: String::new(),
            html,
            changes: Vec::new(),
            images: Vec::new(),
        };
        let light = revision(html.replace(" style=\"border-radius:8px\"", ""));
        assert!(revision_changed(&input, &light) && !overdone(&input, &light));
        assert!(!overdone(
            &input,
            &revision(html.replace("sabato", "domenica"))
        ));
        let rewritten =
            revision("<h1>Un Natale speciale</h1><img src=\"cid:a\"><p>Vieni!</p>".to_owned());
        assert!(overdone(&input, &rewritten));
        assert!(overdone(
            &input,
            &revision(html.replace("<img src=\"cid:a\">", ""))
        ));
        assert!(overdone(
            &input,
            &revision(format!("{html}<p>{}</p>", "altro ".repeat(40)))
        ));
        input.instruction = "Riscrivila".to_owned();
        assert!(!overdone(&input, &rewritten));
    }

    #[test]
    fn only_supported_images_are_accepted() {
        assert_eq!(
            image_type(std::path::Path::new("a/Logo.PNG")),
            Some("image/png")
        );
        assert_eq!(
            image_type(std::path::Path::new("foto.jpeg")),
            Some("image/jpeg")
        );
        assert_eq!(image_type(std::path::Path::new("doc.pdf")), None);
    }

    #[test]
    fn draft_json_keeps_audience_and_drops_nulls() {
        let base = json!({
            "name": "vecchio",
            "audience": { "listId": "lst_1" },
            "tracking": false,
            "previewText": "vecchia",
            "unsubscribePageUrl": null,
        });
        let content = CampaignContent {
            name: "Nuovo".to_owned(),
            subject: "Oggetto".to_owned(),
            preview_text: String::new(),
            html: "<p>Ciao</p>".to_owned(),
            attachments: vec!["attachment_1".to_owned()],
        };
        let sender = Sender {
            email: "info@example.org".to_owned(),
            name: "Mittente".to_owned(),
        };
        let draft = draft_json(&base, Some(&sender), &content);
        assert_eq!(draft["name"], "Nuovo");
        assert_eq!(draft["audience"]["listId"], "lst_1");
        assert_eq!(draft["from"], "info@example.org");
        assert_eq!(draft["replyTo"], json!(["info@example.org"]));
        assert!(draft.get("previewText").is_none());
        assert!(draft.get("unsubscribePageUrl").is_none());
        assert_eq!(draft["attachments"][0], "attachment_1");
        assert_eq!(draft["tracking"], true);
    }

    #[test]
    fn the_bundled_oxfmt_formats_email_html() {
        assert_eq!(
            format_html_with_oxfmt("<h1>Titolo</h1><p>Testo<br />riga</p>").unwrap(),
            "<h1>Titolo</h1>\n<p>Testo<br>riga</p>"
        );
    }

    #[test]
    fn content_check_translates_sorts_and_hides_noise() {
        let check = content_check(&json!({
            "score": 88,
            "grade": "B",
            "categories": [{ "id": "rendering", "score": 40, "weight": 5 }],
            "findings": [
                { "ruleId": "mime-size", "severity": "info", "title": "x", "fix": "x", "fixIn": "message" },
                { "ruleId": "warmup", "category": "reputation", "severity": "warning", "title": "Sender is warming up", "fix": "x", "fixIn": "sending" },
                { "ruleId": "spam-words", "severity": "error", "title": "Spammy wording", "fix": "Rewrite it.", "fixIn": "message" },
                { "ruleId": "client-support", "category": "rendering", "severity": "info", "title": "Fallback", "detail": "Meta.", "fixIn": "message", "evidence": { "feature": "html-meta-color-scheme" } },
                { "ruleId": "client-support", "category": "rendering", "severity": "warning", "title": "Fallback", "detail": "Radius.", "fixIn": "message", "evidence": { "feature": "css-border-radius" } },
                { "ruleId": "client-support", "category": "rendering", "severity": "warning", "title": "Fallback", "detail": "Lists.", "fixIn": "message", "evidence": { "feature": "html-lists" } },
            ],
        }))
        .unwrap();
        assert_eq!((check.score, check.grade.as_str()), (40, "F"));
        assert_eq!(check.categories[0].label, "Resa nei programmi di posta");
        assert_eq!(check.findings.len(), 2);
        assert_eq!(check.findings[0].title, "Spammy wording");
        assert_eq!(check.findings[0].area, "testo");
        let rendering = &check.findings[1];
        assert!(rendering.fixable);
        assert_eq!(rendering.severity, "warning");
        assert!(!rendering.hint.contains("Meta."), "{}", rendering.hint);
        assert!(rendering.hint.contains("Radius."), "{}", rendering.hint);
        assert!(rendering.hint.contains("Lists."), "{}", rendering.hint);
        assert!(content_check(&json!({})).is_none());
    }

    #[test]
    fn campaign_summary_reads_active_pacing() {
        let summary = campaign_summary(&json!({
            "id": "cmp_1",
            "state": "sending",
            "draft": { "name": "Prova", "subject": "Oggetto" },
            "counts": { "byStatus": { "delivered": 2 } },
            "delivery": {
                "total": 10,
                "pacing": {
                    "perDay": 500,
                    "rateShare": 0.25,
                    "windowExpanded": 120,
                    "nextWindowAt": "2026-12-15T00:00:00Z",
                    "plan": [100, 200, 300]
                }
            }
        }));
        let pacing = summary.pacing.expect("pacing");
        assert_eq!(pacing.per_day, Some(500));
        assert_eq!(pacing.rate_share, Some(0.25));
        assert_eq!(pacing.window_expanded, 120);
        assert_eq!(pacing.plan_days, Some(3));
    }

    #[test]
    fn sender_status_reads_warmup_and_limits() {
        let status = sender_status(&json!({
            "state": "warmup",
            "emails": { "firstEmails": 2, "last30Days": 2 },
            "needed": 500,
            "score": null,
            "raw": 97,
            "target": 98.7,
            "limit": { "daily": 500, "unlimited": false, "marketingPerHour": 125 },
            "standing": { "step": "ok" },
            "factors": [{ "key": "complaints", "score": 100, "weight": 30, "source": "measured" }],
        }));
        assert!(status.warming_up);
        assert_eq!((status.sent, status.needed), (2, 500));
        assert_eq!(status.target, Some(98.7));
        assert_eq!(status.daily_limit, Some(500));
        assert_eq!(status.standing, None);
        assert_eq!(status.factors[0].label, "Segnalazioni di spam");
    }

    #[test]
    fn campaign_stats_reads_rates() {
        let stats = campaign_stats(&json!({
            "tracking": true,
            "totals": { "accepted": 100, "delivered": 98, "bounced": 2, "opened": 40 },
            "rates": { "delivery": { "value": 0.98 }, "open": { "value": null } },
        }));
        assert_eq!(stats.delivered, 98);
        assert_eq!(stats.delivery_rate, Some(0.98));
        assert_eq!(stats.open_rate, None);
    }

    #[test]
    fn body_html_escapes_and_keeps_paragraphs() {
        assert_eq!(
            body_html("Ciao <a>\nriga due\n\n\nSaluti & grazie"),
            "<p>Ciao &lt;a&gt;<br>riga due</p>\n<p>Saluti &amp; grazie</p>"
        );
    }

    #[test]
    fn csv_chunks_split_and_strip_separators() {
        let emails: Vec<String> = ["a@x.it", "b,@x.it", "c@x.it"].map(str::to_owned).to_vec();
        let chunks = csv_chunks(&emails, 2);
        assert_eq!(chunks, vec!["email\na@x.it\nb@x.it\n", "email\nc@x.it\n"]);
    }

    #[test]
    fn postal_address_is_limited_to_six_lines() {
        assert_eq!(
            clean_postal_address(" Via Roma 1 \n\n 00100 Roma ").unwrap(),
            "Via Roma 1\n00100 Roma"
        );
        assert!(clean_postal_address("").is_err());
        assert!(clean_postal_address("1\n2\n3\n4\n5\n6\n7").is_err());
    }

    #[test]
    fn known_errors_are_translated() {
        let status = reqwest::StatusCode::UNPROCESSABLE_ENTITY;
        assert_eq!(
            error_message(
                status,
                &json!({ "error": { "code": "POSTAL_ADDRESS_REQUIRED", "message": "x" } })
            ),
            "Nightmail chiede un indirizzo postale per inviare: aggiungilo e riprova."
        );
        assert_eq!(
            error_message(
                status,
                &json!({ "error": { "code": "OTHER", "message": "Boom" } })
            ),
            "Nightmail: Boom (OTHER)"
        );
        assert_eq!(
            error_message(
                status,
                &json!({ "error": { "code": "CAMPAIGN_INCOMPLETE", "message": "x" } })
            ),
            "Manca il mittente: scegli chi firma le email."
        );
        assert!(error_message(reqwest::StatusCode::UNAUTHORIZED, &Value::Null).contains("chiave"));
    }

    #[test]
    fn builtin_domains_are_not_sender_domains() {
        let domains = sender_domains(&json!({ "data": [
            { "name": "x.nightmail.email", "builtIn": true, "sending": "verified" },
            { "name": "example.it", "builtIn": false, "sending": "verified",
              "dmarc": { "status": "quarantine", "record": "v=DMARC1; p=quarantine;",
                         "alignment": { "dkim": true, "spf": true } } },
            { "name": "example.com", "builtIn": false, "sending": "pending" }
        ]}));
        assert_eq!(domains.len(), 2);
        assert!(domains[0].ready);
        assert!(!domains[1].ready);
        let dmarc = domains[0].dmarc.as_ref().expect("dmarc");
        assert_eq!(dmarc.status, "quarantine");
        assert_eq!(dmarc.record.as_deref(), Some("v=DMARC1; p=quarantine;"));
        assert!(dmarc.alignment_dkim && dmarc.alignment_spf);
        assert!(domains[1].dmarc.is_none());
    }

    #[test]
    fn summary_reads_counts_and_reasons() {
        let summary = campaign_summary(&json!({
            "id": "cmp_1",
            "state": "paused",
            "draft": { "name": "Prova", "subject": "Oggetto" },
            "counts": { "total": 3, "byStatus": { "delivered": 2, "bounced": 1, "queued": 0 } },
            "delivery": { "total": 3, "pauseReason": { "code": "BOUNCE_RATE", "message": "Troppi rimbalzi" } }
        }));
        assert_eq!(summary.recipients, Some(3));
        assert_eq!(summary.counts.get("delivered"), Some(&2));
        assert!(!summary.counts.contains_key("queued"));
        assert_eq!(summary.pause_reason.as_deref(), Some("Troppi rimbalzi"));
    }

    pub(super) fn seeded_db() -> Connection {
        let db = crate::test_support::migrated_db();
        let rows = [
            (
                "nord@x.it",
                "Turismo e promozione territoriale",
                "Pro Loco",
                "Lombardia",
                false,
                "classified",
            ),
            (
                "centro@x.it",
                "Turismo e promozione territoriale",
                "Pro Loco",
                "Toscana",
                false,
                "classified",
            ),
            (
                "sud@x.it",
                "Turismo e promozione territoriale",
                "Pro Loco",
                "Campania",
                false,
                "classified",
            ),
            (
                "isole@x.it",
                "Turismo e promozione territoriale",
                "Pro Loco",
                "Sicilia",
                false,
                "classified",
            ),
            (
                "ignota@x.it",
                "Turismo e promozione territoriale",
                "Pro Loco",
                "",
                false,
                "classified",
            ),
            (
                "pec@pec.it",
                "Turismo e promozione territoriale",
                "Pro Loco",
                "Veneto",
                true,
                "classified",
            ),
            (
                "dubbio@x.it",
                "Turismo e promozione territoriale",
                "Pro Loco",
                "Veneto",
                false,
                "conflicting",
            ),
            (
                "teatro@x.it",
                "Cultura",
                "Teatro",
                "Lombardia",
                false,
                "classified",
            ),
        ];
        for (index, (email, category, subcategory, regione, is_pec, state)) in
            rows.into_iter().enumerate()
        {
            let (local, domain) = email.split_once('@').unwrap();
            let contact = crate::ContactRecord {
                id: format!("contact-{index}"),
                email: email.to_owned(),
                email_local_part: local.to_owned(),
                email_domain: domain.to_owned(),
                email_tld: ".it".to_owned(),
                status: crate::EmailStatus::Valid,
                validation_notes: Vec::new(),
                source_file: "test.txt".to_owned(),
                category: category.to_owned(),
                subcategory: Some(subcategory.to_owned()),
                contact_kind: "istituzionale".to_owned(),
                paese: "Italia".to_owned(),
                is_pec,
                comune: None,
                provincia: None,
                regione: Some(regione.to_owned()).filter(|value| !value.is_empty()),
                macroarea: None,
                website: None,
                source_url: None,
                category_id: None,
                subcategory_id: None,
                classification_method: "legacy".to_owned(),
                classification_confidence: 0.9,
                classification_evidence: Vec::new(),
                needs_review: false,
                classification_hash: None,
                taxonomy_version_id: None,
                taxonomy_version: None,
                classification_state: state.to_owned(),
                classification_state_reason: None,
            };
            crate::contacts::insert_contact_record(&db, &contact).unwrap();
            db.execute(
                "UPDATE contacts SET is_exportable=1 WHERE id=?1",
                params![contact.id],
            )
            .unwrap();
        }
        db
    }

    fn pro_loco_group() -> CampaignAudience {
        CampaignAudience {
            list: None,
            combine: false,
            include_pec: false,
            include_recent: false,
            groups: vec![AudienceGroup {
                subcategory: Selection {
                    include: vec!["Pro Loco".to_owned()],
                    exclude: Vec::new(),
                },
                ..AudienceGroup::default()
            }],
        }
    }

    fn sorted(mut emails: Vec<String>) -> Vec<String> {
        emails.sort();
        emails
    }

    #[test]
    fn excluding_islands_keeps_contacts_without_a_zone() {
        let db = seeded_db();
        let mut audience = pro_loco_group();
        audience.groups[0].macroarea.exclude = vec!["Isole".to_owned()];
        assert_eq!(
            sorted(audience_emails(&db, &audience).unwrap()),
            vec!["centro@x.it", "ignota@x.it", "nord@x.it", "sud@x.it"]
        );
        assert_eq!(preview_audience(&db, &audience).unwrap().total, 4);
        audience.groups[0].exclude_unknown_area = true;
        assert_eq!(
            sorted(audience_emails(&db, &audience).unwrap()),
            vec!["centro@x.it", "nord@x.it", "sud@x.it"]
        );
    }

    #[test]
    fn including_a_zone_leaves_out_unknown_area_unless_requested() {
        let db = seeded_db();
        let mut audience = pro_loco_group();
        audience.groups[0].macroarea.include = vec!["Nord".to_owned()];
        assert_eq!(audience_emails(&db, &audience).unwrap(), vec!["nord@x.it"]);
        audience.groups[0].include_unknown_area = true;
        assert_eq!(
            sorted(audience_emails(&db, &audience).unwrap()),
            vec!["ignota@x.it", "nord@x.it"]
        );
    }

    #[test]
    fn uploaded_lists_can_be_joined_with_database_contacts() {
        let mut db = seeded_db();
        let database = audience_emails(&db, &pro_loco_group()).unwrap();
        assert!(!database.is_empty());
        let path = std::env::temp_dir().join(format!("unione-{}.txt", uuid::Uuid::new_v4()));
        std::fs::write(&path, format!("nuovo@esempio.it\n{}\n", database[0])).unwrap();
        let list =
            crate::email_recipients::load_recipients(&mut db, std::slice::from_ref(&path), None)
                .unwrap();
        std::fs::remove_file(path).unwrap();
        let only_list = CampaignAudience {
            list: Some(list),
            ..pro_loco_group()
        };
        let uploaded = audience_emails(&db, &only_list).unwrap();
        assert_eq!(uploaded.len(), 2);
        let both = CampaignAudience {
            combine: true,
            include_pec: false,
            include_recent: false,
            ..only_list.clone()
        };
        let joined = audience_emails(&db, &both).unwrap();
        assert_eq!(joined.len(), database.len() + 1);
        assert_eq!(joined[..2], uploaded[..]);
        assert_eq!(preview_audience(&db, &both).unwrap().total, joined.len());
        let without_filters = CampaignAudience {
            groups: vec![AudienceGroup::default()],
            ..both
        };
        assert_eq!(audience_emails(&db, &without_filters).unwrap(), uploaded);
    }

    #[test]
    fn audience_groups_are_united() {
        let db = seeded_db();
        let audience = CampaignAudience {
            list: None,
            combine: false,
            include_pec: false,
            include_recent: false,
            groups: vec![
                AudienceGroup {
                    subcategory: Selection {
                        include: vec!["Pro Loco".to_owned()],
                        exclude: Vec::new(),
                    },
                    macroarea: Selection {
                        include: vec!["Nord".to_owned()],
                        exclude: Vec::new(),
                    },
                    ..AudienceGroup::default()
                },
                AudienceGroup {
                    subcategory: Selection {
                        include: vec!["Teatro".to_owned()],
                        exclude: Vec::new(),
                    },
                    ..AudienceGroup::default()
                },
            ],
        };
        assert_eq!(
            sorted(audience_emails(&db, &audience).unwrap()),
            vec!["nord@x.it", "teatro@x.it"]
        );
        assert_eq!(preview_audience(&db, &audience).unwrap().total, 2);
    }

    #[test]
    fn suppression_notes_explain_nightmail_reasons() {
        assert_eq!(suppression_note("unsubscribed"), "Disiscritto da Nightmail");
        assert_eq!(
            suppression_note("complaint"),
            "Segnalata come spam su Nightmail"
        );
        assert_eq!(
            suppression_note("hard_bounce"),
            "Indirizzo inesistente (bounce permanente) su Nightmail"
        );
        assert_eq!(
            suppression_note("email_validation"),
            "Indirizzo non valido secondo Nightmail"
        );
        assert_eq!(suppression_note("suppressed"), "Bloccato da Nightmail");
    }

    #[test]
    fn suppressions_go_to_blacklist_and_hide_contacts() {
        let mut db = seeded_db();
        let added = record_suppressions(
            &mut db,
            &[
                (
                    "Nord@X.it".to_owned(),
                    "Disiscritto da Nightmail".to_owned(),
                ),
                ("non valida".to_owned(), "x".to_owned()),
            ],
            "nightmail",
        )
        .unwrap();
        assert_eq!(added, 1);
        let audience = CampaignAudience::default();
        assert!(
            !audience_emails(&db, &audience)
                .unwrap()
                .contains(&"nord@x.it".to_owned())
        );
        assert_eq!(
            record_suppressions(
                &mut db,
                &[("nord@x.it".to_owned(), "x".to_owned())],
                "nightmail"
            )
            .unwrap(),
            0
        );
        let blocked =
            blacklisted_among(&db, &["NORD@x.it".to_owned(), "toscana@x.it".to_owned()]).unwrap();
        assert_eq!(blocked, vec!["NORD@x.it"]);
    }
}
