use std::time::Duration;

const MAX_PDF_BYTES: usize = 15 * 1024 * 1024;
const MAX_PAGES: usize = 40;
const MAX_TEXT_CHARS: usize = 300_000;
const MAX_REDIRECTS: usize = 5;
const TIMEOUT: Duration = Duration::from_secs(45);

pub(crate) fn extract_text(bytes: &[u8]) -> Result<String, String> {
    let bytes = bytes.to_vec();
    let outcome = std::panic::catch_unwind(move || {
        let document = lopdf::Document::load_mem(&bytes).map_err(|error| error.to_string())?;
        if document.is_encrypted() {
            return Err("PDF protetto da password".to_owned());
        }
        let pages: Vec<u32> = document
            .get_pages()
            .keys()
            .copied()
            .take(MAX_PAGES)
            .collect();
        document
            .extract_text(&pages)
            .map_err(|error| error.to_string())
    });
    let text = outcome.map_err(|_| "PDF non leggibile".to_owned())??;
    let text: String = text.chars().take(MAX_TEXT_CHARS).collect();
    if text.trim().is_empty() {
        return Err("PDF senza testo (immagini)".to_owned());
    }
    Ok(text)
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent("Mozilla/5.0 (compatible; database-contatti/1.0)")
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let internal = attempt
                .url()
                .host_str()
                .is_none_or(crate::discovery::is_internal_host);
            if internal {
                attempt.error("reindirizzamento verso un indirizzo non pubblico")
            } else if attempt.previous().len() >= MAX_REDIRECTS {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|error| error.to_string())
}

pub(crate) async fn read_pdf_text(url: &str) -> Result<String, String> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err("URL non http".to_owned());
    }
    let host = crate::discovery::url_host(url).unwrap_or_default();
    if host.is_empty() || crate::discovery::is_internal_host(&host) {
        return Err("indirizzo non pubblico".to_owned());
    }
    let mut response = client()?
        .get(url)
        .send()
        .await
        .map_err(|error| format!("PDF non raggiungibile: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("PDF non raggiungibile: HTTP {}", response.status()));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_PDF_BYTES as u64)
    {
        return Err("PDF troppo grande".to_owned());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("PDF non leggibile: {error}"))?
    {
        if bytes.len() + chunk.len() > MAX_PDF_BYTES {
            return Err("PDF troppo grande".to_owned());
        }
        bytes.extend_from_slice(&chunk);
    }
    if !bytes.starts_with(b"%PDF") {
        return Err("non è un PDF".to_owned());
    }
    crate::database::blocking(move || extract_text(&bytes)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf_with_text(text: &str) -> Vec<u8> {
        let stream = format!("BT /F1 12 Tf 72 720 Td ({text}) Tj ET");
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn pdf_text_reads_the_text_layer() {
        let text =
            extract_text(&pdf_with_text("Segreteria: segreteria@comune.example.test")).unwrap();
        assert!(text.contains("segreteria@comune.example.test"), "{text:?}");
    }

    #[test]
    fn pdf_text_rejects_files_without_a_text_layer_or_that_are_not_pdfs() {
        assert!(extract_text(&pdf_with_text("")).is_err());
        assert!(extract_text(b"<html>non un pdf</html>").is_err());
        assert!(extract_text(b"%PDF-1.4 rotto").is_err());
    }

    #[tokio::test]
    async fn pdf_text_never_fetches_internal_or_non_http_addresses() {
        for url in [
            "http://127.0.0.1/a.pdf",
            "http://localhost/a.pdf",
            "http://192.168.1.5/a.pdf",
            "file:///etc/passwd",
            "ftp://example.test/a.pdf",
        ] {
            assert!(read_pdf_text(url).await.is_err(), "{url}");
        }
    }
}
