use serde::Serialize;

mod geography;

pub(crate) use geography::*;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct LeadDirectory {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    pub(crate) publisher: &'static str,
    pub(crate) landing_url: &'static str,
    pub(crate) category: &'static str,
    pub(crate) subcategory: &'static str,
    pub(crate) note: &'static str,
    pub(crate) data_url: Option<&'static str>,
    pub(crate) prefix: Option<&'static str>,
    pub(crate) regions: Option<&'static [&'static str]>,
    pub(crate) dataset: Option<crate::public_datasets::Dataset>,
}

const fn directory(
    id: &'static str,
    name: &'static str,
    publisher: &'static str,
    landing_url: &'static str,
    category: &'static str,
    subcategory: &'static str,
    note: &'static str,
) -> LeadDirectory {
    LeadDirectory {
        id,
        name,
        publisher,
        landing_url,
        category,
        subcategory,
        note,
        data_url: None,
        prefix: None,
        regions: None,
        dataset: None,
    }
}

#[allow(clippy::too_many_arguments)]
const fn directory_in_regions(
    id: &'static str,
    name: &'static str,
    publisher: &'static str,
    landing_url: &'static str,
    regions: &'static [&'static str],
    category: &'static str,
    subcategory: &'static str,
    note: &'static str,
) -> LeadDirectory {
    LeadDirectory {
        regions: Some(regions),
        ..directory(
            id,
            name,
            publisher,
            landing_url,
            category,
            subcategory,
            note,
        )
    }
}

#[allow(clippy::too_many_arguments)]
const fn data_directory(
    id: &'static str,
    name: &'static str,
    publisher: &'static str,
    landing_url: &'static str,
    data_url: &'static str,
    category: &'static str,
    subcategory: &'static str,
    note: &'static str,
) -> LeadDirectory {
    LeadDirectory {
        data_url: Some(data_url),
        ..directory(
            id,
            name,
            publisher,
            landing_url,
            category,
            subcategory,
            note,
        )
    }
}

#[allow(clippy::too_many_arguments)]
const fn directory_with_prefix(
    id: &'static str,
    name: &'static str,
    publisher: &'static str,
    landing_url: &'static str,
    prefix: &'static str,
    regions: &'static [&'static str],
    category: &'static str,
    subcategory: &'static str,
    note: &'static str,
) -> LeadDirectory {
    LeadDirectory {
        prefix: Some(prefix),
        regions: Some(regions),
        ..directory(
            id,
            name,
            publisher,
            landing_url,
            category,
            subcategory,
            note,
        )
    }
}

#[allow(clippy::too_many_arguments)]
const fn dataset_directory(
    id: &'static str,
    name: &'static str,
    publisher: &'static str,
    landing_url: &'static str,
    data_url: &'static str,
    dataset: crate::public_datasets::Dataset,
    category: &'static str,
    subcategory: &'static str,
    note: &'static str,
) -> LeadDirectory {
    LeadDirectory {
        data_url: Some(data_url),
        dataset: Some(dataset),
        ..directory(
            id,
            name,
            publisher,
            landing_url,
            category,
            subcategory,
            note,
        )
    }
}

#[allow(clippy::too_many_arguments)]
const fn directory_under(
    id: &'static str,
    name: &'static str,
    publisher: &'static str,
    landing_url: &'static str,
    prefix: &'static str,
    category: &'static str,
    subcategory: &'static str,
    note: &'static str,
) -> LeadDirectory {
    LeadDirectory {
        prefix: Some(prefix),
        ..directory(
            id,
            name,
            publisher,
            landing_url,
            category,
            subcategory,
            note,
        )
    }
}

const RELIGIOSI: &str = "Enti religiosi";
const PRO_LOCO_CATEGORY: &str = "Turismo e promozione territoriale";

pub(crate) const DIRECTORIES: &[LeadDirectory] = &[
    dataset_directory(
        "indicepa",
        "IndicePA: enti pubblici",
        "AgID - Indice dei domicili digitali della PA",
        "https://indicepa.gov.it/ipa-dati/dataset/amministrazioni",
        "https://indicepa.gov.it/ipa-dati/dataset/502ff370-1b2c-4310-94c7-f39ceb7500e3/resource/3ed63523-ff9c-41f6-a6fe-980f3d9e501f/download/amministrazioni.txt",
        crate::public_datasets::Dataset::IndicePa,
        "Pubblica amministrazione",
        "Comune",
        "Comuni, unioni, comunità montane, province, regioni, ministeri, università, AFAM, enti per il turismo, teatri pubblici, sanità, forze dell'ordine, ordini professionali e altri enti pubblici con email e PEC ufficiali. Esclusi gli istituti scolastici, coperti dal MIM.",
    ),
    dataset_directory(
        "miur-statali",
        "Scuole statali (MIM)",
        "Ministero dell'Istruzione e del Merito",
        "https://dati.istruzione.it/opendata/opendata/catalogo/elements1/leaf/?area=Scuole&datasetId=DS0400SCUANAGRAFESTAT",
        "https://dati.istruzione.it/opendata/opendata/catalogo/elements1/leaf/?area=Scuole&datasetId=DS0400SCUANAGRAFESTAT",
        crate::public_datasets::Dataset::MiurStatali,
        "Istruzione",
        "Istituto comprensivo",
        "Anagrafe ufficiale di istituti e plessi statali: infanzia, primaria, medie, superiori e CPIA con email e PEC. Usa sempre l'anno scolastico più recente.",
    ),
    dataset_directory(
        "miur-paritarie",
        "Scuole paritarie (MIM)",
        "Ministero dell'Istruzione e del Merito",
        "https://dati.istruzione.it/opendata/opendata/catalogo/elements1/leaf/?area=Scuole&datasetId=DS0410SCUANAGRAFEPAR",
        "https://dati.istruzione.it/opendata/opendata/catalogo/elements1/leaf/?area=Scuole&datasetId=DS0410SCUANAGRAFEPAR",
        crate::public_datasets::Dataset::MiurParitarie,
        "Istruzione",
        "Infanzia",
        "Anagrafe ufficiale delle scuole paritarie, molte parrocchiali e religiose, con email propria per ogni scuola.",
    ),
    dataset_directory(
        "iccu-biblioteche",
        "Anagrafe delle biblioteche italiane (ICCU)",
        "Istituto Centrale per il Catalogo Unico",
        "https://opendata.anagrafe.iccu.sbn.it/",
        "https://opendata.anagrafe.iccu.sbn.it/biblioteche.zip",
        crate::public_datasets::Dataset::IccuBiblioteche,
        "Cultura",
        "Biblioteca",
        "Tutte le biblioteche censite: comunali, ecclesiastiche, scolastiche e universitarie, con email, PEC e indirizzo.",
    ),
    directory_under(
        "dir-salesiani-case-italia",
        "Salesiani: case in Italia",
        "Salesiani Don Bosco Italia",
        "https://www.donboscoitalia.it/case/?ordr=title",
        "/casa/",
        RELIGIOSI,
        "Salesiani",
        "Tutte le case salesiane delle sei ispettorie italiane: ogni scheda ha l'email della casa.",
    ),
    directory_under(
        "dir-salesiani-nordest",
        "Salesiani Nord Est: case",
        "Ispettoria Salesiana San Marco",
        "https://www.salesianinordest.it/dove-siamo",
        "/case/",
        RELIGIOSI,
        "Salesiani",
        "Case di Veneto, Friuli Venezia Giulia e Trentino Alto Adige con email della comunità.",
    ),
    directory(
        "dir-cnos-fap-rete",
        "CNOS-FAP: rete dei centri di formazione",
        "Federazione CNOS-FAP",
        "https://www.cnos-fap.it/sites/default/files/rapporti/rete-scuole-tecniche.pdf",
        "Istruzione",
        "Formazione professionale",
        "Elenco PDF dei centri di formazione professionale salesiani con email e recapiti.",
    ),
    directory_in_regions(
        "dir-proloco-lazio-2024",
        "Pro Loco del Lazio: elenco regionale 2024",
        "Regione Lazio",
        "https://regione.lazio.it/sites/default/files/documentazione/2024/TUR-DD-G11748-10-09-2024-Allegato-1.pdf",
        &["Lazio"],
        PRO_LOCO_CATEGORY,
        "Pro Loco",
        "Elenco regionale in PDF con comune, indirizzo, email e sito di ogni Pro Loco.",
    ),
    directory_in_regions(
        "dir-proloco-lazio-2018",
        "Pro Loco del Lazio: elenco regionale 2018",
        "Regione Lazio",
        "https://regione.lazio.it/sites/default/files/documentazione/TUR_DD_G15861_06_12_2018_Allegato1_Elenco_regionale_Pro_Loco_del_Lazio.pdf",
        &["Lazio"],
        PRO_LOCO_CATEGORY,
        "Pro Loco",
        "Elenco precedente: recupera email di Pro Loco non presenti nel 2024.",
    ),
    directory(
        "dir-cai",
        "CAI: sezioni e sottosezioni",
        "Club Alpino Italiano",
        "https://www.cai.it/sezioni-territoriali/sezioni-e-sottosezioni/",
        "Associazioni",
        "CAI",
        "Elenco per regione: i siti delle sezioni diventano siti da esplorare.",
    ),
    directory(
        "dir-caritas",
        "Caritas diocesane",
        "Caritas Italiana",
        "https://www.caritas.it/caritas-diocesane/",
        RELIGIOSI,
        "Caritas / ente caritativo religioso",
        "Email e siti delle Caritas di ogni diocesi.",
    ),
    directory(
        "dir-unitalsi",
        "UNITALSI: sezioni e sottosezioni",
        "UNITALSI",
        "https://unitalsi.it/dove-siamo",
        RELIGIOSI,
        "Unitalsi",
        "Sezioni e sottosezioni con email, referenti e recapiti locali.",
    ),
    directory(
        "dir-scenario",
        "Associazione Scenario: soci",
        "Associazione Scenario",
        "https://www.associazionescenario.it/chi-siamo/i-soci",
        "Cultura",
        "Teatro",
        "Compagnie e organizzazioni teatrali con email e siti.",
    ),
    directory_in_regions(
        "dir-agis-triveneto-teatro",
        "AGIS Triveneto: associati teatro",
        "AGIS Triveneto",
        "https://www.agistriveneto.it/associati/teatro",
        &["Veneto", "Friuli Venezia Giulia", "Trentino Alto Adige"],
        "Cultura",
        "Teatro",
        "Teatri e compagnie del Triveneto: i loro siti diventano siti da esplorare.",
    ),
    directory_in_regions(
        "dir-rotary-2080",
        "Rotary: club del Distretto 2080",
        "Rotary International Distretto 2080",
        "https://www.rotary2080.org/club/",
        &["Lazio", "Sardegna"],
        "Associazioni",
        "Rotary",
        "Email dei club di Lazio e Sardegna. Altri distretti: aggiungi il loro elenco club.",
    ),
    directory_in_regions(
        "dir-rotary-2071",
        "Rotary: club del Distretto 2071",
        "Rotary International Distretto 2071",
        "https://www.rotary2071.org/club/",
        &["Toscana"],
        "Associazioni",
        "Rotary",
        "Club della Toscana: ogni pagina club ha il sito e l'email del club.",
    ),
    directory_in_regions(
        "dir-rotary-2042",
        "Rotary: club del Distretto 2042",
        "Rotary International Distretto 2042",
        "https://rotary2042.it/club/",
        &["Lombardia"],
        "Associazioni",
        "Rotary",
        "Club della Lombardia (Bergamo, Como, Lecco, Milano, Monza, Sondrio, Varese).",
    ),
    directory_in_regions(
        "dir-lions-108ib1",
        "Lions: club del Distretto 108 Ib1",
        "Lions Clubs International Distretto 108 Ib1",
        "https://www.lions108ib1.it/circoscrizioni",
        &["Lombardia"],
        "Associazioni",
        "Lions",
        "Club di Como, Lecco, Monza Brianza, Sondrio e Varese, con i referenti di zona.",
    ),
    directory_in_regions(
        "dir-fom-oratori",
        "Oratori ambrosiani (FOM)",
        "Fondazione Oratori Milanesi",
        "https://www.chiesadimilano.it/pgfom/oratori/",
        &["Lombardia"],
        RELIGIOSI,
        "Oratorio / centro giovanile",
        "Pagine e siti degli oratori della diocesi di Milano.",
    ),
    data_directory(
        "dir-anpas",
        "ANPAS: pubbliche assistenze",
        "ANPAS - Associazione Nazionale Pubbliche Assistenze",
        "https://www.anpas.org/elenco-pubbliche-assistenze/",
        "https://docs.google.com/spreadsheets/d/e/2PACX-1vT12JnptWmeDIqK42BxJKyvS4FpNSg-YACwQ10xscfbjhSWzf-6ZIb_8a-d3jyaYQ/pub?output=csv",
        "Associazioni",
        "Volontariato / solidarietà",
        "Elenco nazionale delle pubbliche assistenze ANPAS: denominazione, indirizzo, email, PEC e regione.",
    ),
    directory(
        "dir-azione-cattolica",
        "Azione Cattolica diocesana",
        "Azione Cattolica Italiana",
        "https://azionecattolica.it/diocesi/",
        RELIGIOSI,
        "Altro ente religioso",
        "Siti delle associazioni diocesane di Azione Cattolica.",
    ),
    directory_in_regions(
        "dir-diocesi-brescia",
        "Diocesi di Brescia: parrocchie e unità pastorali",
        "Diocesi di Brescia",
        "https://www.diocesi.brescia.it/wd-annuario-enti/",
        &["Lombardia"],
        RELIGIOSI,
        "Parrocchia",
        "Annuario delle parrocchie: ogni scheda riporta email, telefono e indirizzo.",
    ),
    directory_with_prefix(
        "dir-diocesi-roma",
        "Diocesi di Roma: parrocchie ed enti",
        "Diocesi di Roma",
        "https://www.diocesidiroma.it/annuarioweb/",
        "/annuarioweb/",
        &["Lazio"],
        RELIGIOSI,
        "Parrocchia",
        "Annuario diocesano: schede di parrocchie ed enti con email protette e recapiti.",
    ),
    directory_in_regions(
        "dir-diocesi-torino",
        "Diocesi di Torino: parrocchie e unità pastorali",
        "Diocesi di Torino",
        "https://www.diocesi.torino.it/site/wd-annuario-enti/",
        &["Piemonte"],
        RELIGIOSI,
        "Parrocchia",
        "Annuario delle parrocchie: schede con email parr.*@diocesi.to.it, telefono e indirizzo.",
    ),
    directory_in_regions(
        "dir-diocesi-fidenza",
        "Diocesi di Fidenza: parrocchie ed enti",
        "Diocesi di Fidenza",
        "https://www.diocesifidenza.it/wd-annuario-enti/",
        &["Emilia Romagna"],
        RELIGIOSI,
        "Parrocchia",
        "Annuario diocesano: schede con email parrocchiali, telefono e indirizzo.",
    ),
    directory_in_regions(
        "dir-diocesi-ancona",
        "Diocesi di Ancona: parrocchie ed enti",
        "Diocesi di Ancona",
        "https://www.diocesi.ancona.it/wd-annuario-enti/",
        &["Marche"],
        RELIGIOSI,
        "Parrocchia",
        "Annuario diocesano: schede con email parrocchiali, telefono e indirizzo.",
    ),
    directory_in_regions(
        "dir-diocesi-messina",
        "Diocesi di Messina: parrocchie ed enti",
        "Diocesi di Messina",
        "https://www.diocesimessina.it/wd-annuario-enti/",
        &["Sicilia"],
        RELIGIOSI,
        "Parrocchia",
        "Annuario diocesano: schede con email parrocchiali, telefono e indirizzo.",
    ),
    directory_in_regions(
        "dir-cei-brescia",
        "CEI: diocesi di Brescia",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/diocesi/80/diocesi-di-brescia",
        &["Lombardia"],
        RELIGIOSI,
        "Diocesi / curia",
        "Scheda CEI della diocesi: recapiti della curia e link alle parrocchie.",
    ),
    directory_with_prefix(
        "dir-cei-abruzzo-molise",
        "CEI: diocesi di Abruzzo-Molise",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/24/regione-ecclesiastica-abruzzo-molise/",
        "/annuario-cei/",
        &["Abruzzo", "Molise"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-basilicata",
        "CEI: diocesi di Basilicata",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/30/regione-ecclesiastica-basilicata/",
        "/annuario-cei/",
        &["Basilicata"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-calabria",
        "CEI: diocesi di Calabria",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/28/regione-ecclesiastica-calabria/",
        "/annuario-cei/",
        &["Calabria"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-campania",
        "CEI: diocesi di Campania",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/27/regione-ecclesiastica-campania/",
        "/annuario-cei/",
        &["Campania"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-emilia-romagna",
        "CEI: diocesi di Emilia-Romagna",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/21/regione-ecclesiastica-emilia-romagna/",
        "/annuario-cei/",
        &["Emilia Romagna"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-lazio",
        "CEI: diocesi di Lazio",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/26/regione-ecclesiastica-lazio/",
        "/annuario-cei/",
        &["Lazio"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-liguria",
        "CEI: diocesi di Liguria",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/18/regione-ecclesiastica-liguria/",
        "/annuario-cei/",
        &["Liguria"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-lombardia",
        "CEI: diocesi di Lombardia",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/19/regione-ecclesiastica-lombardia/",
        "/annuario-cei/",
        &["Lombardia"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-marche",
        "CEI: diocesi delle Marche",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/23/regione-ecclesiastica-marche/",
        "/annuario-cei/",
        &["Marche"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-piemonte",
        "CEI: diocesi di Piemonte",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/17/regione-ecclesiastica-piemonte/",
        "/annuario-cei/",
        &["Piemonte", "Valle d'Aosta"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-puglia",
        "CEI: diocesi di Puglia",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/29/regione-ecclesiastica-puglia/",
        "/annuario-cei/",
        &["Puglia"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-sardegna",
        "CEI: diocesi di Sardegna",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/32/regione-ecclesiastica-sardegna/",
        "/annuario-cei/",
        &["Sardegna"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-sicilia",
        "CEI: diocesi di Sicilia",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/31/regione-ecclesiastica-sicilia/",
        "/annuario-cei/",
        &["Sicilia"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-toscana",
        "CEI: diocesi di Toscana",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/22/regione-ecclesiastica-toscana/",
        "/annuario-cei/",
        &["Toscana"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-triveneto",
        "CEI: diocesi di Triveneto",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/20/regione-ecclesiastica-triveneto/",
        "/annuario-cei/",
        &["Trentino Alto Adige", "Veneto", "Friuli Venezia Giulia"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_with_prefix(
        "dir-cei-umbria",
        "CEI: diocesi di Umbria",
        "Conferenza Episcopale Italiana",
        "https://www.chiesacattolica.it/annuario-cei/regione/25/regione-ecclesiastica-umbria/",
        "/annuario-cei/",
        &["Umbria"],
        RELIGIOSI,
        "Diocesi / curia",
        "Diocesi della regione ecclesiastica: recapiti della curia.",
    ),
    directory_in_regions(
        "dir-avis-veneto",
        "AVIS Veneto: sedi e comitati",
        "AVIS Regionale Veneto",
        "https://www.avisveneto.it/sede-regionale/sedi-avis/",
        &["Veneto"],
        "Associazioni",
        "AVIS",
        "Sedi comunali e provinciali elencate nella pagina regionale (solo la pagina letta).",
    ),
    directory_in_regions(
        "dir-avis-liguria",
        "AVIS Liguria: sedi e comitati",
        "AVIS Regionale Liguria",
        "https://www.avis-liguria.it/sedi-avis",
        &["Liguria"],
        "Associazioni",
        "AVIS",
        "Sedi comunali e provinciali della Liguria con email e telefono.",
    ),
    directory_in_regions(
        "dir-avis-piemonte",
        "AVIS Piemonte: sedi provinciali",
        "AVIS Regionale Piemonte",
        "https://www.avispiemonte.it/sedi",
        &["Piemonte"],
        "Associazioni",
        "AVIS",
        "Sedi provinciali del Piemonte con email e sito.",
    ),
    directory_in_regions(
        "dir-avis-valle-d-aosta",
        "AVIS Valle d'Aosta: sede regionale",
        "AVIS Regionale Valle d'Aosta",
        "https://www.avis.vda.it/contatti",
        &["Valle d'Aosta"],
        "Associazioni",
        "AVIS",
        "Sede regionale e recapiti AVIS della Valle d'Aosta.",
    ),
    directory_in_regions(
        "dir-avis-padova",
        "AVIS Padova: sedi comunali",
        "AVIS Provinciale Padova",
        "https://www.avisprovincialepadova.it/sedi-avis",
        &["Veneto"],
        "Associazioni",
        "AVIS",
        "Tutte le sedi comunali della provincia di Padova con email.",
    ),
    directory_in_regions(
        "dir-avis-emilia-romagna",
        "AVIS Emilia-Romagna: tutti i contatti",
        "AVIS Regionale Emilia-Romagna",
        "https://avisemiliaromagna.it/tutti-i-contatti",
        &["Emilia Romagna"],
        "Associazioni",
        "AVIS",
        "Contatti delle sedi e dei referenti regionali dell'Emilia-Romagna.",
    ),
    directory(
        "dir-avis-nazionale",
        "AVIS Nazionale: contatti",
        "AVIS Nazionale",
        "https://www.avis.it/contatti/",
        "Associazioni",
        "AVIS",
        "Uffici e referenti nazionali AVIS con email dirette.",
    ),
    data_directory(
        "dir-avis-sedi-nazionali",
        "AVIS: tutte le sedi in Italia",
        "AVIS Nazionale",
        "https://www.avis.it/ricerca-sede-dona-qui/",
        "https://www.avis.it/SEDI_AVIS/sedi_AVIS_completo.csv",
        "Associazioni",
        "AVIS",
        "Elenco nazionale delle sedi AVIS: nome, indirizzo, CAP, provincia, email e sito.",
    ),
    dataset_directory(
        "misericordie",
        "Misericordie d'Italia: sedi",
        "Confederazione Nazionale delle Misericordie d'Italia",
        "https://www.misericordie.it/dove-siamo/",
        "https://tasks.primisweb.org/sito_confederale_new/api_misericordie.php",
        crate::public_datasets::Dataset::Misericordie,
        "Associazioni",
        "Volontariato / solidarietà",
        "Elenco nazionale delle confraternite aderenti: indirizzo, email, sito e attività.",
    ),
    directory_under(
        "dir-cri-comitati",
        "Croce Rossa Italiana: comitati e sedi",
        "Croce Rossa Italiana - Progetto Gaia",
        "https://gaia.cri.it/informazioni/sedi/",
        "/informazioni/sedi/",
        "Associazioni",
        "Volontariato / solidarietà",
        "Elenco nazionale dei comitati CRI: email, PEC e indirizzo di ogni sede.",
    ),
    directory(
        "dir-us-acli",
        "US ACLI: sedi regionali e provinciali",
        "Unione Sportiva ACLI",
        "https://www.usacli.it/contatti/",
        "Associazioni",
        "Sportiva",
        "Elenco delle sedi regionali e provinciali US ACLI con indirizzo ed email.",
    ),
    directory_in_regions(
        "dir-acli-emilia-romagna",
        "ACLI Emilia-Romagna: sedi provinciali",
        "ACLI Emilia-Romagna APS",
        "https://www.acliemiliaromagna.it/home.php?Lang=it&mItem=87&Item=sedi",
        &["Emilia Romagna"],
        "Associazioni",
        "Associazione generica",
        "Sedi provinciali ACLI dell'Emilia-Romagna con email, indirizzo e sito.",
    ),
    directory_in_regions(
        "dir-acli-venezia",
        "ACLI Venezia: circoli della provincia",
        "ACLI Venezia",
        "https://www.aclivenezia.it/wordpress/circoli-acli-venezia",
        &["Veneto"],
        "Associazioni",
        "Associazione generica",
        "Elenco dei circoli ACLI della provincia di Venezia con email, presidente e sede.",
    ),
    directory_in_regions(
        "dir-acli-terni",
        "ACLI Terni: circoli del territorio",
        "ACLI Terni APS",
        "https://www.acliterni.it/chi-siamo/consiglio-provinciale",
        &["Umbria"],
        "Associazioni",
        "Associazione generica",
        "Circoli ACLI del territorio di Terni con presidente e contatti.",
    ),
    data_directory(
        "dir-comune-milano-associazioni",
        "Comune di Milano: registro associazioni",
        "Comune di Milano",
        "https://dati.comune.milano.it/dataset/169651f2-469a-413b-81c3-076db4094c6b",
        "https://dati.comune.milano.it/dataset/169651f2-469a-413b-81c3-076db4094c6b/resource/37b1321c-3f77-4e84-ab99-89e2c7b8fde8/download/ds1332_registro_associazioni_comune_di_milano.csv",
        "Associazioni",
        "Associazione generica",
        "Registro anagrafico delle associazioni di Milano: denominazione, email, PEC, sito e municipio.",
    ),
    directory(
        "dir-arci",
        "ARCI: circoli in Italia",
        "ARCI",
        "https://www.arci.it/trova-il-tuo-circolo/",
        "Associazioni",
        "Circolo ricreativo / ARCI",
        "Ricerca dei circoli e dei comitati ARCI per provincia.",
    ),
    directory_in_regions(
        "dir-arci-roma",
        "ARCI Roma: circoli",
        "ARCI Roma",
        "https://www.arciroma.it/",
        &["Lazio"],
        "Associazioni",
        "Circolo ricreativo / ARCI",
        "Mappa e contatti dei circoli ARCI di Roma.",
    ),
    directory_in_regions(
        "dir-arci-torino",
        "ARCI Torino: circoli",
        "ARCI Torino",
        "https://www.arcitorino.it/",
        &["Piemonte"],
        "Associazioni",
        "Circolo ricreativo / ARCI",
        "Circoli e comitati ARCI di Alessandria, Biella, Torino e Vercelli.",
    ),
    directory(
        "dir-unpli-territorio",
        "UNPLI: Pro Loco sul territorio",
        "Unione Nazionale Pro Loco d'Italia",
        "https://www.unpli.info/le-pro-loco-sul-territorio/",
        "Turismo e promozione territoriale",
        "Pro Loco",
        "Sedi e coordinamenti territoriali delle Pro Loco affiliate UNPLI.",
    ),
    directory_in_regions(
        "dir-unpli-liguria",
        "UNPLI Liguria: elenco Pro Loco",
        "UNPLI Liguria",
        "https://unpliliguria.it/elenco-proloco-liguria/",
        &["Liguria"],
        "Turismo e promozione territoriale",
        "Pro Loco",
        "Elenco delle Pro Loco liguri con indirizzo, email e sito.",
    ),
    directory_in_regions(
        "dir-proloco-fvg",
        "Pro Loco FVG: lista",
        "UNPLI Friuli Venezia Giulia",
        "https://prolocoregionefvg.it/lista-proloco/",
        &["Friuli Venezia Giulia"],
        "Turismo e promozione territoriale",
        "Pro Loco",
        "Lista delle Pro Loco del Friuli Venezia Giulia con email e sito.",
    ),
    directory_in_regions(
        "dir-unpli-lazio",
        "UNPLI Lazio: Pro Loco",
        "UNPLI Lazio",
        "https://www.unplilazio.it/",
        &["Lazio"],
        "Turismo e promozione territoriale",
        "Pro Loco",
        "Pro Loco affiliate a UNPLI Lazio e contatti territoriali.",
    ),
    directory(
        "dir-csvnet",
        "CSVnet: coordinamenti regionali",
        "CSVnet",
        "https://csvnet.it/csv/coordinamenti-regionali",
        "Associazioni",
        "Volontariato / solidarietà",
        "Centri di Servizio per il Volontariato e coordinamenti regionali.",
    ),
    directory(
        "dir-musei-italiani",
        "Musei Italiani",
        "Ministero della Cultura",
        "https://www.museiitaliani.it/",
        "Cultura",
        "Museo",
        "Portale dei musei italiani: schede, sedi e contatti.",
    ),
    directory(
        "dir-salute-asl",
        "Ministero della Salute: ASL",
        "Ministero della Salute",
        "https://www.salute.gov.it/new/it/ministero/aziende-sanitarie-locali/",
        "Sanità",
        "ASL / ASST / Distretto sanitario",
        "Elenco completo delle Aziende Sanitarie Locali suddiviso per regione.",
    ),
    directory(
        "dir-salute-ospedali",
        "Ministero della Salute: strutture di ricovero",
        "Ministero della Salute",
        "https://www.salute.gov.it/new/it/altro/elenchi-asl-strutture-di-ricovero/",
        "Sanità",
        "Ospedale / Azienda ospedaliera",
        "Elenchi delle ASL e delle strutture di ricovero, con i comuni serviti.",
    ),
    directory_in_regions(
        "dir-legacoop-bologna",
        "Legacoop Bologna: cooperative associate",
        "Legacoop Bologna",
        "https://www.legacoop.bologna.it/cooperative/",
        &["Emilia Romagna"],
        "Associazioni",
        "Cooperativa / Terzo settore",
        "Archivio delle cooperative associate a Legacoop Bologna.",
    ),
    directory(
        "dir-agis-associazioni",
        "AGIS: associazioni dello spettacolo",
        "Associazione Generale Italiana dello Spettacolo",
        "https://www.agisweb.it/associazioni/",
        "Cultura",
        "Teatro",
        "Associazioni nazionali dello spettacolo e della musica popolare.",
    ),
];

pub(crate) fn web_sources() -> impl Iterator<Item = &'static LeadDirectory> {
    DIRECTORIES.iter().filter(|entry| entry.data_url.is_none())
}

pub(crate) fn is_archive_host(host: &str) -> bool {
    let bare = |host: &str| host.trim_start_matches("www.").to_owned();
    DIRECTORIES
        .iter()
        .filter(|entry| entry.data_url.is_some())
        .any(|entry| {
            crate::discovery::url_host(entry.landing_url)
                .is_some_and(|listed| bare(&listed) == bare(host))
        })
}

#[tauri::command]
pub(crate) fn list_lead_directories() -> Vec<LeadDirectory> {
    DIRECTORIES.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_assistant_reads_web_sources_but_not_open_data_archives() {
        let web: Vec<_> = web_sources().map(|entry| entry.id).collect();
        assert!(web.contains(&"dir-cai"));
        assert!(!web.contains(&"dir-avis-sedi-nazionali"));
        let avis = DIRECTORIES
            .iter()
            .find(|entry| entry.id == "dir-avis-sedi-nazionali")
            .unwrap();
        assert!(is_archive_host(
            &crate::discovery::url_host(avis.landing_url).unwrap()
        ));
        assert!(!is_archive_host("www.caitorino.it"));
    }

    #[test]
    fn lead_directories_ids_are_unique_and_point_at_public_pages() {
        let mut ids: Vec<_> = DIRECTORIES.iter().map(|entry| entry.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), DIRECTORIES.len());
        for entry in DIRECTORIES {
            assert!(entry.landing_url.starts_with("https://"), "{}", entry.id);
            assert!(!entry.category.is_empty() && !entry.subcategory.is_empty());
            assert!(crate::lead_crawl::normalize_seed_url(entry.landing_url).is_some());
            if let Some(data_url) = entry.data_url {
                assert!(data_url.starts_with("https://"), "{}", entry.id);
                assert!(crate::lead_crawl::normalize_seed_url(data_url).is_some());
            }
            if let Some(prefix) = entry.prefix {
                assert!(
                    prefix.starts_with('/') && prefix.ends_with('/'),
                    "{}",
                    entry.id
                );
            }
            if let Some(regions) = entry.regions {
                assert!(!regions.is_empty(), "{}", entry.id);
                for region in regions {
                    assert!(
                        crate::parsing::REGIONS.contains(region),
                        "{}: unknown region {region}",
                        entry.id
                    );
                }
            }
        }
    }

    #[test]
    fn lead_directories_use_existing_taxonomy() {
        for entry in DIRECTORIES {
            let subcategories = crate::schema::TAXONOMY
                .iter()
                .find(|(category, _)| *category == entry.category)
                .map(|(_, subcategories)| *subcategories);
            assert!(
                subcategories
                    .is_some_and(|subcategories| subcategories.contains(&entry.subcategory)),
                "{}: {} / {}",
                entry.id,
                entry.category,
                entry.subcategory
            );
        }
    }

    #[test]
    fn cei_directories_cover_every_italian_region() {
        for region in crate::parsing::REGIONS {
            assert!(
                DIRECTORIES.iter().any(|entry| {
                    entry.subcategory == "Diocesi / curia"
                        && entry
                            .regions
                            .is_some_and(|regions| regions.contains(region))
                }),
                "no CEI directory covers {region}"
            );
        }
    }

    #[test]
    fn avis_directories_are_filterable_and_the_national_list_is_structured() {
        for entry in DIRECTORIES.iter().filter(|entry| entry.id.contains("avis")) {
            assert_eq!(entry.subcategory, "AVIS", "{}", entry.id);
        }
        let national = DIRECTORIES
            .iter()
            .find(|entry| entry.id == "dir-avis-sedi-nazionali")
            .expect("national AVIS list");
        assert_eq!(
            national.data_url,
            Some("https://www.avis.it/SEDI_AVIS/sedi_AVIS_completo.csv")
        );
        assert_eq!(national.subcategory, "AVIS");
    }

    #[test]
    fn lead_directories_geography_resolves_to_contacts_vocabulary() {
        let db = crate::test_support::migrated_db();
        let geography = Geography::load(&db).unwrap();
        let expected = (
            Some("Bergamo".to_owned()),
            Some("Bergamo".to_owned()),
            Some("Lombardia".to_owned()),
        );
        assert_eq!(
            geography.resolve("BERGAMO", "BERGAMO", "LOMBARDIA"),
            expected
        );
        assert_eq!(geography.resolve("Bergamo", "BG", "Lombardia"), expected);
        assert_eq!(
            geography.resolve("Castro", "LE", ""),
            (
                Some("Castro".to_owned()),
                Some("Lecce".to_owned()),
                Some("Puglia".to_owned())
            )
        );
        assert_eq!(
            geography
                .resolve("UDINE", "UDINE", "FRIULI-VENEZIA G.")
                .2
                .as_deref(),
            Some("Friuli Venezia Giulia")
        );
        assert!(geography.resolve("Castro", "", "").0.is_some());
        let (_, province, region) = geography.resolve("Castro", "", "Puglia");
        assert_eq!(
            (province.as_deref(), region.as_deref()),
            (Some("Lecce"), Some("Puglia"))
        );
        assert_eq!(
            geography.resolve("FRAZIONE INESISTENTE", "", ""),
            (Some("Frazione Inesistente".to_owned()), None, None)
        );
    }
}
