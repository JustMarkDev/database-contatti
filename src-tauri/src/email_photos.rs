use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tauri::Manager;

const MAX_DEPTH: usize = 5;
const MAX_ENTRIES: usize = 60_000;
const MAX_LISTED: usize = 120;
const MIN_BYTES: u64 = 4 * 1024;
const MAX_BYTES: u64 = 8 * 1024 * 1024;

const PHOTO_WORDS: [&str; 8] = [
    "foto", "immagin", "logo", ".jpg", ".jpeg", ".png", ".gif", ".webp",
];

const COMMON_WORDS: [&str; 26] = [
    "foto",
    "fotografia",
    "immagine",
    "immagini",
    "metti",
    "mettere",
    "aggiungi",
    "inserisci",
    "usa",
    "prendi",
    "con",
    "che",
    "del",
    "della",
    "delle",
    "dei",
    "nel",
    "nella",
    "cartella",
    "computer",
    "email",
    "mail",
    "una",
    "uno",
    "gli",
    "per",
];

#[derive(Debug, Clone)]
pub(crate) struct Photo {
    id: usize,
    path: PathBuf,
    pub(crate) label: String,
}

impl Photo {
    pub(crate) fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "foto".to_owned())
    }

    fn source(&self) -> String {
        format!("file:{}", self.id)
    }
}

struct Candidate {
    path: PathBuf,
    label: String,
    mentioned: bool,
    modified: SystemTime,
}

pub(crate) fn wants_photos(instruction: &str) -> bool {
    let instruction = instruction.to_lowercase();
    !instruction.contains("src=\"")
        && PHOTO_WORDS
            .iter()
            .any(|word| instruction.contains(word.trim()))
}

fn mentioned_paths(instruction: &str) -> Vec<PathBuf> {
    static PATHS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#""([^"\n]+)"|«([^»\n]+)»|((?:[A-Za-z]:[\\/]|/)[^\s"«»]*[^\s"«»,;.:!?])"#,
        )
        .expect("valid path regex")
    });
    PATHS
        .captures_iter(instruction)
        .filter_map(|captures| (1..=3).find_map(|group| captures.get(group)))
        .map(|found| PathBuf::from(found.as_str().trim()))
        .filter(|path| path.is_absolute() && path.exists())
        .collect()
}

fn keywords(instruction: &str) -> Vec<String> {
    instruction
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3 && !COMMON_WORDS.contains(word))
        .map(|word| {
            let length = word.chars().count();
            word.chars()
                .take(if length > 4 { length - 1 } else { length })
                .collect()
        })
        .collect()
}

fn is_picture(path: &Path) -> bool {
    crate::email_campaigns::image_type(path).is_some()
}

fn label(root: &Path, path: &Path) -> String {
    let inside = path.strip_prefix(root).unwrap_or(path);
    let name = root.file_name().map(PathBuf::from).unwrap_or_default();
    name.join(inside).to_string_lossy().replace('\\', "/")
}

fn candidate(path: PathBuf, label: String, mentioned: bool) -> Option<Candidate> {
    let metadata = std::fs::metadata(&path).ok()?;
    let smallest = if mentioned { 1 } else { MIN_BYTES };
    (is_picture(&path) && (smallest..=MAX_BYTES).contains(&metadata.len())).then(|| Candidate {
        modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        path,
        label,
        mentioned,
    })
}

fn walk(root: &Path, mentioned: bool, visited: &mut usize, found: &mut Vec<Candidate>) {
    let mut folders = VecDeque::from([(root.to_path_buf(), 0)]);
    while let Some((folder, depth)) = folders.pop_front() {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            *visited += 1;
            if *visited > MAX_ENTRIES {
                return;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(['.', '$']) || name == "node_modules" || name == "AppData" {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() && depth < MAX_DEPTH {
                folders.push_back((path, depth + 1));
            } else if kind.is_file() && is_picture(&path) {
                let shown = label(root, &path);
                found.extend(candidate(path, shown, mentioned));
            }
        }
    }
}

pub(crate) fn search(roots: &[PathBuf], instruction: &str) -> Vec<Photo> {
    let mut found = Vec::new();
    let mut visited = 0;
    for path in mentioned_paths(instruction) {
        if path.is_dir() {
            walk(&path, true, &mut visited, &mut found);
        } else {
            let shown = path.to_string_lossy().replace('\\', "/");
            found.extend(candidate(path, shown, true));
        }
    }
    for root in roots {
        walk(root, false, &mut visited, &mut found);
    }
    let words = keywords(instruction);
    let mut ranked: Vec<(bool, usize, Candidate)> = found
        .into_iter()
        .map(|candidate| {
            let shown = candidate.label.to_lowercase();
            let matches = words
                .iter()
                .filter(|word| shown.contains(word.as_str()))
                .count();
            (candidate.mentioned, matches, candidate)
        })
        .collect();
    ranked.sort_by_key(|(mentioned, matches, candidate)| {
        std::cmp::Reverse((*mentioned, *matches, candidate.modified))
    });
    let mut seen = HashSet::new();
    ranked
        .into_iter()
        .filter(|(_, _, candidate)| seen.insert(candidate.path.clone()))
        .take(MAX_LISTED)
        .enumerate()
        .map(|(index, (_, _, candidate))| Photo {
            id: index + 1,
            path: candidate.path,
            label: candidate.label,
        })
        .collect()
}

pub(crate) async fn find(app: &tauri::AppHandle, instruction: &str) -> Vec<Photo> {
    if !wants_photos(instruction) {
        return Vec::new();
    }
    let folders = app.path();
    let roots: Vec<PathBuf> = [
        folders.picture_dir(),
        folders.desktop_dir(),
        folders.download_dir(),
        folders.document_dir(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let instruction = instruction.to_owned();
    tauri::async_runtime::spawn_blocking(move || search(&roots, &instruction))
        .await
        .unwrap_or_default()
}

pub(crate) fn prompt_list(photos: &[Photo]) -> String {
    if photos.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "Sul computer della persona ci sono queste foto. Se chiede di usarne, scegli dal nome e \
         dalla cartella quelle che indica e mettile con <img src=\"file:NUMERO\" alt=\"…\" \
         width=\"100%\">. Non inventare altri numeri e, se nessuna corrisponde, non inserirne.\n",
    );
    for photo in photos {
        out.push_str(&format!("- {} = {}\n", photo.source(), photo.label));
    }
    out
}

pub(crate) fn explain(instruction: &str, photos: &[Photo], error: String) -> String {
    if !wants_photos(instruction) || !error.starts_with("L'IA non ha proposto") {
        return error;
    }
    if photos.is_empty() {
        "Non ho trovato foto in Immagini, Desktop, Download e Documenti. Scrivi il percorso tra \
         virgolette oppure usa Allega."
            .to_owned()
    } else {
        "Non ho riconosciuto la foto dal nome del file. Scrivi il nome o la cartella oppure usa \
         Allega."
            .to_owned()
    }
}

pub(crate) fn chosen<'a>(html: &str, photos: &'a [Photo]) -> Vec<&'a Photo> {
    let sources = crate::email_campaigns::all_image_sources(html);
    photos
        .iter()
        .filter(|photo| sources.contains(&photo.source()))
        .collect()
}

pub(crate) fn read(photo: &Photo) -> Result<(Vec<u8>, &'static str), String> {
    let bytes = std::fs::read(&photo.path)
        .map_err(|error| format!("Non riesco a leggere {}: {error}", photo.label))?;
    let content_type = crate::email_campaigns::sniff_image(&bytes)
        .ok_or_else(|| format!("{} non è un'immagine valida.", photo.label))?;
    Ok((bytes, content_type))
}

pub(crate) fn place(html: &str, photo: &Photo, src: &str) -> String {
    let source = photo.source();
    html.replace(&format!("\"{source}\""), &format!("\"{src}\""))
        .replace(&format!("'{source}'"), &format!("'{src}'"))
}

pub(crate) fn drop_missing(html: &str) -> String {
    static MISSING: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?is)<img\b[^>]*?\ssrc\s*=\s*["']file:[^>]*>"#)
            .expect("valid missing image regex")
    });
    MISSING.replace_all(html, "").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let path = std::env::temp_dir().join(format!("photos-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(path.join("Gita")).unwrap();
        path
    }

    fn picture(path: &Path) {
        std::fs::write(path, vec![0_u8; 8 * 1024]).unwrap();
    }

    #[test]
    fn asks_for_photos_only_when_named() {
        assert!(wants_photos("metti la foto del duomo"));
        assert!(wants_photos("usa volantino.PNG"));
        assert!(!wants_photos("più breve"));
        assert!(!wants_photos(
            "Inserisci l'immagine «a» (src=\"cid:1\") nel punto adatto"
        ));
    }

    #[test]
    fn named_photos_come_first() {
        let root = folder();
        picture(&root.join("Gita").join("duomo.jpg"));
        picture(&root.join("altro.png"));
        std::fs::write(root.join("note.txt"), "x").unwrap();
        std::fs::write(root.join("icona.png"), "x").unwrap();

        let photos = search(std::slice::from_ref(&root), "metti la foto del duomo");

        assert_eq!(photos.len(), 2);
        assert!(photos[0].label.ends_with("Gita/duomo.jpg"));
        assert!(prompt_list(&photos).contains("file:1 = "));
    }

    #[test]
    fn a_quoted_path_wins_over_the_usual_folders() {
        let usual = folder();
        picture(&usual.join("duomo.jpg"));
        let other = folder();
        let wanted = other.join("volantino nuovo.jpg");
        picture(&wanted);

        let photos = search(&[usual], &format!("usa la foto \"{}\"", wanted.display()));

        assert!(photos[0].label.ends_with("volantino nuovo.jpg"));
    }

    #[test]
    fn swaps_chosen_photos_and_drops_invented_ones() {
        let root = folder();
        picture(&root.join("duomo.jpg"));
        let photos = search(&[root], "foto duomo");
        let html = "<img src=\"file:1\"><img src=\"file:9\"><p>Ciao</p>";

        assert_eq!(chosen(html, &photos).len(), 1);
        assert_eq!(
            drop_missing(&place(html, &photos[0], "cid:a")),
            "<img src=\"cid:a\"><p>Ciao</p>"
        );
    }
}
