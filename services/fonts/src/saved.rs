//! What people have done with fonts, which is the same in all apps: which they have used, and where the panel was.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// How many families are remembered
const RECENT: usize = 20;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Saved {
    /// Where all this is kept. Nowhere, for tests
    path: Option<PathBuf>,
    /// The last one is the first.
    pub recent: Vec<String>,
    /// Where the panel was
    pub place: Option<(f64, f64)>,
}

/// The file for it
pub fn file() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
    data.join("byo-os/fonts/chosen.txt")
}

/// Either all of it is there, or what was there before.
fn write_file(path: &Path, data: &[u8]) -> io::Result<()> {
    let folder = path.parent().unwrap_or(path);
    std::fs::create_dir_all(folder)?;
    let new = folder.join(format!(".chosen-{}.new", std::process::id()));
    let written = std::fs::File::create(&new).and_then(|mut file| {
        file.write_all(data)?;
        file.sync_all()
    });
    let done = written.and_then(|()| std::fs::rename(&new, path));
    done.inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

impl Saved {
    pub fn load(path: PathBuf) -> Self {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        Self {
            path: Some(path),
            ..Self::read(&text)
        }
    }

    pub fn read(text: &str) -> Self {
        let mut saved = Self::default();
        for (name, value) in text.lines().filter_map(|l| l.split_once(' ')) {
            match name {
                "recent" if saved.recent.len() < RECENT => saved.recent.push(value.to_owned()),
                "place" => {
                    let mut parts = value.split(' ').map(|n| n.parse::<f64>().ok());
                    let place = parts.next().flatten().zip(parts.next().flatten());
                    saved.place = place.filter(|(x, y)| x.is_finite() && y.is_finite());
                }
                _ => {}
            }
        }
        saved
    }

    pub fn write(&self) -> String {
        let place = self.place.map(|(x, y)| format!("place {x} {y}\n"));
        let recent = self.recent.iter().map(|name| format!("recent {name}\n"));
        place.into_iter().chain(recent).collect()
    }

    pub fn store(&self) {
        let Some(path) = &self.path else {
            return;
        };
        if let Err(e) = write_file(path, self.write().as_bytes()) {
            tracing::warn!("can't write {}: {e}", path.display());
        }
    }

    /// Someone uses this family now. Returns whether the list is another one.
    pub fn note(&mut self, family: &str) -> bool {
        if self.recent.first().is_some_and(|f| f == family) || family.contains(['\n', '\r']) {
            return false;
        }
        self.recent.retain(|f| f != family);
        self.recent.insert(0, family.to_owned());
        self.recent.truncate(RECENT);
        self.store();
        true
    }
}
