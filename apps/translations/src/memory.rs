//! Translations that there are already in other files of the same language, to suggest them for texts that are the same or similar.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use byo_kit::language::plain;
use byo_strings::document::{Document, Entry};
use byo_strings::merge::Memory as Exact;

use crate::doc::{is_code, language_of};

/// How much is looked at, so that it doesn't take forever in a large folder
const MOST_FOLDERS: usize = 3000;
const MOST_FILES: usize = 400;
const MOST_BYTES: u64 = 64 << 20;
const DEEPEST: usize = 8;

/// How much two texts need to have in common
const LEAST: f64 = 0.6;
/// How many are suggested
const MOST: usize = 5;

#[derive(Debug, Clone)]
struct Unit {
    context: Option<String>,
    source: String,
    is_plural: bool,
    texts: Vec<String>,
    /// The name of the file, or nothing for the one that is open
    from: String,
    pairs: Vec<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct Memory {
    units: Vec<Unit>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub source: String,
    pub texts: Vec<String>,
    /// From 0 to 1
    pub likeness: f64,
    pub from: String,
}

/// Pairs of letters that follow each other, sorted. They are fast to compare.
fn pairs(text: &str) -> Vec<u64> {
    let all: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let pair = |p: &[char]| u64::from(p[0]) << 32 | u64::from(p[1]);
    let mut all: Vec<u64> = all.windows(2).map(pair).collect();
    all.sort_unstable();
    all
}

fn likeness(a: &[u64], b: &[u64]) -> f64 {
    let (mut i, mut j, mut same) = (0, 0, 0usize);
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        same += usize::from(x == y);
        i += usize::from(x <= y);
        j += usize::from(y <= x);
    }
    match a.len() + b.len() {
        0 => 0.0,
        total => same as f64 * 2.0 / total as f64,
    }
}

/// The folder that has the files of all languages, if this one is in a folder for its language, or else its own
pub fn root(path: &Path) -> Option<PathBuf> {
    let folder = path.parent()?;
    let is_inside = |f: &Path| f.ends_with("LC_MESSAGES");
    let of_language = if is_inside(folder) {
        folder.parent()?
    } else {
        folder
    };
    let name = of_language.file_name().unwrap_or_default();
    match is_code(&name.to_string_lossy()) {
        true => of_language.parent().map(Path::to_owned),
        false => Some(folder.to_owned()),
    }
}

fn is_skipped(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "target" | "node_modules" | "build" | "dist")
}

/// All `.po` files in a folder that are in this language, as far as their places say it, or else what is in them
fn files(root: &Path, language: &str) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    let mut pending = vec![(root.to_owned(), 0)];
    let (mut folders, mut bytes) = (0, 0);
    while let Some((folder, depth)) = pending.pop() {
        folders += 1;
        if folders > MOST_FOLDERS {
            break;
        }
        let all = fs::read_dir(&folder).into_iter().flatten().flatten();
        let mut all: Vec<_> = all.map(|f| (f.path(), f.file_type())).collect();
        all.sort_by(|(a, _), (b, _)| b.cmp(a));
        for (path, kind) in all {
            let Ok(kind) = kind else { continue };
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if kind.is_dir() {
                if depth < DEEPEST && !is_skipped(&name) {
                    pending.push((path, depth + 1));
                }
                continue;
            }
            let is_other = language_of(&path).is_some_and(|l| !l.eq_ignore_ascii_case(language));
            if !kind.is_file() || !name.ends_with(".po") || is_other {
                continue;
            }
            bytes += fs::metadata(&path).map_or(0, |m| m.len());
            if bytes > MOST_BYTES || found.len() >= MOST_FILES {
                return found;
            }
            if let Ok(text) = fs::read_to_string(&path) {
                found.push((path, text));
            }
        }
    }
    found
}

fn unit(entry: &Entry, from: &str) -> Option<Unit> {
    let is_fine = entry.is_done() && !entry.is_obsolete;
    is_fine.then(|| Unit {
        context: entry.context.clone(),
        source: entry.id.clone(),
        is_plural: entry.plural.is_some(),
        texts: entry.texts.clone(),
        from: from.to_owned(),
        pairs: pairs(&entry.id),
    })
}

impl Memory {
    /// What is in all files around this one. This takes a moment.
    pub fn load(path: &Path, language: &str) -> Self {
        let mut memory = Self::default();
        let Some(root) = root(path) else {
            return memory;
        };
        let mut known = HashSet::new();
        for (file, text) in files(&root, language) {
            if file == path {
                continue;
            }
            let document = Document::read(&text);
            let code = document.field("Language").unwrap_or_default();
            let is_other = !code.is_empty() && !plain(code).eq_ignore_ascii_case(language);
            if is_other {
                continue;
            }
            let name = file.strip_prefix(&root).unwrap_or(&file).to_string_lossy();
            for unit in document.entries.iter().filter_map(|e| unit(e, &name)) {
                if known.insert((unit.source.clone(), unit.texts.clone())) {
                    memory.units.push(unit);
                }
            }
        }
        memory
    }

    /// For entries that are exactly the same, for an update. Of several, the first one counts.
    pub fn exact(&self) -> Exact {
        let mut all: Exact = HashMap::new();
        for unit in &self.units {
            let key = (unit.context.clone(), unit.source.clone());
            all.entry((key, unit.is_plural))
                .or_insert_with(|| unit.texts.clone());
        }
        all
    }

    /// The best ones for an entry, also from the document that it is in
    pub fn suggest(&self, document: &Document, i: usize) -> Vec<Suggestion> {
        let Some(entry) = document.entries.get(i) else {
            return Vec::new();
        };
        let own = pairs(&entry.id);
        let of_document = document.entries.iter().enumerate();
        let of_document = of_document.filter(|(other, _)| *other != i);
        let of_document: Vec<Unit> = of_document.filter_map(|(_, e)| unit(e, "")).collect();
        let mut found: Vec<(f64, bool, &Unit)> = Vec::new();
        for unit in of_document.iter().chain(&self.units) {
            let (a, b) = (own.len(), unit.pairs.len());
            // Most are too short or too long.
            if a.min(b) * 2 < a.max(b) && unit.source != entry.id {
                continue;
            }
            let likeness = match unit.source == entry.id {
                true => 1.0,
                // What only has other capitals or so isn't the same.
                false => likeness(&own, &unit.pairs).min(0.99),
            };
            if likeness >= LEAST {
                found.push((likeness, unit.context == entry.context, unit));
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut all: Vec<Suggestion> = Vec::new();
        for (likeness, _, unit) in found {
            let texts = fit(&unit.texts, entry.texts.len().max(1));
            if all.iter().any(|s| s.texts == texts) || entry.texts == texts {
                continue;
            }
            all.push(Suggestion {
                source: unit.source.clone(),
                texts,
                likeness,
                from: unit.from.clone(),
            });
            if all.len() == MOST {
                break;
            }
        }
        all
    }
}

/// As many forms as there have to be. The last one is the usual one.
fn fit(texts: &[String], count: usize) -> Vec<String> {
    let last = texts.last().cloned().unwrap_or_default();
    match texts.len() == count {
        true => texts.to_vec(),
        false => vec![last; count],
    }
}

/// The glossary for a language in the folder `glossary` next to a file or its folder
pub fn glossary(path: &Path, language: &str) -> Option<PathBuf> {
    let main = language.split('-').next().unwrap_or(language);
    let names = [language, main].map(|l| format!("glossary/{l}.toml"));
    let folders = path.ancestors().skip(1).take(4);
    let all = folders.flat_map(|f| names.iter().map(move |n| f.join(n)));
    all.into_iter().find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("byo-translations-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn places() {
        let of = |p: &str| root(Path::new(p)).unwrap();
        assert_eq!(of("/a/locale/de/b.po"), Path::new("/a/locale"));
        assert_eq!(of("/a/de/LC_MESSAGES/b.po"), Path::new("/a"));
        assert_eq!(of("/a/po/de.po"), Path::new("/a/po"));
    }

    #[test]
    fn suggestions() {
        let folder = folder("memory");
        for name in ["de", "fr", "glossary"] {
            fs::create_dir_all(folder.join(name)).unwrap();
        }
        let text = "msgid \"Delete this note?\"\nmsgstr \"Diese Notiz löschen?\"\n\n\
                    msgid \"Open\"\nmsgstr \"Öffnen\"\n\n#, fuzzy\nmsgid \"Close\"\nmsgstr \"Zu\"\n";
        fs::write(folder.join("de/a.po"), text).unwrap();
        fs::write(folder.join("fr/a.po"), text.replace("Öffnen", "Ouvrir")).unwrap();
        fs::write(folder.join("glossary/de.toml"), "").unwrap();
        let open = folder.join("de/b.po");
        let memory = Memory::load(&open, "de");
        let document = Document::read(
            "msgid \"Delete the note?\"\nmsgstr \"\"\n\nmsgid \"Open\"\nmsgstr \"\"\n\n\
             msgid \"Close\"\nmsgstr \"\"\n\nmsgid \"Open…\"\nmsgstr \"Öffnen …\"\n",
        );
        let similar = memory.suggest(&document, 0);
        assert_eq!(similar.len(), 1);
        assert_eq!(similar[0].texts, ["Diese Notiz löschen?"]);
        assert!(similar[0].likeness < 1.0 && similar[0].from.ends_with("a.po"));
        let same = memory.suggest(&document, 1);
        assert_eq!((&*same[0].texts[0], same[0].likeness), ("Öffnen", 1.0));
        // That of the document itself
        assert_eq!((&*same[1].texts[0], &*same[1].from), ("Öffnen …", ""));
        assert!(memory.suggest(&document, 2).is_empty());
        assert_eq!(memory.exact().len(), 2);
        let found = glossary(&open, "de-AT").unwrap();
        assert_eq!(found, folder.join("glossary/de.toml"));
        fs::remove_dir_all(&folder).unwrap();
    }
}
