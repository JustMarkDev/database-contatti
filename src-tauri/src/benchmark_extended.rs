use crate::benchmark::{ReviewedCase, reviewed_corpus};

fn leak(value: String) -> &'static str {
    Box::leak(value.into_boxed_str())
}

fn case(
    id: &str,
    evidence: &str,
    category: &str,
    subcategory: Option<&str>,
    contact_kind: &str,
    country: &str,
    geography: Option<&str>,
) -> ReviewedCase {
    let evidence = match geography {
        Some(city) if !evidence.contains(city) => format!("{evidence}, {city}"),
        _ => evidence.to_owned(),
    };
    ReviewedCase {
        id: leak(id.to_owned()),
        evidence: leak(evidence),
        category: leak(category.to_owned()),
        subcategory: subcategory.map(|value| leak(value.to_owned())),
        contact_kind: leak(contact_kind.to_owned()),
        country: leak(country.to_owned()),
        geography: geography.map(|value| leak(value.to_owned())),
    }
}

fn variant(base: &ReviewedCase, tag: &str, evidence: String) -> ReviewedCase {
    ReviewedCase {
        id: leak(format!("{tag}-{}", base.id)),
        evidence: leak(evidence),
        category: base.category,
        subcategory: base.subcategory,
        contact_kind: base.contact_kind,
        country: base.country,
        geography: base.geography,
    }
}

fn legal_suffix(category: &str) -> &'static str {
    match category {
        "Istruzione" => "Istituto scolastico",
        "Pubblica amministrazione" => "Ente pubblico",
        "Sanità" => "Azienda sanitaria",
        "Associazioni" => "APS",
        "Enti religiosi" => "Ente ecclesiastico",
        "Cultura" => "Ente culturale",
        "Turismo e promozione territoriale" => "Operatore turistico",
        _ => "Ente",
    }
}

fn typo_word(evidence: &str) -> String {
    let mut parts = evidence
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let target = parts
        .iter()
        .enumerate()
        .filter(|(_, word)| word.chars().filter(|ch| ch.is_alphabetic()).count() > 6)
        .max_by_key(|(_, word)| word.chars().filter(|ch| ch.is_alphabetic()).count())
        .map(|(index, _)| index);
    if let Some(index) = target {
        let chars = parts[index].chars().collect::<Vec<_>>();
        let mid = chars.len() / 2;
        if mid > 0 && mid < chars.len() {
            let mut swapped = chars.clone();
            swapped.swap(mid - 1, mid);
            parts[index] = swapped.into_iter().collect();
        }
    }
    parts.join(" ")
}

fn short_evidence(base: &ReviewedCase) -> String {
    let prefix = base
        .evidence
        .split_whitespace()
        .take(4)
        .collect::<Vec<_>>()
        .join(" ");
    match base.geography {
        Some(city) => format!("{prefix}, {city}"),
        None => prefix,
    }
}

fn poison_evidence(base: &ReviewedCase) -> String {
    const WRONG: [&str; 4] = ["Roma", "Milano", "Napoli", "Torino"];
    let wrong = WRONG
        .iter()
        .find(|city| {
            base.geography
                .is_none_or(|gold| !gold.eq_ignore_ascii_case(city))
        })
        .copied()
        .unwrap_or("Roma");
    format!("{}, {wrong}", base.evidence)
}

fn taxonomy_cases() -> Vec<ReviewedCase> {
    vec![
        case(
            "tax-avis-comunale",
            "AVIS Comunale di Bergamo",
            "Associazioni",
            Some("AVIS"),
            "istituzionale",
            "Italia",
            Some("Bergamo"),
        ),
        case(
            "tax-avis-provinciale",
            "AVIS Provinciale di Milano",
            "Associazioni",
            Some("AVIS"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-avis-sede",
            "AVIS - Associazione Volontari Italiani del Sangue, sede di Torino",
            "Associazioni",
            Some("AVIS"),
            "istituzionale",
            "Italia",
            Some("Torino"),
        ),
        case(
            "tax-unitalsi-sottosezione",
            "Unitalsi Sottosezione di Brescia",
            "Enti religiosi",
            Some("Unitalsi"),
            "istituzionale",
            "Italia",
            Some("Brescia"),
        ),
        case(
            "tax-unitalsi-sezione",
            "UNITALSI Sezione Lombarda, Milano",
            "Enti religiosi",
            Some("Unitalsi"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-arci-circolo",
            "Circolo ARCI Casa del Popolo di Bologna",
            "Associazioni",
            Some("Circolo ricreativo / ARCI"),
            "istituzionale",
            "Italia",
            Some("Bologna"),
        ),
        case(
            "tax-casa-popolo",
            "Casa del Popolo di Reggio Emilia",
            "Associazioni",
            Some("Circolo ricreativo / ARCI"),
            "istituzionale",
            "Italia",
            Some("Reggio Emilia"),
        ),
        case(
            "tax-cai-sezione",
            "CAI Sezione di Torino",
            "Associazioni",
            Some("CAI"),
            "istituzionale",
            "Italia",
            Some("Torino"),
        ),
        case(
            "tax-alpini-gruppo",
            "Associazione Nazionale Alpini - Gruppo di Bergamo",
            "Associazioni",
            Some("Alpini"),
            "istituzionale",
            "Italia",
            Some("Bergamo"),
        ),
        case(
            "tax-noi-sede",
            "NOI Associazione - sede di Roma",
            "Associazioni",
            Some("NOI"),
            "istituzionale",
            "Italia",
            Some("Roma"),
        ),
        case(
            "tax-lions-club",
            "Lions Club Milano Host",
            "Associazioni",
            Some("Lions"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-rotary-club",
            "Rotary Club Torino",
            "Associazioni",
            Some("Rotary"),
            "istituzionale",
            "Italia",
            Some("Torino"),
        ),
        case(
            "tax-frati-minori",
            "Frati Minori Convento di Assisi",
            "Enti religiosi",
            Some("Frati Minori"),
            "istituzionale",
            "Italia",
            Some("Assisi"),
        ),
        case(
            "tax-domenicani",
            "Domenicani - Convento di Bologna",
            "Enti religiosi",
            Some("Domenicani"),
            "istituzionale",
            "Italia",
            Some("Bologna"),
        ),
        case(
            "tax-agostiniani",
            "Agostiniani Convento di Roma",
            "Enti religiosi",
            Some("Agostiniani"),
            "istituzionale",
            "Italia",
            Some("Roma"),
        ),
        case(
            "tax-salesiani",
            "Salesiani Istituto Don Bosco, Torino",
            "Enti religiosi",
            Some("Salesiani"),
            "istituzionale",
            "Italia",
            Some("Torino"),
        ),
        case(
            "tax-caritas",
            "Caritas Diocesana di Milano",
            "Enti religiosi",
            Some("Caritas / ente caritativo religioso"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-cpia",
            "CPIA - Centro Provinciale Istruzione Adulti di Milano",
            "Istruzione",
            Some("Centro territoriale / CPIA"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-ufficio-scolastico",
            "Ufficio Scolastico Territoriale di Bergamo",
            "Istruzione",
            Some("Ufficio scolastico territoriale"),
            "istituzionale",
            "Italia",
            Some("Bergamo"),
        ),
        case(
            "tax-tribunale",
            "Tribunale di Milano",
            "Pubblica amministrazione",
            Some("Tribunale / Ufficio giudiziario"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-comunita-montana",
            "Comunità Montana Val Brembana",
            "Pubblica amministrazione",
            Some("Comunità montana"),
            "istituzionale",
            "Italia",
            Some("Bergamo"),
        ),
        case(
            "tax-consorzio-bonifica",
            "Consorzio di Bonifica dell'Emilia Centrale",
            "Pubblica amministrazione",
            Some("Consorzio / Ente pubblico"),
            "istituzionale",
            "Italia",
            None,
        ),
        case(
            "tax-assoc-culturale-aps",
            "Associazione Culturale Il Borgo APS",
            "Associazioni",
            Some("Culturale"),
            "istituzionale",
            "Italia",
            Some("Bologna"),
        ),
        case(
            "tax-fondazione-culturale",
            "Fondazione Culturale Teatro Grande",
            "Cultura",
            Some("Fondazione culturale"),
            "istituzionale",
            "Italia",
            Some("Brescia"),
        ),
        case(
            "tax-fondazione-comunitaria",
            "Fondazione Comunitaria di Milano",
            "Associazioni",
            Some("Fondazione"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-cooperativa-sociale",
            "Cooperativa Sociale La Ruota",
            "Associazioni",
            Some("Cooperativa / Terzo settore"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-assoc-generica",
            "Associazione Amici del Quartiere",
            "Associazioni",
            Some("Associazione generica"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-formazione-professionale",
            "Ente di Formazione Professionale Accademia del Lavoro",
            "Istruzione",
            Some("Formazione professionale"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-accademia-belle-arti",
            "Accademia di Belle Arti di Brera",
            "Istruzione",
            Some("Università / alta formazione"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-asst",
            "ASST Grande Ospedale Metropolitano Niguarda",
            "Sanità",
            Some("ASL / ASST / Distretto sanitario"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-irccs",
            "IRCCS Istituto Neurologico Carlo Besta",
            "Sanità",
            Some("Clinica / IRCCS / Struttura sanitaria"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-ospedale",
            "Ospedale San Raffaele",
            "Sanità",
            Some("Ospedale / Azienda ospedaliera"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "tax-avis-alone",
            "AVIS",
            "Associazioni",
            Some("AVIS"),
            "istituzionale",
            "Italia",
            None,
        ),
        case(
            "tax-unitalsi-alone",
            "Unitalsi",
            "Enti religiosi",
            Some("Unitalsi"),
            "istituzionale",
            "Italia",
            None,
        ),
        case(
            "tax-arci-alone",
            "ARCI",
            "Associazioni",
            Some("Circolo ricreativo / ARCI"),
            "istituzionale",
            "Italia",
            None,
        ),
    ]
}

fn geography_cases() -> Vec<ReviewedCase> {
    vec![
        case(
            "geo-comune-milano",
            "Comune di Milano, Piazza della Scala 2",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "geo-roma-capitale",
            "Comune di Roma Capitale",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Roma"),
        ),
        case(
            "geo-scuola-torino",
            "Scuola Primaria Statale Giosuè Carducci, Via Roma 10, 10100 Torino",
            "Istruzione",
            Some("Primaria"),
            "istituzionale",
            "Italia",
            Some("Torino"),
        ),
        case(
            "geo-parrocchia-firenze",
            "Parrocchia di Santa Maria Novella, Firenze",
            "Enti religiosi",
            Some("Parrocchia"),
            "istituzionale",
            "Italia",
            Some("Firenze"),
        ),
        case(
            "geo-assoc-bologna",
            "Associazione Culturale Il Borgo, Via Indipendenza 5, 40121 Bologna",
            "Associazioni",
            Some("Culturale"),
            "istituzionale",
            "Italia",
            Some("Bologna"),
        ),
        case(
            "geo-svizzera-lugano",
            "Comune di Lugano, Canton Ticino",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Svizzera",
            Some("Lugano"),
        ),
        case(
            "geo-svizzera-bellinzona",
            "Scuola Media Bellinzona, Canton Ticino",
            "Istruzione",
            Some("Secondaria di primo grado"),
            "istituzionale",
            "Svizzera",
            Some("Bellinzona"),
        ),
        case(
            "geo-compound-reggio",
            "Comune di Reggio Emilia",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Reggio Emilia"),
        ),
        case(
            "geo-porto-la-spezia",
            "Autorità Portuale della Spezia",
            "Pubblica amministrazione",
            Some("Consorzio / Ente pubblico"),
            "istituzionale",
            "Italia",
            Some("La Spezia"),
        ),
        case(
            "geo-accent-castello",
            "Comune di Città di Castello",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Città di Castello"),
        ),
        case(
            "geo-mail-parrocchia",
            "Parrocchia San Marco, info@parrocchiasanmarco.it, Venezia",
            "Enti religiosi",
            Some("Parrocchia"),
            "istituzionale",
            "Italia",
            Some("Venezia"),
        ),
        case(
            "geo-email-comune",
            "comune.milano@pec.it",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "geo-cap-milano",
            "Scuola dell'Infanzia, 20121 Milano",
            "Istruzione",
            Some("Infanzia"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "geo-province-monza",
            "Comune di Monza (MB)",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Monza"),
        ),
        case(
            "geo-region-aosta",
            "Comune di Aosta, Valle d'Aosta",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Aosta"),
        ),
        case(
            "geo-ambiguous-pesaro",
            "Comune di Pesaro",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Pesaro"),
        ),
        case(
            "geo-ambiguous-bolzano",
            "Comune di Bolzano/Bozen",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Bolzano"),
        ),
        case(
            "geo-ambiguous-san-donato",
            "Comune di San Donato Milanese",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("San Donato Milanese"),
        ),
        case(
            "geo-no-city",
            "Associazione Culturale Il Borgo APS",
            "Associazioni",
            Some("Culturale"),
            "istituzionale",
            "Italia",
            None,
        ),
        case(
            "geo-domain-proloco",
            "segreteria@prolocobassano.it",
            "Turismo e promozione territoriale",
            Some("Pro Loco"),
            "istituzionale",
            "Italia",
            Some("Bassano del Grappa"),
        ),
        case(
            "geo-homepage-verona",
            "www.comune.verona.it",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Verona"),
        ),
        case(
            "geo-svizzera-mendrisio",
            "Comune di Mendrisio, Svizzera",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Svizzera",
            Some("Mendrisio"),
        ),
        case(
            "poison-province-milano",
            "Comune di Milano, Provincia di Roma",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "poison-city-torino",
            "Scuola Primaria di Torino, Roma",
            "Istruzione",
            Some("Primaria"),
            "istituzionale",
            "Italia",
            Some("Torino"),
        ),
        case(
            "poison-region-firenze",
            "Parrocchia di Firenze, Regione Lazio",
            "Enti religiosi",
            Some("Parrocchia"),
            "istituzionale",
            "Italia",
            Some("Firenze"),
        ),
    ]
}

fn fuzz_hard_cases() -> Vec<ReviewedCase> {
    vec![
        case(
            "fuzz-hard-ocr-comune",
            "C0MUNE DI MILAN0",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "fuzz-hard-typo-scuola",
            "Scoula Primaria Statale Manzoni",
            "Istruzione",
            Some("Primaria"),
            "istituzionale",
            "Italia",
            None,
        ),
        case(
            "fuzz-hard-upper-parrocchia",
            "PARROCCHIA SAN GIUSEPPE",
            "Enti religiosi",
            Some("Parrocchia"),
            "istituzionale",
            "Italia",
            None,
        ),
        case(
            "fuzz-hard-avis",
            "AVIS",
            "Associazioni",
            Some("AVIS"),
            "istituzionale",
            "Italia",
            None,
        ),
        case(
            "fuzz-hard-generic-assoc",
            "Associazione",
            "Associazioni",
            Some("Associazione generica"),
            "istituzionale",
            "Italia",
            None,
        ),
        case(
            "fuzz-hard-placeholder",
            "info@example.com, Associazione Culturale",
            "Associazioni",
            Some("Culturale"),
            "istituzionale",
            "Italia",
            None,
        ),
        case(
            "fuzz-hard-fondazione-teatro",
            "Fondazione Teatro alla Scala ONLUS",
            "Cultura",
            Some("Fondazione culturale"),
            "istituzionale",
            "Italia",
            Some("Milano"),
        ),
        case(
            "fuzz-hard-parrocchia-bologna",
            "Parrocchia di Sant'Antonio, Bologna",
            "Enti religiosi",
            Some("Parrocchia"),
            "istituzionale",
            "Italia",
            Some("Bologna"),
        ),
        case(
            "fuzz-hard-comune-phone",
            "Comune di Bergamo, tel. 035 123456",
            "Pubblica amministrazione",
            Some("Comune"),
            "istituzionale",
            "Italia",
            Some("Bergamo"),
        ),
        case(
            "fuzz-hard-salesiani-scuola",
            "Istituto Salesiano Don Bosco, Torino",
            "Enti religiosi",
            Some("Salesiani"),
            "istituzionale",
            "Italia",
            Some("Torino"),
        ),
    ]
}

pub fn extended_corpus() -> Vec<ReviewedCase> {
    let base = reviewed_corpus();
    let mut cases = base.clone();
    for item in base.iter().filter(|item| !item.category.starts_with("__")) {
        cases.push(variant(item, "fuzz-upper", item.evidence.to_uppercase()));
        cases.push(variant(
            item,
            "fuzz-suffix",
            format!("{} - {}", item.evidence, legal_suffix(item.category)),
        ));
        cases.push(variant(item, "fuzz-typo", typo_word(item.evidence)));
        cases.push(variant(item, "fuzz-short", short_evidence(item)));
        cases.push(variant(item, "poison-geo", poison_evidence(item)));
    }
    cases.extend(taxonomy_cases());
    cases.extend(geography_cases());
    cases.extend(fuzz_hard_cases());
    cases
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_corpus_ids_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for case in extended_corpus() {
            assert!(seen.insert(case.id.to_owned()), "duplicate id {}", case.id);
        }
    }
}
