use serde::Serialize;
use std::io::Read;
use std::path::Path;

const MAX_BYTES: usize = 20 * 1024 * 1024;
const MAX_DOCX_XML_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TEXT_CHARS: usize = 300_000;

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

fn plain_text(bytes: &[u8]) -> Result<String, String> {
    let text = String::from_utf8_lossy(bytes);
    let text: String = text.chars().take(MAX_TEXT_CHARS).collect();
    if text.trim().is_empty() {
        return Err("Il file non contiene testo".to_owned());
    }
    Ok(text)
}

fn extract(name: String, extension: String, bytes: &[u8]) -> Result<EmailDocument, String> {
    let (kind, content) = match extension.as_str() {
        "pdf" => ("text".to_owned(), crate::pdf_text::extract_text(bytes)?),
        "docx" => ("text".to_owned(), docx_text(bytes)?),
        "html" | "htm" => ("html".to_owned(), plain_text(bytes)?),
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
