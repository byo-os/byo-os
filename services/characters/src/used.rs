//! What people have used lately, and what they like. It is there the next time, too.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::data::{TONES, codes, from_codes};

/// How many are remembered
const MOST: usize = 64;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Used {
    /// The last one is the first.
    pub recent: Vec<String>,
    pub favorites: Vec<String>,
    /// The color of the skin that emoji have, from 1 to 5, or 0
    pub tone: usize,
}

pub fn path() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
    data.join("byo-os/characters/used.txt")
}

impl Used {
    pub fn note(&mut self, text: &str) {
        self.recent.retain(|t| t != text);
        self.recent.insert(0, text.to_owned());
        self.recent.truncate(MOST);
    }

    pub fn is_favorite(&self, text: &str) -> bool {
        self.favorites.iter().any(|t| t == text)
    }

    pub fn favor(&mut self, text: &str, is_favorite: bool) {
        match is_favorite {
            true if !self.is_favorite(text) => self.favorites.push(text.to_owned()),
            true => {}
            false => self.favorites.retain(|t| t != text),
        }
    }

    /// One per line, by their codes, as they can be line breaks themselves
    pub fn write(&self) -> String {
        let mut text = format!("tone {}\n", self.tone);
        for (name, all) in [("recent", &self.recent), ("favorite", &self.favorites)] {
            all.iter()
                .for_each(|t| text += &format!("{name} {}\n", codes(t)));
        }
        text
    }

    /// Lines that can't be read are left out.
    pub fn read(text: &str) -> Self {
        let mut used = Self::default();
        for (name, value) in text.lines().filter_map(|l| l.split_once(' ')) {
            match (name, from_codes(value)) {
                ("tone", _) => {
                    let tone = value.parse().ok().filter(|t| *t <= TONES.len());
                    used.tone = tone.unwrap_or(0);
                }
                ("recent", Some(text)) if used.recent.len() < MOST => used.recent.push(text),
                ("favorite", Some(text)) => used.favor(&text, true),
                _ => {}
            }
        }
        used
    }

    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::read(&text),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("can't read {}: {e}", path.display());
                }
                Self::default()
            }
        }
    }

    /// Either all of it is there, or what was there before.
    pub fn store(&self, path: &Path) -> io::Result<()> {
        let folder = path.parent().unwrap_or(Path::new("/"));
        std::fs::create_dir_all(folder)?;
        let new = path.with_extension("new");
        let mut file = std::fs::File::create(&new)?;
        file.write_all(self.write().as_bytes())?;
        file.sync_all()?;
        std::fs::rename(new, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let mut used = Used {
            tone: 3,
            ..Used::default()
        };
        used.note("→");
        used.note("\n");
        used.note("👋🏽");
        used.note("→");
        used.favor("★", true);
        used.favor("★", true);
        assert_eq!(used.recent, ["→", "👋🏽", "\n"]);
        assert_eq!(used.favorites, ["★"]);
        assert_eq!(Used::read(&used.write()), used);
        used.favor("★", false);
        assert!(used.favorites.is_empty());
        let odd = Used::read("tone 9\nrecent x\nrecent D800\nwhat 41\nrecent 41\n\n");
        assert_eq!((odd.tone, odd.recent), (0, vec!["A".to_owned()]));
    }

    #[test]
    fn only_so_many() {
        let mut used = Used::default();
        for c in '\u{4e00}'..'\u{4f00}' {
            used.note(&c.to_string());
        }
        assert_eq!(used.recent.len(), MOST);
        assert_eq!(used.recent[0], "\u{4eff}");
    }
}
