use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_BYTES: usize = 100 * 1024 * 1024;
const MAX_DOCX_XML_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TEXT_CHARS: usize = 300_000;
pub(crate) const MAX_PICTURE_BYTES: u64 = 40 * 1024 * 1024;
const PAGE_FOLDERS: [&str; 5] = ["_files", "_file", ".files", ".fld", ""];
const MAX_SEARCHED_ENTRIES: usize = 50_000;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmailDocument {
    name: String,
    kind: String,
    content: String,
    skipped: usize,
}

fn tag_regex() -> &'static regex::Regex {
    static TAGS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"<[^>]+>").expect("valid tag regex"));
    &TAGS
}

pub(crate) fn decode_entities(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&amp;", "&")
}

fn normalize_docx_text(xml: &str) -> String {
    let with_breaks = xml
        .replace("</w:p>", "\n\n")
        .replace("<w:br/>", "\n")
        .replace("<w:br />", "\n")
        .replace("<w:tab/>", "\t")
        .replace("<w:tab />", "\t");
    let text = decode_entities(&tag_regex().replace_all(&with_breaks, ""));
    let mut out = String::new();
    for line in text.lines() {
        let clean = line.trim();
        if clean.is_empty() {
            if !out.ends_with("\n\n") && !out.is_empty() {
                out.push('\n');
            }
        } else {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(clean);
        }
    }
    out.trim().chars().take(MAX_TEXT_CHARS).collect()
}

fn docx_text(bytes: &[u8]) -> Result<String, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|error| format!("DOCX non leggibile: {error}"))?;
    let mut entry = archive
        .by_name("word/document.xml")
        .map_err(|_| "DOCX non valido: manca word/document.xml".to_owned())?;
    if entry.size() > MAX_DOCX_XML_BYTES {
        return Err("DOCX troppo grande".to_owned());
    }
    let mut xml = String::new();
    entry
        .read_to_string(&mut xml)
        .map_err(|error| format!("DOCX non leggibile: {error}"))?;
    let text = normalize_docx_text(&xml);
    if text.trim().is_empty() {
        return Err("Il DOCX non contiene testo".to_owned());
    }
    Ok(text)
}

pub(crate) fn document_text(extension: &str, bytes: &[u8]) -> Result<String, String> {
    match extension {
        "pdf" => crate::pdf_text::extract_text(bytes),
        _ => docx_text(bytes),
    }
}

fn formatted(extension: &str, bytes: &[u8]) -> Result<(String, String, usize), String> {
    let html = match extension {
        "pdf" => crate::pdf_layout::pdf_layout(bytes),
        _ => crate::docx_layout::docx_layout(bytes),
    };
    match html {
        Ok((html, skipped)) => Ok(("layout".to_owned(), html, skipped)),
        Err(error) => document_text(extension, bytes)
            .map(|text| ("text".to_owned(), text, 0))
            .map_err(|_| error),
    }
}

fn lookup_name(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    name.nfc().flat_map(char::to_lowercase).collect()
}

fn child(folder: &Path, name: &str) -> Option<PathBuf> {
    let direct = folder.join(name);
    if direct.exists() {
        return Some(direct);
    }
    if name.is_ascii() {
        return None;
    }
    let wanted = lookup_name(name);
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .find(|entry| lookup_name(&entry.file_name().to_string_lossy()) == wanted)
        .map(|entry| entry.path())
}

fn inside(root: &Path, segments: &[String]) -> Option<PathBuf> {
    let path = segments
        .iter()
        .try_fold(root.to_path_buf(), |folder, name| child(&folder, name))?
        .canonicalize()
        .ok()?;
    (path.is_file() && path.starts_with(root)).then_some(path)
}

fn segments(reference: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in reference.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                if out.last().is_some_and(|last| last != "..") {
                    out.pop();
                } else {
                    out.push("..".to_owned());
                }
            }
            _ => out.push(part.to_owned()),
        }
    }
    out
}

fn spellings(reference: &str) -> Vec<Vec<String>> {
    let reference = reference.trim();
    let path = reference
        .get(..5)
        .filter(|prefix| prefix.eq_ignore_ascii_case("file:"))
        .map_or(reference, |_| &reference[5..]);
    let bare = path.split(['?', '#']).next().unwrap_or_default();
    let mut out: Vec<Vec<String>> = Vec::new();
    for spelling in [
        path.to_owned(),
        crate::discovery::percent_decode(path),
        crate::discovery::percent_decode(bare),
    ] {
        let parts = segments(&spelling);
        if !parts.is_empty() && !out.contains(&parts) {
            out.push(parts);
        }
    }
    out
}

fn within(root: &Path, spelling: &[String]) -> Option<PathBuf> {
    let absolute = spelling
        .first()
        .is_some_and(|first| first.len() == 2 && first.ends_with(':'));
    if absolute
        && let Ok(path) = PathBuf::from(spelling.join("/")).canonicalize()
        && path.is_file()
        && path.starts_with(root)
    {
        return Some(path);
    }
    (0..spelling.len()).find_map(|start| {
        let tail = &spelling[start..];
        (!tail.iter().any(|part| part == ".."))
            .then(|| inside(root, tail))
            .flatten()
    })
}

fn beside_page(root: &Path, page: &Path, name: &str) -> Option<PathBuf> {
    let stem = page.file_stem()?.to_str()?;
    PAGE_FOLDERS
        .iter()
        .find_map(|suffix| inside(root, &[format!("{stem}{suffix}"), name.to_owned()]))
}

fn only_match(root: &Path, name: &str) -> Option<PathBuf> {
    let wanted = lookup_name(name);
    let mut folders = std::collections::VecDeque::from([root.to_path_buf()]);
    let mut left = MAX_SEARCHED_ENTRIES;
    let mut found = None;
    while let Some(folder) = folders.pop_front() {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            left = left.checked_sub(1)?;
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push_back(entry.path());
            } else if kind.is_file() && lookup_name(&entry.file_name().to_string_lossy()) == wanted
            {
                if found.is_some() {
                    return None;
                }
                found = Some(entry.path());
            }
        }
    }
    found
}

fn locate(page: &Path, chosen: Option<&Path>, reference: &str) -> Option<PathBuf> {
    let spellings = spellings(reference);
    let root = page.parent()?.canonicalize().ok()?;
    let nearby = spellings
        .iter()
        .find_map(|spelling| within(&root, spelling))
        .or_else(|| {
            spellings
                .iter()
                .find_map(|spelling| beside_page(&root, page, spelling.last()?))
        });
    if nearby.is_some() {
        return nearby;
    }
    let chosen = chosen?.canonicalize().ok()?;
    spellings
        .iter()
        .find_map(|spelling| within(&chosen, spelling))
        .or_else(|| {
            spellings
                .iter()
                .find_map(|spelling| only_match(&chosen, spelling.last()?))
        })
}

pub(crate) fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    if let Some(kind) = crate::email_campaigns::sniff_image(bytes) {
        return Some(kind);
    }
    if bytes.starts_with(b"BM") {
        return Some("image/bmp");
    }
    if bytes.len() > 12 && &bytes[4..8] == b"ftyp" && bytes[8..12].starts_with(b"avi") {
        return Some("image/avif");
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
    let head = head.trim_start_matches('\u{feff}').trim_start();
    (head.starts_with("<svg")
        || ["<?xml", "<!--", "<!doctype svg"]
            .iter()
            .any(|start| head.starts_with(start))
            && head.contains("<svg"))
    .then_some("image/svg+xml")
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProposalFile {
    kind: String,
    content: String,
}

fn proposal_file(page: &Path, chosen: Option<&Path>, reference: &str) -> Option<ProposalFile> {
    use base64::Engine;
    let path = locate(page, chosen, reference)?;
    if std::fs::metadata(&path).ok()?.len() > MAX_PICTURE_BYTES {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if let Some(kind) = picture_type(&bytes) {
        let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
        return Some(ProposalFile {
            kind: "image".to_owned(),
            content: format!("data:{kind};base64,{data}"),
        });
    }
    path.extension()?
        .eq_ignore_ascii_case("css")
        .then(|| ProposalFile {
            kind: "style".to_owned(),
            content: crate::parsing::decode_text(&bytes).0,
        })
}

#[tauri::command]
pub(crate) async fn read_proposal_file(
    path: String,
    folder: Option<String>,
    reference: String,
) -> Result<Option<ProposalFile>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        proposal_file(
            Path::new(&path),
            folder.as_deref().map(Path::new),
            &reference,
        )
    })
    .await
    .map_err(|error| format!("Lettura interrotta: {error}"))
}

fn html_text(bytes: &[u8]) -> Result<String, String> {
    let (text, _) = crate::parsing::decode_text(bytes);
    if text.trim().is_empty() {
        return Err("Il file non contiene testo".to_owned());
    }
    Ok(text)
}

fn plain_text(bytes: &[u8]) -> Result<String, String> {
    let (text, _) = crate::parsing::decode_text(bytes);
    let text: String = text.chars().take(MAX_TEXT_CHARS).collect();
    if text.trim().is_empty() {
        return Err("Il file non contiene testo".to_owned());
    }
    Ok(text)
}

fn markdown(text: &str) -> pulldown_cmark::Parser<'_> {
    pulldown_cmark::Parser::new_ext(
        text,
        pulldown_cmark::Options::ENABLE_STRIKETHROUGH | pulldown_cmark::Options::ENABLE_TABLES,
    )
}

fn markdown_has_pictures(text: &str) -> bool {
    use pulldown_cmark::{Event, Tag};
    markdown(text).any(|event| match event {
        Event::Start(Tag::Image { .. }) => true,
        Event::Html(html) | Event::InlineHtml(html) => html.to_ascii_lowercase().contains("<img"),
        _ => false,
    })
}

fn markdown_page(text: &str) -> String {
    let mut body = String::new();
    pulldown_cmark::html::push_html(&mut body, markdown(text));
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>body{{font-family:sans-serif;font-size:16px;line-height:1.6}}img{{max-width:100%}}</style></head><body>{body}</body></html>"
    )
}

fn extract(name: String, extension: String, bytes: &[u8]) -> Result<EmailDocument, String> {
    let (kind, content, skipped) = match extension.as_str() {
        "pdf" | "docx" => formatted(&extension, bytes)?,
        "html" | "htm" => ("html".to_owned(), html_text(bytes)?, 0),
        "md" | "markdown" if markdown_has_pictures(&plain_text(bytes)?) => {
            ("html".to_owned(), markdown_page(&plain_text(bytes)?), 0)
        }
        "txt" | "md" | "markdown" => ("text".to_owned(), plain_text(bytes)?, 0),
        _ => {
            return Err("Formato non supportato: usa PDF, DOCX, HTML, TXT o Markdown".to_owned());
        }
    };
    Ok(EmailDocument {
        name,
        kind,
        content,
        skipped,
    })
}

#[tauri::command]
pub(crate) async fn extract_email_document(path: String) -> Result<EmailDocument, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let file_path = Path::new(&path);
        let name = file_path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or("Nome file non valido")?
            .to_owned();
        let extension = file_path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let metadata = std::fs::metadata(file_path).map_err(|error| error.to_string())?;
        if metadata.len() as usize > MAX_BYTES {
            return Err("File troppo grande: massimo 100 MB".to_owned());
        }
        let bytes = std::fs::read(file_path).map_err(|error| error.to_string())?;
        extract(name, extension, &bytes)
    })
    .await
    .map_err(|error| format!("Lettura interrotta: {error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docx_text_keeps_paragraphs_and_entities() {
        let xml = "<w:p><w:r><w:t>Proposta &amp; programma</w:t></w:r></w:p><w:p><w:r><w:t>Seconda riga</w:t></w:r></w:p>";
        let text = normalize_docx_text(xml);
        assert!(text.contains("Proposta & programma"), "{text}");
        assert!(text.contains("Seconda riga"), "{text}");
        assert!(text.lines().count() >= 2, "{text}");
    }

    #[test]
    fn docx_proposals_keep_their_layout() {
        let bytes = crate::docx_layout::tests::docx(
            r#"<w:p><w:pPr><w:pStyle w:val="Titolo1"/></w:pPr><w:r><w:t>Proposta</w:t></w:r></w:p>"#,
        );
        let document = extract("p.docx".to_owned(), "docx".to_owned(), &bytes).unwrap();
        assert_eq!(document.kind, "layout");
        assert!(document.content.contains("color:#c00000"));
        assert_eq!(document_text("docx", &bytes).unwrap(), "Proposta");
    }

    #[test]
    #[ignore = "legge il documento indicato da DOCUMENT_PATH e scrive l'HTML in DOCUMENT_OUT"]
    fn local_document_layout() {
        let path = std::env::var("DOCUMENT_PATH").expect("DOCUMENT_PATH");
        let out = std::env::var("DOCUMENT_OUT").expect("DOCUMENT_OUT");
        let extension = path.rsplit('.').next().unwrap_or_default().to_owned();
        let bytes = std::fs::read(&path).unwrap();
        let document = extract(path, extension, &bytes).unwrap();
        assert_eq!(document.kind, "layout");
        std::fs::write(out, crate::email_campaigns::safe_styles(&document.content)).unwrap();
    }

    #[test]
    fn extraction_accepts_html_and_plain_text() {
        let html = extract(
            "proposta.html".to_owned(),
            "html".to_owned(),
            b"<h1>Proposta</h1>",
        )
        .unwrap();
        assert_eq!(html.kind, "html");
        assert!(html.content.contains("<h1>"));
        let text = extract(
            "proposta.txt".to_owned(),
            "txt".to_owned(),
            "Ciao".as_bytes(),
        )
        .unwrap();
        assert_eq!(text.kind, "text");
    }

    #[test]
    fn markdown_with_pictures_becomes_a_page() {
        let read = |text: &str| extract("a.md".into(), "md".into(), text.as_bytes()).unwrap();
        let page = read("# Titolo\n\n![Foto](img/a.jpg)\n\nTesto **forte**\n");
        assert_eq!(page.kind, "html");
        assert!(page.content.contains("<h1>Titolo</h1>"), "{}", page.content);
        assert!(
            page.content.contains("<img src=\"img/a.jpg\" alt=\"Foto\""),
            "{}",
            page.content
        );
        assert_eq!(read("# Titolo\n\nSolo testo\n").kind, "text");
    }

    #[test]
    fn html_proposals_keep_accents_and_embedded_images() {
        let image = format!(
            "<img src=\"data:image/png;base64,{}\">",
            "A".repeat(400_000)
        );
        let page = format!("{image}<p>Fine</p>");
        let document = extract("p.html".to_owned(), "html".to_owned(), page.as_bytes()).unwrap();
        assert!(document.content.ends_with("<p>Fine</p>"));
        let latin = extract("p.htm".to_owned(), "htm".to_owned(), b"<p>Citt\xE0</p>").unwrap();
        assert!(latin.content.contains("Città"), "{}", latin.content);
    }

    const PNG: [u8; 7] = [0x89, b'P', b'N', b'G', 1, 2, 3];

    struct Proposal(PathBuf);

    impl Proposal {
        fn new(files: &[&str]) -> Self {
            let root = std::env::temp_dir().join(format!("proposal-{}", uuid::Uuid::new_v4()));
            for (index, file) in files.iter().enumerate() {
                let path = root.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                let mut bytes = PNG.to_vec();
                bytes.push(index as u8);
                std::fs::write(path, bytes).unwrap();
            }
            std::fs::create_dir_all(root.join("proposta")).unwrap();
            Self(root)
        }

        fn finds(&self, chosen: Option<&str>, reference: &str) -> Option<String> {
            let chosen = chosen.map(|folder| self.0.join(folder));
            let path = locate(
                &self.0.join("proposta/Proposta (1).html"),
                chosen.as_deref(),
                reference,
            )?;
            let root = self.0.canonicalize().unwrap();
            Some(
                path.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            )
        }
    }

    impl Drop for Proposal {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn proposal_pictures_are_found_however_the_path_is_written() {
        let proposal = Proposal::new(&[
            "proposta/img uno/foto.png",
            "proposta/foto #1.png",
            "proposta/citta\u{300}.png",
            "proposta/Proposta (1)_files/image001.png",
        ]);
        let photo = Some("proposta/img uno/foto.png".to_owned());
        let absolute = proposal.0.join("proposta/img uno/foto.png");
        let absolute = absolute.to_string_lossy();
        for reference in [
            "img uno/foto.png",
            "./img%20uno/foto.png?v=1",
            "img uno\\foto.png",
            "css/../img uno/foto.png",
            "/img uno/foto.png",
            "/assets/img uno/foto.png",
            "file:///C:/Users/altro/Desktop/proposta/img%20uno/foto.png",
            &absolute,
            &format!("file:///{}", absolute.replace('\\', "/")),
        ] {
            assert_eq!(proposal.finds(None, reference), photo, "{reference}");
        }
        assert!(proposal.finds(None, "foto #1.png").is_some());
        assert!(proposal.finds(None, "foto%20%231.png").is_some());
        assert!(proposal.finds(None, "citt\u{e0}.png").is_some());
        assert_eq!(
            proposal.finds(None, "Proposta_files/image001.png"),
            Some("proposta/Proposta (1)_files/image001.png".to_owned())
        );
    }

    #[test]
    fn proposal_pictures_never_come_from_elsewhere_without_asking() {
        let proposal = Proposal::new(&[
            "fuori.png",
            "img/foto.png",
            "proposta/altro sito/img/logo.png",
            "foto/a/doppia.png",
            "foto/b/doppia.png",
            "foto/c/unica.png",
        ]);
        let outside = proposal.0.join("fuori.png");
        assert_eq!(proposal.finds(None, "../fuori.png"), None);
        assert_eq!(proposal.finds(None, &outside.to_string_lossy()), None);
        assert_eq!(proposal.finds(None, "../img/foto.png"), None);
        assert_eq!(proposal.finds(None, "img/logo.png"), None);
        assert_eq!(
            proposal.finds(Some("."), "../img/foto.png"),
            Some("img/foto.png".to_owned())
        );
        assert_eq!(
            proposal.finds(Some("foto"), "immagini/unica.png"),
            Some("foto/c/unica.png".to_owned())
        );
        assert_eq!(proposal.finds(Some("foto"), "immagini/doppia.png"), None);
    }

    #[test]
    fn proposal_files_are_only_pictures_and_stylesheets() {
        let proposal = Proposal::new(&["proposta/foto.jfif"]);
        let page = proposal.0.join("proposta/p.html");
        std::fs::write(proposal.0.join("proposta/finta.png"), b"segreto").unwrap();
        std::fs::write(proposal.0.join("proposta/note.txt"), b"segreto").unwrap();
        std::fs::write(proposal.0.join("proposta/stile.css"), "h1{color:red}").unwrap();
        let read = |reference| proposal_file(&page, None, reference);
        assert!(
            read("foto.jfif")
                .unwrap()
                .content
                .starts_with("data:image/png;")
        );
        assert_eq!(read("stile.css").unwrap().content, "h1{color:red}");
        assert!(read("finta.png").is_none());
        assert!(read("note.txt").is_none());
    }

    #[test]
    fn pictures_are_recognised_by_their_content() {
        assert_eq!(picture_type(&PNG), Some("image/png"));
        assert_eq!(picture_type(b"BM\0\0"), Some("image/bmp"));
        assert_eq!(picture_type(b"\0\0\0\x1cftypavif\0"), Some("image/avif"));
        assert_eq!(
            picture_type(b"<?xml version=\"1.0\"?>\n<svg></svg>"),
            Some("image/svg+xml")
        );
        assert_eq!(picture_type(b"<html><svg></svg></html>"), None);
    }

    #[test]
    fn extraction_rejects_unknown_formats() {
        assert!(
            extract(
                "proposta.doc".to_owned(),
                "doc".to_owned(),
                b"legacy".as_slice()
            )
            .is_err()
        );
    }
}
