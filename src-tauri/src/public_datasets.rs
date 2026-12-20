use crate::discovery::{LeadAccumulator, LeadContext};
use crate::lead_directories::Geography;
use serde::Serialize;
use std::collections::HashSet;
use std::io::Read;

pub(crate) const MAX_DATASET_BYTES: usize = 96 * 1024 * 1024;

const PA: &str = "Pubblica amministrazione";
const ISTRUZIONE: &str = "Istruzione";
const SANITA: &str = "Sanità";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Dataset {
    IndicePa,
    MiurStatali,
    MiurParitarie,
    IccuBiblioteche,
    Misericordie,
}

const INDICEPA_PAIRS: &[(&str, &str)] = &[
    (PA, "Comune"),
    (PA, "Consorzio / Ente pubblico"),
    (PA, "Comunità montana"),
    (PA, "Provincia / Città metropolitana"),
    (PA, "Regione / Ente regionale"),
    (PA, "Ministero / Ente statale"),
    (PA, "Altro ente pubblico"),
    (PA, "Forze dell'ordine"),
    (ISTRUZIONE, "Università / alta formazione"),
    (SANITA, "ASL / ASST / Distretto sanitario"),
    (SANITA, "Ospedale / Azienda ospedaliera"),
    (SANITA, "Altro ente sanitario"),
    (
        "Turismo e promozione territoriale",
        "Azienda di Promozione Turistica",
    ),
    ("Cultura", "Teatro"),
];

const MIUR_STATALI_PAIRS: &[(&str, &str)] = &[
    (ISTRUZIONE, "Infanzia"),
    (ISTRUZIONE, "Primaria"),
    (ISTRUZIONE, "Secondaria di primo grado"),
    (ISTRUZIONE, "Secondaria di secondo grado"),
    (ISTRUZIONE, "Istituto comprensivo"),
    (ISTRUZIONE, "Centro territoriale / CPIA"),
];

const MIUR_PARITARIE_PAIRS: &[(&str, &str)] = &[
    (ISTRUZIONE, "Infanzia"),
    (ISTRUZIONE, "Primaria"),
    (ISTRUZIONE, "Secondaria di primo grado"),
    (ISTRUZIONE, "Secondaria di secondo grado"),
];

const ICCU_PAIRS: &[(&str, &str)] = &[("Cultura", "Biblioteca")];
const MISERICORDIE_PAIRS: &[(&str, &str)] = &[("Associazioni", "Volontariato / solidarietà")];

const MIUR_BASE: &str = "https://dati.istruzione.it/opendata/opendata/catalogo/elements1/";

impl Dataset {
    pub(crate) fn covered_pairs(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::IndicePa => INDICEPA_PAIRS,
            Self::MiurStatali => MIUR_STATALI_PAIRS,
            Self::MiurParitarie => MIUR_PARITARIE_PAIRS,
            Self::IccuBiblioteche => ICCU_PAIRS,
            Self::Misericordie => MISERICORDIE_PAIRS,
        }
    }

    pub(crate) fn file_prefix(self) -> Option<&'static str> {
        match self {
            Self::MiurStatali => Some("SCUANAGRAFESTAT"),
            Self::MiurParitarie => Some("SCUANAGRAFEPAR"),
            Self::IndicePa | Self::IccuBiblioteche | Self::Misericordie => None,
        }
    }
}

pub(crate) fn latest_file_url(dataset: Dataset, listing_html: &str) -> Option<String> {
    let prefix = dataset.file_prefix()?;
    let mut names = listing_html
        .match_indices(prefix)
        .filter_map(|(start, _)| {
            let rest = &listing_html[start..];
            let end = rest.find(".csv")?;
            let name = &rest[..end];
            name[prefix.len()..]
                .chars()
                .all(|ch| ch.is_ascii_digit())
                .then(|| format!("{name}.csv"))
        })
        .collect::<Vec<_>>();
    names.sort();
    names.pop().map(|name| format!("{MIUR_BASE}{name}"))
}

pub(crate) fn leads_from_dataset(
    dataset: Dataset,
    bytes: &[u8],
    source_url: &str,
    geography: &Geography,
    now: &str,
) -> Result<Vec<LeadAccumulator>, String> {
    let mut sink = LeadSink {
        leads: Vec::new(),
        seen: HashSet::new(),
        source_url,
        now,
    };
    match dataset {
        Dataset::IndicePa => read_indicepa(bytes, geography, &mut sink)?,
        Dataset::MiurStatali => read_miur(bytes, geography, true, &mut sink)?,
        Dataset::MiurParitarie => read_miur(bytes, geography, false, &mut sink)?,
        Dataset::IccuBiblioteche => read_iccu(bytes, geography, &mut sink)?,
        Dataset::Misericordie => read_misericordie(bytes, geography, &mut sink)?,
    }
    if sink.leads.is_empty() {
        return Err("L'elenco non contiene indirizzi email validi".to_owned());
    }
    Ok(sink.leads)
}

struct LeadSink<'a> {
    leads: Vec<LeadAccumulator>,
    seen: HashSet<String>,
    source_url: &'a str,
    now: &'a str,
}

impl LeadSink<'_> {
    fn push(&mut self, raw_email: &str, pec: bool, context: &LeadContext) {
        let email = crate::parsing::clean_email(raw_email);
        if !crate::parsing::is_valid_email_syntax(&email)
            || crate::parsing::non_contact_mailbox_reason(&email).is_some()
        {
            return;
        }
        if !self
            .seen
            .insert(crate::parsing::email_comparison_key(&email))
        {
            return;
        }
        let is_pec = pec || crate::parsing::is_pec_email(&email);
        self.leads.push(LeadAccumulator::from_source(
            email,
            is_pec,
            self.source_url,
            self.now,
            None,
            None,
            context.clone(),
        ));
    }
}

fn present(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| {
        !value.is_empty()
            && !value.eq_ignore_ascii_case("null")
            && !value.eq_ignore_ascii_case("non disponibile")
    })
}

fn owned(value: Option<&str>) -> Option<String> {
    present(value).map(str::to_owned)
}

fn place_context(
    geography: &Geography,
    category: &str,
    subcategory: &str,
    comune: &str,
    provincia: &str,
    regione: &str,
) -> LeadContext {
    let (comune, provincia, regione) = geography.resolve(comune, provincia, regione);
    LeadContext {
        category: Some(category.to_owned()),
        subcategory: Some(subcategory.to_owned()),
        comune,
        provincia,
        regione,
        paese: Some("Italia".to_owned()),
        ..LeadContext::default()
    }
}

struct Table {
    headers: Vec<String>,
    rows: Vec<csv::StringRecord>,
}

impl Table {
    fn read(bytes: &[u8], delimiter: u8) -> Result<Self, String> {
        let (text, _) = crate::parsing::decode_text(bytes);
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .flexible(true)
            .trim(csv::Trim::All)
            .from_reader(text.as_bytes());
        let headers = reader
            .headers()
            .map_err(|error| format!("Intestazioni dell'elenco non valide: {error}"))?
            .iter()
            .map(|header| {
                header
                    .trim_start_matches('\u{feff}')
                    .trim()
                    .to_ascii_lowercase()
            })
            .collect();
        let rows = reader.records().flatten().collect();
        Ok(Self { headers, rows })
    }

    fn column(&self, name: &str) -> Result<usize, String> {
        self.headers
            .iter()
            .position(|header| header == name)
            .ok_or_else(|| format!("L'elenco non ha la colonna {name}"))
    }
}

fn get(row: &csv::StringRecord, index: usize) -> Option<&str> {
    present(row.get(index))
}

pub(crate) fn indicepa_pair(tipologia: &str) -> Option<(&'static str, &'static str)> {
    let value = tipologia.to_lowercase();
    let pair = |subcategory| Some((PA, subcategory));
    if value.starts_with("comuni e loro") {
        pair("Comune")
    } else if value.starts_with("comunita' montane") || value.starts_with("comunità montane") {
        pair("Comunità montana")
    } else if value.starts_with("province e loro") || value.starts_with("citta' metropolitane") {
        pair("Provincia / Città metropolitana")
    } else if value.starts_with("regioni, province autonome")
        || value.starts_with("agenzie ed enti regionali")
        || value.starts_with("agenzie regionali per le erogazioni")
    {
        pair("Regione / Ente regionale")
    } else if value.starts_with("presidenza del consiglio")
        || value.starts_with("agenzie fiscali")
        || value.starts_with("autorita' amministrative indipendenti")
        || value.starts_with("commissari straordinari governativi")
        || value.starts_with("organi costituzionali e di rilievo costituzionale")
        || value.starts_with("aziende ed amministrazioni dello stato ad ordinamento autonomo")
    {
        pair("Ministero / Ente statale")
    } else if value.starts_with("forze di polizia") {
        pair("Forze dell'ordine")
    } else if value.starts_with("aziende sanitarie locali") {
        Some((SANITA, "ASL / ASST / Distretto sanitario"))
    } else if value.starts_with("aziende ospedaliere") {
        Some((SANITA, "Ospedale / Azienda ospedaliera"))
    } else if value.starts_with("istituti zooprofilattici sperimentali")
        || value.starts_with("agenzie regionali sanitarie")
    {
        Some((SANITA, "Altro ente sanitario"))
    } else if value.starts_with("unioni di comuni")
        || value.starts_with("consorzi tra amministrazioni locali")
        || value.starts_with("consorzi di bacino imbrifero")
        || value.starts_with("enti di regolazione dei servizi idrici")
        || value.starts_with("parchi nazionali")
        || value.starts_with("autorita' portuali")
        || value.starts_with("autorita' di bacino")
        || value.starts_with("consorzi per l'area di sviluppo")
        || value.starts_with("aziende e consorzi pubblici territoriali per l'edilizia residenziale")
    {
        pair("Consorzio / Ente pubblico")
    } else if value.starts_with("universita' e istituti di istruzione universitaria")
        || value.starts_with("istituzioni per l'alta formazione")
        || value.starts_with("enti e istituzioni di ricerca pubblici")
        || value.starts_with("consorzi interuniversitari di ricerca")
        || value.starts_with("agenzie, enti e consorzi pubblici per il diritto allo studio")
    {
        Some((ISTRUZIONE, "Università / alta formazione"))
    } else if value.starts_with("federazioni nazionali, ordini, collegi")
        || value.starts_with("gestori di pubblici servizi")
        || value.starts_with("stazioni appaltanti")
        || value.starts_with("altri enti locali")
        || value.starts_with("aziende pubbliche di servizi alla persona")
        || value.starts_with("societa' in conto economico consolidato")
        || value.starts_with("automobile club federati aci")
        || value.starts_with("camere di commercio")
        || value.starts_with("enti pubblici non economici")
        || value.starts_with("enti pubblici produttori di servizi assistenziali")
        || value.starts_with("enti di previdenza ed assistenza sociale")
        || value.starts_with("agenzie regionali e provinciale per la rappresentanza negoziale")
    {
        pair("Altro ente pubblico")
    } else if value.starts_with("agenzie ed enti per il turismo") {
        Some((
            "Turismo e promozione territoriale",
            "Azienda di Promozione Turistica",
        ))
    } else if value.starts_with("teatri stabili") || value.starts_with("fondazioni lirico") {
        Some(("Cultura", "Teatro"))
    } else {
        None
    }
}

fn read_indicepa(
    bytes: &[u8],
    geography: &Geography,
    sink: &mut LeadSink<'_>,
) -> Result<(), String> {
    let table = Table::read(bytes, b'\t')?;
    let code = table.column("cod_amm")?;
    let name = table.column("des_amm")?;
    let comune = table.column("comune")?;
    let provincia = table.column("provincia")?;
    let regione = table.column("regione")?;
    let website = table.column("sito_istituzionale")?;
    let address = table.column("indirizzo")?;
    let cap = table.column("cap")?;
    let tipologia = table.column("tipologia_istat")?;
    let mails = (1..=5)
        .map(|index| {
            Ok((
                table.column(&format!("mail{index}"))?,
                table.column(&format!("tipo_mail{index}"))?,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    for row in &table.rows {
        let Some((category, subcategory)) = get(row, tipologia).and_then(indicepa_pair) else {
            continue;
        };
        let mut context = place_context(
            geography,
            category,
            subcategory,
            get(row, comune).unwrap_or(""),
            get(row, provincia).unwrap_or(""),
            get(row, regione).unwrap_or(""),
        );
        context.organization = owned(row.get(name));
        context.official_code = owned(row.get(code));
        context.website = owned(row.get(website));
        context.address = owned(row.get(address));
        context.postal_code = owned(row.get(cap));
        let mut ordered = mails
            .iter()
            .filter_map(|(mail, kind)| {
                get(row, *mail).map(|email| {
                    (
                        email,
                        get(row, *kind).is_some_and(|kind| kind.eq_ignore_ascii_case("pec")),
                    )
                })
            })
            .collect::<Vec<_>>();
        ordered.sort_by_key(|(_, pec)| *pec);
        for (email, pec) in ordered {
            sink.push(email, pec, &context);
        }
    }
    Ok(())
}

pub(crate) fn miur_grade(tipologia: &str) -> &'static str {
    let value = tipologia.to_uppercase();
    if value.contains("INFANZIA") {
        "Infanzia"
    } else if value.contains("PRIMARIA") {
        "Primaria"
    } else if value.contains("PRIMO GRADO") {
        "Secondaria di primo grado"
    } else if value.contains("COMPRENSIVO") {
        "Istituto comprensivo"
    } else if value.contains("CENTRO TERRITORIALE") {
        "Centro territoriale / CPIA"
    } else {
        "Secondaria di secondo grado"
    }
}

pub(crate) fn miur_institute_grade(code: &str) -> &'static str {
    match code.get(2..4).map(str::to_ascii_uppercase).as_deref() {
        Some("AA") => "Infanzia",
        Some("EE") => "Primaria",
        Some("MM") => "Secondaria di primo grado",
        Some("IC") => "Istituto comprensivo",
        Some("CT") => "Centro territoriale / CPIA",
        _ => "Secondaria di secondo grado",
    }
}

fn read_miur(
    bytes: &[u8],
    geography: &Geography,
    statali: bool,
    sink: &mut LeadSink<'_>,
) -> Result<(), String> {
    let table = Table::read(bytes, b',')?;
    let code = table.column("codicescuola")?;
    let name = table.column("denominazionescuola")?;
    let address = table.column("indirizzoscuola")?;
    let cap = table.column("capscuola")?;
    let comune = table.column("descrizionecomune")?;
    let provincia = table.column("provincia")?;
    let regione = table.column("regione")?;
    let tipologia = table.column("descrizionetipologiagradoistruzionescuola")?;
    let email = table.column("indirizzoemailscuola")?;
    let pec = table.column("indirizzopecscuola")?;
    let website = table.column("sitowebscuola")?;
    let institute = if statali {
        Some((
            table.column("codiceistitutoriferimento")?,
            table.column("denominazioneistitutoriferimento")?,
            table.column("indicazionesededirettivo")?,
        ))
    } else {
        None
    };
    let mut rows = table.rows.iter().collect::<Vec<_>>();
    if let Some((_, _, head)) = institute {
        rows.sort_by_key(|row| {
            !get(row, head).is_some_and(|value| value.eq_ignore_ascii_case("si"))
        });
    }
    for row in rows {
        for (column, is_pec) in [(email, false), (pec, true)] {
            let Some(address_value) = get(row, column) else {
                continue;
            };
            let local = address_value.split('@').next().unwrap_or("");
            let institute_code = institute.and_then(|(code_col, _, _)| get(row, code_col));
            let institute_level =
                institute_code.is_some_and(|code| code.eq_ignore_ascii_case(local));
            let (subcategory, organization, official) =
                match (institute_level, institute_code, institute) {
                    (true, Some(code_value), Some((_, name_col, _))) => (
                        if miur_grade(get(row, tipologia).unwrap_or(""))
                            == "Centro territoriale / CPIA"
                        {
                            "Centro territoriale / CPIA"
                        } else {
                            miur_institute_grade(code_value)
                        },
                        owned(row.get(name_col)),
                        Some(code_value.to_owned()),
                    ),
                    _ => (
                        miur_grade(get(row, tipologia).unwrap_or("")),
                        owned(row.get(name)),
                        owned(row.get(code)),
                    ),
                };
            let mut context = place_context(
                geography,
                ISTRUZIONE,
                subcategory,
                get(row, comune).unwrap_or(""),
                get(row, provincia).unwrap_or(""),
                get(row, regione).unwrap_or(""),
            );
            context.organization = organization;
            context.official_code = official;
            context.website = owned(row.get(website));
            context.address = owned(row.get(address));
            context.postal_code = owned(row.get(cap));
            sink.push(address_value, is_pec, &context);
        }
    }
    Ok(())
}

fn iccu_json(bytes: &[u8]) -> Result<serde_json::Value, String> {
    if bytes.starts_with(b"PK") {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .map_err(|error| format!("Archivio ICCU non leggibile: {error}"))?;
        let index = (0..archive.len())
            .find(|index| {
                archive
                    .by_index(*index)
                    .is_ok_and(|entry| entry.name().is_ok_and(|name| name.ends_with(".json")))
            })
            .ok_or_else(|| "Archivio ICCU senza file JSON".to_owned())?;
        let mut text = String::new();
        archive
            .by_index(index)
            .map_err(|error| format!("Archivio ICCU non leggibile: {error}"))?
            .take(MAX_DATASET_BYTES as u64)
            .read_to_string(&mut text)
            .map_err(|error| format!("Archivio ICCU non leggibile: {error}"))?;
        serde_json::from_str(&text).map_err(|error| format!("JSON ICCU non valido: {error}"))
    } else {
        serde_json::from_slice(bytes).map_err(|error| format!("JSON ICCU non valido: {error}"))
    }
}

fn read_iccu(bytes: &[u8], geography: &Geography, sink: &mut LeadSink<'_>) -> Result<(), String> {
    let document = iccu_json(bytes)?;
    let libraries = document
        .get("biblioteche")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "Elenco ICCU senza biblioteche".to_owned())?;
    let text = |value: &serde_json::Value, pointer: &str| {
        owned(value.pointer(pointer).and_then(serde_json::Value::as_str))
    };
    for library in libraries {
        let contacts = library
            .get("contatti")
            .and_then(serde_json::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let contact = |kind: &'static str| {
            contacts
                .iter()
                .filter(move |entry| {
                    entry
                        .get("tipo")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|value| value.eq_ignore_ascii_case(kind))
                })
                .filter_map(|entry| {
                    present(entry.get("valore").and_then(serde_json::Value::as_str))
                })
        };
        let mut context = place_context(
            geography,
            "Cultura",
            "Biblioteca",
            &text(library, "/indirizzo/comune/nome").unwrap_or_default(),
            &text(library, "/indirizzo/provincia/sigla").unwrap_or_default(),
            &text(library, "/indirizzo/regione").unwrap_or_default(),
        );
        context.organization = text(library, "/denominazioni/ufficiale");
        context.official_code = text(library, "/codici-identificativi/isil");
        context.address = text(library, "/indirizzo/via-piazza");
        context.postal_code = text(library, "/indirizzo/cap");
        context.website = contact("url").next().map(str::to_owned);
        for email in contact("e-mail") {
            sink.push(email, false, &context);
        }
        for email in contact("pec") {
            sink.push(email, true, &context);
        }
    }
    Ok(())
}

fn read_misericordie(
    bytes: &[u8],
    geography: &Geography,
    sink: &mut LeadSink<'_>,
) -> Result<(), String> {
    let rows: Vec<serde_json::Value> = serde_json::from_slice(bytes)
        .map_err(|error| format!("Elenco Misericordie non valido: {error}"))?;
    let field = |row: &serde_json::Value, key: &str| {
        owned(row.get(key).and_then(serde_json::Value::as_str))
    };
    for row in &rows {
        let Some(email) = row
            .get("mail")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| present(Some(value)))
        else {
            continue;
        };
        let comune = field(row, "comune");
        let provincia = field(row, "provincia");
        let regione = field(row, "regione");
        let mut context = place_context(
            geography,
            "Associazioni",
            "Volontariato / solidarietà",
            comune.as_deref().unwrap_or(""),
            provincia.as_deref().unwrap_or(""),
            regione.as_deref().unwrap_or(""),
        );
        context.organization = field(row, "misericordia");
        context.address = field(row, "indirizzo");
        context.postal_code = field(row, "cap");
        context.website = field(row, "sito_web");
        context.official_code = field(row, "codfisc");
        sink.push(email, false, &context);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geography() -> Geography {
        let db = crate::test_support::migrated_db();
        Geography::load(&db).unwrap()
    }

    fn pairs(leads: &[LeadAccumulator]) -> Vec<(String, String, String)> {
        leads
            .iter()
            .map(|lead| {
                (
                    lead.comparison_key.clone(),
                    lead.context.subcategory.clone().unwrap_or_default(),
                    lead.context.organization.clone().unwrap_or_default(),
                )
            })
            .collect()
    }

    #[test]
    fn indicepa_keeps_mapped_public_bodies_and_skips_excluded_ones() {
        let text = "\u{feff}cod_amm\tdes_amm\tComune\tnome_resp\tcogn_resp\tCap\tProvincia\tRegione\tsito_istituzionale\tIndirizzo\ttitolo_resp\ttipologia_istat\ttipologia_amm\tacronimo\tcf_validato\tcf\tmail1\ttipo_mail1\tmail2\ttipo_mail2\tmail3\ttipo_mail3\tmail4\ttipo_mail4\tmail5\ttipo_mail5\n\
c_a794\tComune di Bergamo\tBergamo\t\t\t24121\tBG\tLombardia\twww.comune.bergamo.it\tPiazza Matteotti 27\t\tComuni e loro Consorzi e Associazioni\tPubbliche Amministrazioni\t\tS\t1\tprotocollo@cert.comune.bergamo.it\tPec\tinfo@comune.bergamo.it\tAltro\tnull\tnull\tnull\tnull\tnull\tnull\n\
asl_x\tASL Esempio\tBergamo\t\t\t24121\tBG\tLombardia\t\t\t\tAziende Sanitarie Locali\tPubbliche Amministrazioni\t\tS\t2\tasl@example.it\tAltro\tnull\tnull\tnull\tnull\tnull\tnull\tnull\tnull\n\
cm_x\tComunita' Montana Valle Seriana\tClusone\t\t\t24023\tBG\tLombardia\t\t\t\tComunita' Montane e loro Consorzi e Associazioni\tPubbliche Amministrazioni\t\tS\t3\tinfo@cmvalleseriana.it\tAltro\tnull\tnull\tnull\tnull\tnull\tnull\tnull\tnull\n\
scu_x\tScuola Esempio\tBergamo\t\t\t24121\tBG\tLombardia\t\t\t\tIstituti di Istruzione Statale di Ogni Ordine e Grado\tPubbliche Amministrazioni\t\tS\t4\tscuola@example.it\tAltro\tnull\tnull\tnull\tnull\tnull\tnull\tnull\tnull\n";
        let leads = leads_from_dataset(
            Dataset::IndicePa,
            text.as_bytes(),
            "https://x.test",
            &geography(),
            "now",
        )
        .unwrap();
        assert_eq!(
            pairs(&leads),
            vec![
                (
                    "info@comune.bergamo.it".to_owned(),
                    "Comune".to_owned(),
                    "Comune di Bergamo".to_owned()
                ),
                (
                    "protocollo@cert.comune.bergamo.it".to_owned(),
                    "Comune".to_owned(),
                    "Comune di Bergamo".to_owned()
                ),
                (
                    "asl@example.it".to_owned(),
                    "ASL / ASST / Distretto sanitario".to_owned(),
                    "ASL Esempio".to_owned()
                ),
                (
                    "info@cmvalleseriana.it".to_owned(),
                    "Comunità montana".to_owned(),
                    "Comunita' Montana Valle Seriana".to_owned()
                ),
            ]
        );
        assert_eq!(leads[0].context.regione.as_deref(), Some("Lombardia"));
        assert_eq!(leads[0].context.official_code.as_deref(), Some("c_a794"));
        assert_eq!(leads[2].context.category.as_deref(), Some("Sanità"));
    }

    #[test]
    fn miur_statali_use_the_institute_for_shared_mailboxes() {
        let text = "ANNOSCOLASTICO,AREAGEOGRAFICA,REGIONE,PROVINCIA,CODICEISTITUTORIFERIMENTO,DENOMINAZIONEISTITUTORIFERIMENTO,CODICESCUOLA,DENOMINAZIONESCUOLA,INDIRIZZOSCUOLA,CAPSCUOLA,CODICECOMUNESCUOLA,DESCRIZIONECOMUNE,DESCRIZIONECARATTERISTICASCUOLA,DESCRIZIONETIPOLOGIAGRADOISTRUZIONESCUOLA,INDICAZIONESEDEDIRETTIVO,INDICAZIONESEDEOMNICOMPRENSIVO,INDIRIZZOEMAILSCUOLA,INDIRIZZOPECSCUOLA,SITOWEBSCUOLA,SEDESCOLASTICA\n\
202627,NORD EST,VENETO,VERONA,VRIC85900V,IC CESARI,VREE859044,ANNA FRANK,PIAZZA IV NOVEMBRE,37064,G945,POVEGLIANO VERONESE,NORMALE,SCUOLA PRIMARIA,NO,Non Disponibile,VRIC85900V@istruzione.it,Non Disponibile,www.comprensivocesari.edu.it,SI\n\
202627,NORD EST,VENETO,VERONA,VRIC85900V,IC CESARI,VRAA85901X,RODARI,VIA ROMA,37064,G945,POVEGLIANO VERONESE,NORMALE,SCUOLA INFANZIA,NO,Non Disponibile,infanzia.rodari@example.it,Non Disponibile,Non Disponibile,SI\n";
        let leads = leads_from_dataset(
            Dataset::MiurStatali,
            text.as_bytes(),
            "https://x.test",
            &geography(),
            "now",
        )
        .unwrap();
        assert_eq!(
            pairs(&leads),
            vec![
                (
                    "vric85900v@istruzione.it".to_owned(),
                    "Istituto comprensivo".to_owned(),
                    "IC CESARI".to_owned()
                ),
                (
                    "infanzia.rodari@example.it".to_owned(),
                    "Infanzia".to_owned(),
                    "RODARI".to_owned()
                ),
            ]
        );
        assert_eq!(leads[0].context.provincia.as_deref(), Some("Verona"));
    }

    #[test]
    fn dataset_skips_automated_mailboxes() {
        let json = r#"{"biblioteche":[{"denominazioni":{"ufficiale":"Biblioteca X"},"indirizzo":{"comune":{"nome":"Agrigento"},"provincia":{"sigla":"AG"},"regione":"SICILIA"},"contatti":[{"tipo":"E-mail","valore":"noreply@comune.agrigento.it"},{"tipo":"E-mail","valore":"biblioteca@comune.agrigento.it"}]}]}"#;
        let leads = leads_from_dataset(
            Dataset::IccuBiblioteche,
            json.as_bytes(),
            "https://x.test",
            &geography(),
            "now",
        )
        .unwrap();
        assert_eq!(leads.len(), 1);
        assert_eq!(leads[0].email(), "biblioteca@comune.agrigento.it");
    }

    #[test]
    fn iccu_reads_library_emails_and_location() {
        let json = r#"{"biblioteche":[{"codici-identificativi":{"isil":"IT-AG0007"},"denominazioni":{"ufficiale":"Biblioteca Comunale Franco La Rocca"},"indirizzo":{"via-piazza":"Piazzale Aldo Moro 3","cap":"92100","comune":{"nome":"Agrigento"},"provincia":{"sigla":"AG"},"regione":"SICILIA"},"contatti":[{"tipo":"E-mail","valore":"biblioteca.larocca@comune.agrigento.it"},{"tipo":"PEC","valore":"servizio.protocollo@pec.comune.agrigento.it"},{"tipo":"Url","valore":"http://www.opacagrigento.it"}]}]}"#;
        let leads = leads_from_dataset(
            Dataset::IccuBiblioteche,
            json.as_bytes(),
            "https://x.test",
            &geography(),
            "now",
        )
        .unwrap();
        assert_eq!(leads.len(), 2);
        assert_eq!(leads[0].context.subcategory.as_deref(), Some("Biblioteca"));
        assert_eq!(leads[0].context.regione.as_deref(), Some("Sicilia"));
        assert_eq!(
            leads[0].context.website.as_deref(),
            Some("http://www.opacagrigento.it")
        );
    }

    #[test]
    fn misericordie_json_reads_email_and_location() {
        let json = r#"[{"misericordia":"ABBADIA SAN SALVATORE","indirizzo":"Abbadia San Salvatore (SI), Via Remedi 3","comune":"Abbadia San Salvatore","cap":"53021","provincia":"Siena","regione":"Toscana","mail":"abbadia@misericordie.org","sito_web":"www.misericordia.test","codfisc":"00251210522"},{"misericordia":"SENZA MAIL","comune":"Siena","provincia":"Siena","regione":"Toscana","mail":""}]"#;
        let leads = leads_from_dataset(
            Dataset::Misericordie,
            json.as_bytes(),
            "https://x.test",
            &geography(),
            "now",
        )
        .unwrap();
        assert_eq!(leads.len(), 1);
        assert_eq!(
            leads[0].context.subcategory.as_deref(),
            Some("Volontariato / solidarietà")
        );
        assert_eq!(
            leads[0].context.comune.as_deref(),
            Some("Abbadia San Salvatore")
        );
        assert_eq!(leads[0].context.provincia.as_deref(), Some("Siena"));
        assert_eq!(leads[0].context.regione.as_deref(), Some("Toscana"));
        assert_eq!(
            leads[0].context.organization.as_deref(),
            Some("ABBADIA SAN SALVATORE")
        );
    }

    #[test]
    fn miur_listing_picks_the_newest_file() {
        let html = r#"<a href="SCUANAGRAFESTAT20252620250901.csv">x</a><a href="SCUANAGRAFESTAT20262720260901.csv">y</a>"#;
        assert_eq!(
            latest_file_url(Dataset::MiurStatali, html).as_deref(),
            Some(
                "https://dati.istruzione.it/opendata/opendata/catalogo/elements1/SCUANAGRAFESTAT20262720260901.csv"
            )
        );
    }
}
