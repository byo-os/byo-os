//! Our own pages: Markdown files next to each app, which are installed into `byo-os/help`. The first line says what
//! they are about:
//!
//! ```text
//! <!-- org.byo.Notes | org.byo.Notes | markdown, write, text -->
//! ```
//!
//! That is the app, the icon and words that people may look for. A topic has a number instead of the app, for the order.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::content::{self, Piece};

/// Where they are in a folder for data
const FOLDER: &str = "byo-os/help";

/// Larger files aren't help.
const LARGEST: u64 = 1 << 20;

#[derive(Debug, Clone, PartialEq)]
pub struct Topic {
    /// As in `help:notes`
    pub name: String,
    /// Empty if it isn't about an app
    pub app: String,
    order: u32,
    pub icon: String,
    /// What else people may call it
    pub words: String,
    pub title: String,
    /// The first sentence or so
    pub about: String,
    pub pieces: Vec<Piece>,
}

pub fn read(name: &str, text: &str) -> Option<Topic> {
    let (first, rest) = text.trim_start().split_once('\n')?;
    let said = first.trim().strip_prefix("<!--")?.strip_suffix("-->")?;
    let mut said = said.split('|').map(str::trim);
    let whose = said.next()?;
    let order = whose.parse().ok();
    let icon = said.next().unwrap_or_default().to_owned();
    let words = said.next().unwrap_or_default().to_owned();
    let mut pieces = content::of_markdown(rest);
    // The title is shown in its own way.
    let is_title = pieces
        .first()
        .and_then(Piece::heading)
        .is_some_and(|(level, _)| level == 1);
    let title = match is_title {
        true => pieces.remove(0).heading().map(|(_, t)| t.to_owned())?,
        false => return None,
    };
    let about = pieces.iter().find_map(|p| match &p.kind {
        content::Kind::Text(rich) => Some(rich.text.clone()),
        _ => None,
    });
    Some(Topic {
        name: name.to_owned(),
        app: if order.is_some() {
            String::new()
        } else {
            whose.to_owned()
        },
        order: order.unwrap_or(0),
        icon,
        words,
        title,
        about: about.unwrap_or_default(),
        pieces,
    })
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.map(|f| f.path());
    files
        .filter(|f| f.extension().is_some_and(|e| e == "md"))
        .collect()
}

fn read_file(name: &str, path: &Path) -> Option<Topic> {
    let size = std::fs::metadata(path).ok()?.len();
    let text = (size <= LARGEST).then(|| std::fs::read_to_string(path).ok())??;
    let topic = read(name, &text);
    if topic.is_none() {
        tracing::warn!("{} isn't a page of help", path.display());
    }
    topic
}

/// Those in the folder that this was built from, for when it isn't installed
fn built() -> Vec<(String, PathBuf)> {
    let program = std::env::current_exe().unwrap_or_default();
    let mut above = program.ancestors().map(|f| f.join("apps"));
    let Some(apps) = above.find(|f| f.join("help/pages").is_dir()) else {
        return Vec::new();
    };
    let name = |path: &Path| Some(path.file_name()?.to_str()?.to_owned());
    let own = std::fs::read_dir(&apps).into_iter().flatten().flatten();
    let own = own.filter_map(|app| Some((name(&app.path())?, app.path().join("HELP.md"))));
    let own = own.filter(|(_, path)| path.is_file());
    let topics = files(&apps.join("help/pages")).into_iter();
    let topics = topics.filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path)));
    own.chain(topics).collect()
}

/// Topics first, and then apps by name
pub fn all() -> Vec<Topic> {
    let mut found: BTreeMap<String, PathBuf> = built().into_iter().collect();
    for folder in byo_kit::types::data_folders() {
        for path in files(&folder.join(FOLDER)) {
            if let Some(name) = path.file_stem().and_then(|n| n.to_str()) {
                found.insert(name.to_owned(), path.clone());
            }
        }
    }
    let topics = found
        .iter()
        .filter_map(|(name, path)| read_file(name, path));
    sorted(topics.collect())
}

pub fn sorted(mut topics: Vec<Topic>) -> Vec<Topic> {
    topics.sort_by(|a, b| {
        let place = |t: &Topic| (!t.app.is_empty(), t.order);
        (place(a).cmp(&place(b))).then_with(|| byo_kit::find::compare_names(&a.title, &b.title))
    });
    topics
}
