use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

const MAX_BYTES: usize = 20 * 1024 * 1024;
const MAX_DOCX_XML_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TEXT_CHARS: usize = 300_000;
const MAX_LINKED_BYTES: usize = 20 * 1024 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmailDocument {
    name: String,
    kind: String,
    content: String,
}

fn tag_regex() -> &'static regex::Regex {
    static TAGS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"<[^>]+>").expect("valid tag regex"));
    &TAGS
}

fn decode_entities(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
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

fn formatted(extension: &str, bytes: &[u8]) -> Result<(String, String), String> {
    let html = match extension {
        "pdf" => crate::pdf_layout::pdf_html(bytes),
        _ => crate::docx_layout::docx_html(bytes),
    };
    match html {
        Ok(html) => Ok(("layout".to_owned(), html)),
        Err(error) => document_text(extension, bytes)
            .map(|text| ("text".to_owned(), text))
            .map_err(|_| error),
    }
}

static STYLESHEET_TAG: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"(?is)<link\b[^>]*\bstylesheet\b[^>]*>"#).expect("valid link regex")
});

static HREF_VALUE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"(?is)\bhref\s*=\s*(?:"([^"]*)"|'([^']*)')"#).expect("valid href regex")
});

static CSS_URL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"(?is)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]+))\s*\)"#)
        .expect("valid css url regex")
});

static SRCSET_VALUE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r#"(?is)\bsrcset\s*=\s*(?:"([^"]*)"|'([^']*)')"#).expect("valid srcset regex")
});

fn inline_srcset(value: &str, folder: &Path, budget: &mut usize) -> String {
    use base64::Engine;
    if value.to_ascii_lowercase().contains("data:") {
        return value.to_owned();
    }
    value
        .split(',')
        .filter_map(|candidate| {
            let candidate = candidate.trim();
            if candidate.is_empty() {
                return None;
            }
            let mut parts = candidate.split_whitespace();
            let url = parts.next()?;
            let descriptor = parts.collect::<Vec<_>>().join(" ");
            let inlined = linked_file(folder, url, budget)
                .and_then(|bytes| {
                    let kind = crate::email_campaigns::sniff_image(&bytes)?;
                    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    Some(format!("data:{kind};base64,{data}"))
                })
                .unwrap_or_else(|| url.to_owned());
            Some(if descriptor.is_empty() {
                inlined
            } else {
                format!("{inlined} {descriptor}")
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn with_srcset_files(html: &str, folder: &Path, budget: &mut usize) -> String {
    SRCSET_VALUE
        .replace_all(html, |captures: &regex::Captures| {
            let whole = &captures[0];
            let value = match captures.get(1) {
                Some(value) => value.as_str(),
                None => &captures[2],
            };
            let inlined = inline_srcset(value, folder, budget);
            if inlined == value {
                return whole.to_owned();
            }
            let from = whole.find(value).unwrap_or(whole.len());
            let mut out = String::with_capacity(whole.len());
            out.push_str(&whole[..from]);
            out.push_str(&inlined);
            out.push_str(&whole[from + value.len()..]);
            out
        })
        .into_owned()
}

fn has_scheme(reference: &str) -> bool {
    let mut chars = reference.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    for ch in chars {
        if ch == ':' {
            return true;
        }
        if !(ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')) {
            return false;
        }
    }
    false
}

fn is_drive(reference: &str) -> bool {
    let bytes = reference.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || matches!(bytes[2], b'\\' | b'/'))
}

fn linked_file(folder: &Path, reference: &str, budget: &mut usize) -> Option<Vec<u8>> {
    let decoded = crate::discovery::percent_decode(&decode_entities(reference.trim()));
    let reference = decoded.split(['?', '#']).next()?.trim();
    if reference.is_empty() {
        return None;
    }
    let reference = if reference
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file:"))
    {
        reference[5..].trim_start_matches('/')
    } else if has_scheme(reference) && !is_drive(reference) {
        return None;
    } else {
        reference
    };
    if reference.is_empty() {
        return None;
    }
    let candidate = std::path::PathBuf::from(reference);
    let joined = if candidate.is_absolute() {
        candidate
    } else {
        folder.join(candidate)
    };
    let path = joined.canonicalize().ok()?;
    let size = usize::try_from(std::fs::metadata(&path).ok()?.len()).ok()?;
    if !path.starts_with(folder) || size > *budget {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    *budget = budget.checked_sub(bytes.len())?;
    Some(bytes)
}

fn with_css_files(html: &str, folder: &Path, budget: &mut usize) -> String {
    use base64::Engine;
    CSS_URL
        .replace_all(html, |captures: &regex::Captures| {
            let reference = captures
                .get(1)
                .or_else(|| captures.get(2))
                .or_else(|| captures.get(3))
                .map_or("", |value| value.as_str())
                .trim();
            if reference.is_empty()
                || reference.starts_with("data:")
                || reference.starts_with("http:")
                || reference.starts_with("https:")
                || reference.starts_with("cid:")
                || reference.starts_with('#')
            {
                return captures[0].to_owned();
            }
            let Some(bytes) = linked_file(folder, reference, budget) else {
                return captures[0].to_owned();
            };
            let Some(kind) = crate::email_campaigns::sniff_image(&bytes) else {
                return captures[0].to_owned();
            };
            let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
            format!("url(\"data:{kind};base64,{data}\")")
        })
        .into_owned()
}

fn with_linked_files(html: &str, folder: &Path) -> String {
    use base64::Engine;
    let Ok(folder) = folder.canonicalize() else {
        return html.to_owned();
    };
    let mut budget = MAX_LINKED_BYTES;
    let html = STYLESHEET_TAG.replace_all(html, |captures: &regex::Captures| {
        let tag = &captures[0];
        HREF_VALUE
            .captures(tag)
            .and_then(|href| href.get(1).or_else(|| href.get(2)))
            .filter(|href| href.as_str().to_ascii_lowercase().contains(".css"))
            .and_then(|href| linked_file(&folder, href.as_str(), &mut budget))
            .map(|bytes| crate::parsing::decode_text(&bytes).0)
            .filter(|css| !css.contains("</"))
            .map_or_else(|| tag.to_owned(), |css| format!("<style>{css}</style>"))
    });
    let html = with_css_files(&html, &folder, &mut budget);
    let html = with_srcset_files(&html, &folder, &mut budget);
    let sources: BTreeMap<String, String> = crate::email_campaigns::image_sources(&html)
        .into_iter()
        .map(|source| {
            let inlined = linked_file(&folder, &source, &mut budget).and_then(|bytes| {
                let kind = crate::email_campaigns::sniff_image(&bytes)?;
                let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
                Some(format!("data:{kind};base64,{data}"))
            });
            let target = inlined.unwrap_or_else(|| source.clone());
            (source, target)
        })
        .collect();
    crate::email_campaigns::swap_image_sources(&html, &sources)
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

fn extract(name: String, extension: String, bytes: &[u8]) -> Result<EmailDocument, String> {
    let (kind, content) = match extension.as_str() {
        "pdf" | "docx" => formatted(&extension, bytes)?,
        "html" | "htm" => ("html".to_owned(), html_text(bytes)?),
        "txt" | "md" | "markdown" => ("text".to_owned(), plain_text(bytes)?),
        _ => {
            return Err("Formato non supportato: usa PDF, DOCX, HTML, TXT o Markdown".to_owned());
        }
    };
    Ok(EmailDocument {
        name,
        kind,
        content,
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
            return Err("File troppo grande: massimo 20 MB".to_owned());
        }
        let bytes = std::fs::read(file_path).map_err(|error| error.to_string())?;
        let mut document = extract(name, extension, &bytes)?;
        if document.kind == "html"
            && let Some(folder) = file_path.parent()
        {
            document.content = with_linked_files(&document.content, folder);
        }
        Ok(document)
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

    #[test]
    fn html_proposals_carry_only_files_from_their_folder() {
        let root = std::env::temp_dir().join(format!("proposal-{}", uuid::Uuid::new_v4()));
        let folder = root.join("proposta");
        std::fs::create_dir_all(folder.join("img uno")).unwrap();
        let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
        std::fs::write(folder.join("img uno/logo.png"), png).unwrap();
        std::fs::write(folder.join("finta.png"), b"segreto").unwrap();
        std::fs::write(folder.join("stile.css"), "h1{color:#c00000}").unwrap();
        std::fs::write(root.join("fuori.png"), png).unwrap();
        let html = with_linked_files(
            "<link rel=\"stylesheet\" href=\"stile.css\">\
             <link rel=\"stylesheet\" href=\"https://a.test/b.css\">\
             <img data-src=\"img%20uno/logo.png\" src=\"img%20uno/logo.png?v=1\"><img src=\"finta.png\">\
             <img src=\"../fuori.png\"><img src=\"https://a.test/c.png\">\
             <style>.hero{background-image:url('img%20uno/logo.png')}</style>\
             <div style=\"background:url(../fuori.png)\"></div>",
            &folder,
        );
        std::fs::remove_dir_all(&root).unwrap();
        assert!(html.contains("<style>h1{color:#c00000}</style>"), "{html}");
        assert!(html.contains("https://a.test/b.css"), "{html}");
        assert_eq!(html.matches("data:image/png;base64,").count(), 2, "{html}");
        assert!(html.contains("data-src=\"img%20uno/logo.png\""), "{html}");
        assert!(html.contains("src=\"finta.png\""), "{html}");
        assert!(html.contains("src=\"../fuori.png\""), "{html}");
        assert!(html.contains("src=\"https://a.test/c.png\""), "{html}");
        assert!(html.contains("url(../fuori.png)"), "{html}");
    }

    #[test]
    fn html_proposals_carry_files_from_file_urls_absolute_paths_and_srcset() {
        let root = std::env::temp_dir().join(format!("proposal-{}", uuid::Uuid::new_v4()));
        let folder = root.join("proposta");
        std::fs::create_dir_all(&folder).unwrap();
        let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
        std::fs::write(folder.join("foto.png"), png).unwrap();
        std::fs::write(root.join("fuori.png"), png).unwrap();
        let file_url = format!(
            "file:///{}",
            folder.join("foto.png").to_string_lossy().replace('\\', "/")
        );
        let absolute = folder.join("foto.png").to_string_lossy().into_owned();
        let outside_url = format!(
            "file:///{}",
            root.join("fuori.png").to_string_lossy().replace('\\', "/")
        );
        let html = with_linked_files(
            &format!(
                "<img src=\"{file_url}\"><img src=\"{absolute}\">\
                 <img src=\"{outside_url}\">\
                 <img srcset=\"foto.png 480w, https://a.test/b.png 800w\" alt=\"x\">\
                 <img src=\"https://a.test/c.png\">"
            ),
            &folder,
        );
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(html.matches("data:image/png;base64,").count(), 3, "{html}");
        assert!(html.contains("https://a.test/b.png 800w"), "{html}");
        assert!(html.contains(&format!("src=\"{outside_url}\"")), "{html}");
        assert!(html.contains("src=\"https://a.test/c.png\""), "{html}");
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
