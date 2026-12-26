use crate::{ImportFile, SPREADSHEET_EXTENSIONS, is_blacklist_file, parse_file};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../data/email")
}

fn baseline_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/corpus-baseline.tsv")
}

fn collect(base: &Path, root: &Path, files: &mut Vec<(String, PathBuf)>) {
    let entries = std::fs::read_dir(root).expect("corpus directory should be readable");
    for entry in entries {
        let path = entry.expect("corpus entry").path();
        if path.is_dir() {
            collect(base, &path, files);
        } else if path.is_file() && crate::imports::is_supported_import_file(&path) {
            let relative = path
                .strip_prefix(base)
                .expect("corpus paths are rooted at the corpus")
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            files.push((relative, path));
        }
    }
}

fn read_baseline() -> BTreeMap<String, usize> {
    let raw = std::fs::read_to_string(baseline_path()).unwrap_or_default();
    raw.lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.rsplit_once('\t'))
        .map(|(name, count)| {
            (
                name.to_owned(),
                count.trim().parse::<usize>().expect("baseline count"),
            )
        })
        .collect()
}

#[test]
#[ignore = "full-corpus parse; run with `bun run test:corpus`"]
fn corpus_extraction_matches_committed_baseline() {
    let root = corpus_root();
    if !root.is_dir() {
        panic!("compatibility corpus missing at {}", root.display());
    }
    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    files.sort();
    let selected = std::env::var("CORPUS_ONLY").ok().map(|value| {
        value
            .split('|')
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>()
    });
    if let Some(selected) = &selected {
        files.retain(|(relative, _)| selected.contains(relative));
        assert_eq!(
            files.len(),
            selected.len(),
            "every CORPUS_ONLY path must exist"
        );
    } else {
        assert!(
            files.len() > 200,
            "expected the full compatibility corpus, found {} files",
            files.len()
        );
    }

    let mut actual = BTreeMap::new();
    for (relative, path) in &files {
        let bytes = std::fs::read(path).expect("corpus file should be readable");
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_owned();
        let file = ImportFile {
            path: None,
            name,
            relative_path: relative.clone(),
            bytes,
        };

        let parsed = parse_file(&file)
            .unwrap_or_else(|error| panic!("{relative} should parse, got: {error}"));
        actual.insert(relative.clone(), parsed.contacts.len());
        assert!(
            is_blacklist_file(&file) || parsed.contacts.is_empty() || parsed.parsed_rows > 0,
            "{relative} produced contacts without counting any row"
        );
    }

    if std::env::var("UPDATE_CORPUS_BASELINE").is_ok() {
        assert!(
            selected.is_none(),
            "CORPUS_ONLY cannot be combined with UPDATE_CORPUS_BASELINE"
        );
        let mut rendered = String::from(
            "# Addresses extracted per corpus file. Regenerate with UPDATE_CORPUS_BASELINE=1.\n",
        );
        for (name, count) in &actual {
            rendered.push_str(&format!("{name}\t{count}\n"));
        }
        std::fs::create_dir_all(baseline_path().parent().expect("fixtures directory"))
            .expect("fixtures directory should be creatable");
        std::fs::write(baseline_path(), rendered).expect("baseline should be writable");
        println!(
            "[corpus] baseline updated: {} files, {} addresses",
            actual.len(),
            actual.values().sum::<usize>()
        );
        return;
    }

    let mut expected = read_baseline();
    if let Some(selected) = &selected {
        expected.retain(|relative, _| selected.contains(relative));
    }
    assert!(
        !expected.is_empty(),
        "corpus baseline is missing; regenerate it with UPDATE_CORPUS_BASELINE=1"
    );

    let mut regressions = Vec::new();
    let mut improvements = Vec::new();
    for (name, expected_count) in &expected {
        match actual.get(name) {
            None => regressions.push(format!("{name}: file no longer parsed")),
            Some(count) if count < expected_count => {
                regressions.push(format!("{name}: {expected_count} -> {count}"))
            }
            Some(count) if count > expected_count => {
                improvements.push(format!("{name}: {expected_count} -> {count}"))
            }
            Some(_) => {}
        }
    }
    for name in actual.keys() {
        if !expected.contains_key(name) {
            improvements.push(format!("{name}: new file"));
        }
    }

    assert!(
        regressions.is_empty(),
        "corpus extraction regressed for {} file(s):\n{}",
        regressions.len(),
        regressions.join("\n")
    );
    assert!(
        improvements.is_empty(),
        "corpus extraction improved for {} file(s); review and regenerate the baseline with UPDATE_CORPUS_BASELINE=1:\n{}",
        improvements.len(),
        improvements.join("\n")
    );
}

#[test]
#[ignore = "requires the local private corpus in data/email"]
fn every_legacy_corpus_file_decodes_as_western_european() {
    let root = corpus_root();
    assert!(root.is_dir(), "compat corpus missing at {}", root.display());
    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    files.sort();
    let mut checked = 0;
    for (relative, path) in &files {
        if SPREADSHEET_EXTENSIONS
            .iter()
            .any(|extension| relative.to_lowercase().ends_with(extension))
        {
            continue;
        }
        let bytes = std::fs::read(path).expect("corpus file should be readable");
        if std::str::from_utf8(&bytes).is_ok() {
            continue;
        }
        checked += 1;
        let (text, warning) = crate::parsing::decode_text(&bytes);
        let warning = warning.unwrap_or_default();
        assert!(
            warning.contains("windows-1252")
                || warning.contains("ISO-8859-15")
                || warning.contains("ISO-8859-2")
                || warning.contains("macintosh"),
            "{relative} decoded with an implausible encoding: {warning}"
        );
        assert!(
            !text.contains('\u{fffd}'),
            "{relative} produced replacement characters"
        );
    }
    assert!(
        checked >= 30,
        "expected the legacy non-UTF-8 files to still be present, checked {checked}"
    );
}
