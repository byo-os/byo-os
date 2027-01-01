//! Where translations are: what programs bring along, and what we have for everyone.

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;

use byo_kit::language::{main_part, plain};

use crate::po::Po;

/// The largest file that is read, in bytes
const LARGEST: u64 = 8 << 20;
/// How many files of a folder count
const MOST: usize = 500;

/// Words that are the same in all programs, such as “Cancel”
const COMMON: [(&str, &str); 4] = [
    ("ar", include_str!("../common/ar.po")),
    ("he", include_str!("../common/he.po")),
    ("ja", include_str!("../common/ja.po")),
    ("pt-BR", include_str!("../common/pt-BR.po")),
];

/// The best of these for someone who wants `wanted`: the same, one that is less specific, or else another kind of the
/// same language
pub fn closest<'a>(wanted: &str, all: impl Iterator<Item = &'a str> + Clone) -> Option<&'a str> {
    let mut part = wanted;
    loop {
        if let Some(found) = all.clone().find(|l| l.eq_ignore_ascii_case(part)) {
            return Some(found);
        }
        let Some((start, _)) = part.rsplit_once('-') else {
            break;
        };
        part = start;
    }
    let main = main_part(wanted);
    all.clone().find(|l| main_part(l) == main)
}

pub fn common(language: &str) -> Option<&'static Po> {
    static ALL: OnceLock<Vec<(&str, Po)>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        COMMON
            .iter()
            .map(|(l, text)| (*l, Po::read(text)))
            .collect()
    });
    let found = closest(language, all.iter().map(|(l, _)| *l))?;
    all.iter().find(|(l, _)| *l == found).map(|(_, po)| po)
}

/// One `catalog` object
pub struct Catalog {
    pub source: String,
    /// The language of each file
    files: HashMap<String, PathBuf>,
    read: HashMap<String, Option<Rc<Po>>>,
}

fn read(path: &Path) -> Option<Po> {
    // Anything else could take forever.
    let size = path.metadata().ok().filter(|m| m.is_file())?.len();
    if size > LARGEST {
        tracing::warn!("{} is too large", path.display());
        return None;
    }
    let mut text = Vec::new();
    let file = File::open(path).ok()?;
    file.take(LARGEST).read_to_end(&mut text).ok()?;
    Some(Po::read(&String::from_utf8_lossy(&text)))
}

impl Catalog {
    pub fn new(get: impl Fn(&str) -> Option<String>) -> Self {
        let mut catalog = Self {
            source: get("source").map_or_else(|| "en".to_owned(), |l| plain(&l)),
            files: HashMap::new(),
            read: HashMap::new(),
        };
        if let (Some(language), Some(text)) = (get("language"), get("text")) {
            let po = Some(Rc::new(Po::read(&text)));
            catalog.read.insert(plain(&language), po);
        }
        let folder = get("path").map(PathBuf::from).filter(|p| p.is_absolute());
        if let Some(folder) = folder {
            let files = std::fs::read_dir(&folder).inspect_err(|e| {
                tracing::warn!("can't read {}: {e}", folder.display());
            });
            for path in files.into_iter().flatten().flatten().take(MOST) {
                let path = path.path();
                if path.extension().is_some_and(|e| e == "po")
                    && let Some(name) = path.file_stem().and_then(|n| n.to_str())
                {
                    catalog.files.insert(plain(name), path);
                }
            }
        }
        catalog
    }

    /// The languages that there are, apart from that of the source
    pub fn languages(&self) -> impl Iterator<Item = &str> + Clone {
        self.files
            .keys()
            .chain(self.read.keys())
            .map(String::as_str)
    }

    pub fn po(&mut self, language: &str) -> Option<Rc<Po>> {
        if let Some(known) = self.read.get(language) {
            return known.clone();
        }
        let po = read(self.files.get(language)?).map(Rc::new);
        if let Some(po) = &po {
            tracing::info!("{language}: {} texts", po.len());
        }
        self.read.insert(language.to_owned(), po.clone());
        po
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_languages() {
        let all = ["pt-BR", "pt", "zh-Hant", "de"];
        let of = |wanted| closest(wanted, all.into_iter());
        assert_eq!(of("pt-BR"), Some("pt-BR"));
        assert_eq!(of("pt-PT"), Some("pt"));
        assert_eq!(of("zh-Hant-TW"), Some("zh-Hant"));
        assert_eq!(of("de-AT"), Some("de"));
        assert_eq!(of("fr"), None);
        assert_eq!(closest("pt", ["pt-BR"].into_iter()), Some("pt-BR"));
    }

    /// Each has the same, and nothing is missing.
    #[test]
    fn what_is_common_is_there() {
        let keys = |text: &str| {
            let mut all: Vec<String> = text
                .lines()
                .filter(|l| l.starts_with("msgid ") || l.starts_with("msgctxt "))
                .map(str::to_owned)
                .collect();
            all.sort();
            all
        };
        let first = keys(COMMON[0].1);
        for (language, text) in COMMON {
            assert_eq!(keys(text), first, "{language}");
            let entries = text
                .lines()
                .filter(|l| l.starts_with("msgid ") && *l != "msgid \"\"")
                .count();
            assert_eq!(
                Po::read(text).len(),
                entries,
                "{language}: one is empty or there twice"
            );
        }
    }
}
