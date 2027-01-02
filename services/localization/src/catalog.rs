//! Where translations are: what programs bring along.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use byo::Prop;
use byo_kit::language::plain;
use byo_kit::localized::po::Po;
use byo_kit::localized::read;
use byo_kit::props::get;

/// How many files of a folder count
const MOST: usize = 500;

/// One `catalog` object
pub struct Catalog {
    pub source: String,
    /// The language of each file
    files: HashMap<String, PathBuf>,
    read: HashMap<String, Option<Rc<Po>>>,
}

impl Catalog {
    pub fn new(props: &[Prop]) -> Self {
        let get = |name: &str| get(props, name).map(str::to_owned);
        let mut catalog = Self {
            source: get("source").map_or_else(|| "en".to_owned(), |l| plain(&l)),
            files: HashMap::new(),
            read: HashMap::new(),
        };
        if let (Some(language), Some(text)) = (get("language"), get("text")) {
            let po = Some(Rc::new(Po::read(&text)));
            catalog.read.insert(plain(&language), po);
        }
        for prop in props {
            if let Prop::Value { key, value } = prop
                && let Some(language) = key.strip_prefix("text-")
            {
                let po = Some(Rc::new(Po::read(value)));
                catalog.read.insert(plain(language), po);
            }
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

    pub fn is_empty(&self) -> bool {
        self.languages().next().is_none()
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
