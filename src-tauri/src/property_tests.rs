use crate::contacts::{contact_fts_match_query, filter_where};
use crate::parsing::{
    canonicalize_email, clean_email, decode_text, detect_delimiter, email_comparison_key,
    email_parts, normalize_key, parse_delimited_with_quoting,
};
use crate::{FieldFilter, ImportFile, ListFilters};
use proptest::prelude::*;

fn import_file(name: &str, bytes: Vec<u8>) -> ImportFile {
    ImportFile {
        name: name.to_owned(),
        relative_path: name.to_owned(),
        bytes,
        path: None,
    }
}

fn delimited_bytes(rows: &[Vec<String>]) -> Vec<u8> {
    let mut writer = csv::WriterBuilder::new()
        .delimiter(b';')
        .flexible(true)
        .from_writer(Vec::new());
    for row in rows {
        writer
            .write_record(row)
            .expect("writing to an in-memory buffer cannot fail");
    }
    writer
        .into_inner()
        .expect("flushing an in-memory buffer cannot fail")
}

prop_compose! {
    fn field_filter()(
        include in prop::collection::vec("[ -~]{0,12}", 0..4),
        exclude in prop::collection::vec("[ -~]{0,12}", 0..4),
    ) -> FieldFilter {
        FieldFilter { include, exclude }
    }
}

prop_compose! {
    fn list_filters()(
        query in "[ -~]{0,40}",
        source_file in field_filter(),
        category in field_filter(),
        subcategory in field_filter(),
        contact_kind in field_filter(),
        paese in field_filter(),
        macroarea in field_filter(),
        provincia in field_filter(),
        regione in field_filter(),
        pec in field_filter(),
        classification_method in field_filter(),
        classification_confidence in field_filter(),
        min_score in prop::option::of(0i64..=100),
    ) -> ListFilters {
        ListFilters {
            query,
            source_file,
            category,
            subcategory,
            contact_kind,
            paese,
            macroarea,
            provincia,
            regione,
            pec,
            classification_method,
            classification_confidence,
            min_score,
            sort: None,
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn canonicalize_email_is_idempotent(value in "\\PC{0,120}") {
        let canonical = canonicalize_email(&value);
        prop_assert_eq!(canonicalize_email(&canonical), canonical);
    }

    #[test]
    fn canonicalize_email_only_lowercases_the_domain(
        local in "[A-Za-z0-9._%+\\-]{1,24}",
        domain in "[A-Za-z0-9.\\-]{1,32}",
    ) {
        let email = format!("{local}@{domain}");
        let canonical = canonicalize_email(&email);
        prop_assert_eq!(canonical, format!("{local}@{}", domain.to_lowercase()));
    }

    #[test]
    fn comparison_key_is_case_insensitive(
        local in "[A-Za-z0-9._%+\\-]{1,24}",
        domain in "[A-Za-z0-9.\\-]{1,32}",
    ) {
        let email = format!("{local}@{domain}");
        let canonical = canonicalize_email(&email);
        prop_assert_eq!(email_comparison_key(&email), email_comparison_key(&canonical));
        prop_assert_eq!(email_comparison_key(&canonical), canonical.to_lowercase());
    }

    #[test]
    fn email_parts_reassemble_the_address(
        local in "[a-z][a-z0-9._+\\-]{0,20}",
        label in "[a-z][a-z0-9\\-]{0,16}",
        tld in "[a-z]{2,6}",
    ) {
        let email = format!("{local}@{label}.{tld}");
        let (parsed_local, parsed_domain, parsed_tld) = email_parts(&email);
        prop_assert_eq!(format!("{parsed_local}@{parsed_domain}{parsed_tld}"), email);
    }

    #[test]
    fn clean_email_is_idempotent(value in "[a-zA-Z0-9@._\\-]{0,60}") {
        let cleaned = clean_email(&value);
        prop_assert_eq!(clean_email(&cleaned), cleaned);
    }

    #[test]
    fn normalize_key_keeps_only_lowercase_alphanumerics(value in "[ -~]{0,80}") {
        let key = normalize_key(&value);
        prop_assert!(key.chars().all(char::is_alphanumeric));
        prop_assert_eq!(normalize_key(&key), key);
    }

    #[test]
    fn utf8_text_roundtrips_through_decode(value in "\\PC{0,120}") {
        prop_assume!(!value.starts_with('\u{feff}'));
        let (decoded, warning) = decode_text(value.as_bytes());
        prop_assert_eq!(decoded, value);
        prop_assert!(warning.is_none());
    }

    #[test]
    fn detect_delimiter_returns_a_candidate_or_the_fallback(
        text in "\\PC{0,200}",
        fallback in prop::sample::select(vec![b';', b',', b'\t', b'|', b':']),
    ) {
        let delimiter = detect_delimiter(&text, fallback);
        prop_assert!(b";,\t|".contains(&delimiter) || delimiter == fallback);
    }

    #[test]
    fn detect_delimiter_uses_the_fallback_without_candidates(
        text in "[^;,\\t|]{0,200}",
        fallback in prop::sample::select(vec![b';', b',', b'\t', b'|', b':']),
    ) {
        prop_assert_eq!(detect_delimiter(&text, fallback), fallback);
    }

    #[test]
    fn fts_query_is_present_exactly_when_a_query_character_exists(value in "\\PC{0,60}") {
        let has_query_character = value.chars().any(|character| {
            character.is_alphanumeric()
                || matches!(character, '@' | '.' | '-' | '_' | '+' | '\'')
        });
        prop_assert_eq!(
            contact_fts_match_query(&value).is_some(),
            has_query_character
        );
    }

    #[test]
    fn fts_query_quotes_every_token(value in "\\PC{0,100}") {
        if let Some(query) = contact_fts_match_query(&value) {
            let tokens = query.split_whitespace().collect::<Vec<_>>();
            prop_assert!(!tokens.is_empty());
            prop_assert_eq!(query.matches('"').count(), tokens.len() * 2);
            for token in tokens {
                prop_assert!(token.starts_with('"'));
                prop_assert!(token.ends_with("\"*"));
                prop_assert!(!token[1..token.len() - 2].contains('"'));
            }
        }
    }

    #[test]
    fn filter_sql_placeholders_match_values(filters in list_filters()) {
        let (sql, values) = filter_where(&filters);
        prop_assert!(sql.starts_with("WHERE "));
        prop_assert_eq!(sql.matches('?').count(), values.len());
    }

    #[test]
    fn delimited_import_preserves_record_count(
        rows in prop::collection::vec(
            prop::collection::vec("[ -~]{0,18}", 1..5),
            1..8,
        ),
    ) {
        let bytes = delimited_bytes(&rows);
        let file = import_file("roundtrip.csv", bytes);
        let parsed = parse_delimited_with_quoting(&file, b';', true)
            .expect("in-memory CSV is always readable");
        prop_assert_eq!(parsed.parsed_rows, rows.len());
        prop_assert_eq!(parsed.physical_rows, rows.len());
        prop_assert!(parsed.successful_rows <= parsed.physical_rows);
        prop_assert!(parsed.malformed_rows <= parsed.physical_rows);
    }

    #[test]
    fn delimited_import_normalizes_every_contact(
        text in "[ -~;\\n]{0,300}",
    ) {
        let file = import_file("normalize.csv", text.into_bytes());
        let parsed = parse_delimited_with_quoting(&file, b';', true)
            .expect("lossy UTF-8 text is always readable");
        for contact in parsed.contacts {
            prop_assert_eq!(contact.normalized_email.matches('@').count(), 1);
            prop_assert_eq!(
                contact.comparison_key,
                contact.normalized_email.to_lowercase()
            );
            prop_assert_eq!(
                canonicalize_email(&contact.normalized_email),
                contact.normalized_email.clone()
            );
            prop_assert_eq!(
                format!(
                    "{}@{}{}",
                    contact.email_local_part, contact.email_domain, contact.email_tld
                ),
                contact.normalized_email
            );
        }
    }
}
