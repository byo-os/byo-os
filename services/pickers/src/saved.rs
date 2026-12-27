//! What people have done with colors: which they have used, saved and put into palettes, and how short their crayons
//! are. It is the same in all apps, and still there the next time.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::color::Color;
use crate::crayons;

/// How many are remembered
const RECENT: usize = 22;
const MOST: usize = 500;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Palette {
    pub name: String,
    pub colors: Vec<Color>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Saved {
    /// Where all this is kept. Nowhere, for tests
    pub path: Option<PathBuf>,
    /// The last one is the first.
    pub recent: Vec<Color>,
    pub colors: Vec<Color>,
    pub palettes: Vec<Palette>,
    /// How often each crayon was used
    pub crayons: Vec<u32>,
    /// The picture that colors are taken from
    pub picture: Option<PathBuf>,
    /// Which page was open, and which sliders
    pub page: String,
    pub sliders: String,
    /// Where the panel was
    pub place: Option<(f64, f64)>,
}

/// Where this program keeps its files
pub fn folder() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
    data.join("byo-os/pickers")
}

/// Either all of it is there, or what was there before. Others can't read it.
pub fn write_file(path: &Path, data: &[u8]) -> io::Result<()> {
    write_as(path, data, 0o600)
}

/// A file of the user: whoever could read it before still can, and links to it stay links.
pub fn write_over(path: &Path, data: &[u8]) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let old = std::fs::metadata(&path).ok().map(|i| i.permissions());
    write_as(&path, data, 0o666)?;
    if let Some(old) = old.filter(|o| o.mode() & 0o777 != 0) {
        std::fs::set_permissions(&path, old)?;
    }
    Ok(())
}

fn write_as(path: &Path, data: &[u8], mode: u32) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let folder = path.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(folder)?;
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(".{}.new", std::process::id()));
    let new = folder.join(name);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(mode);
    let written = options.open(&new).and_then(|mut file| {
        file.write_all(data)?;
        file.sync_all()
    });
    let done = written.and_then(|()| std::fs::rename(&new, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

impl Saved {
    /// `is_same` if someone is still choosing: only the last one of these counts.
    pub fn note(&mut self, color: Color, is_same: bool) {
        if is_same && !self.recent.is_empty() {
            self.recent.remove(0);
        }
        let hex = color.hex();
        self.recent.retain(|c| c.hex() != hex);
        self.recent.insert(0, color);
        self.recent.truncate(RECENT);
    }

    pub fn wear(&mut self, crayon: usize) {
        if self.crayons.len() <= crayon {
            self.crayons.resize(crayon + 1, 0);
        }
        self.crayons[crayon] = self.crayons[crayon].saturating_add(1);
    }

    pub fn uses(&self, crayon: usize) -> u32 {
        self.crayons.get(crayon).copied().unwrap_or(0)
    }

    /// A name that no other palette has
    pub fn free_name(&self, name: &str) -> String {
        let is_free = |name: &str| self.palettes.iter().all(|p| p.name != name);
        let numbered = (2..).map(|n| format!("{name} {n}"));
        let mut all = std::iter::once(name.to_owned()).chain(numbered);
        all.find(|n| is_free(n)).expect("there is no end of them")
    }

    pub fn write(&self) -> String {
        let mut text = String::new();
        let mut line = |name: &str, value: &str| {
            if !value.is_empty() {
                text += &format!("{name} {}\n", value.replace(['\n', '\r'], " "));
            }
        };
        line("page", &self.page);
        line("sliders", &self.sliders);
        if let Some((x, y)) = self.place {
            line("place", &format!("{x:.0} {y:.0}"));
        }
        if let Some(picture) = self.picture.as_ref().and_then(|p| p.to_str()) {
            line("picture", picture);
        }
        self.recent.iter().for_each(|c| line("recent", &c.hex()));
        self.colors.iter().for_each(|c| line("saved", &c.hex()));
        for palette in &self.palettes {
            line("palette", &palette.name);
            palette.colors.iter().for_each(|c| line("color", &c.hex()));
        }
        for (i, uses) in self.crayons.iter().enumerate().filter(|(_, n)| **n > 0) {
            // By its color, as it could be in another place in the next version
            line("crayon", &format!("{} {uses}", crayons::color(i).hex()));
        }
        text
    }

    /// Lines that can't be read are left out.
    pub fn read(text: &str) -> Self {
        let mut saved = Self::default();
        for (name, value) in text.lines().filter_map(|l| l.split_once(' ')) {
            let color = Color::parse(value);
            match (name, color) {
                ("page", _) => value.clone_into(&mut saved.page),
                ("sliders", _) => value.clone_into(&mut saved.sliders),
                ("place", _) => {
                    let place = value.split_once(' ');
                    let place = place.and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
                    saved.place =
                        place.filter(|(x, y): &(f64, f64)| x.is_finite() && y.is_finite());
                }
                ("picture", _) => saved.picture = Some(value.into()),
                ("recent", Some(color)) if saved.recent.len() < RECENT => saved.recent.push(color),
                ("saved", Some(color)) if saved.colors.len() < MOST => saved.colors.push(color),
                ("palette", _) => saved.palettes.push(Palette {
                    name: value.to_owned(),
                    colors: Vec::new(),
                }),
                ("color", Some(color)) => {
                    if let Some(last) = saved.palettes.last_mut().filter(|p| p.colors.len() < MOST)
                    {
                        last.colors.push(color);
                    }
                }
                ("crayon", _) => {
                    let parts = value.split_once(' ');
                    let parts = parts.and_then(|(color, n)| {
                        let mut all = 0..crayons::ALL.len();
                        let i = all.find(|i| crayons::color(*i).hex() == color)?;
                        Some((i, n.parse::<u32>().ok()?))
                    });
                    if let Some((i, uses)) = parts {
                        saved.crayons.resize(saved.crayons.len().max(i + 1), 0);
                        saved.crayons[i] = uses;
                    }
                }
                _ => {}
            }
        }
        saved
    }

    pub fn load(path: PathBuf) -> Self {
        let saved = match std::fs::read_to_string(&path) {
            Ok(text) => Self::read(&text),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("can't read {}: {e}", path.display());
                }
                Self::default()
            }
        };
        Self {
            path: Some(path),
            ..saved
        }
    }

    pub fn store(&self) {
        if let Some(path) = &self.path
            && let Err(e) = write_file(path, self.write().as_bytes())
        {
            tracing::warn!("can't write {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color(text: &str) -> Color {
        Color::parse(text).unwrap()
    }

    #[test]
    fn there_and_back() {
        let mut saved = Saved {
            page: "crayons".into(),
            picture: Some("/home/ana/a b.png".into()),
            place: Some((-12.0, 340.0)),
            colors: vec![color("#ff000080")],
            palettes: vec![
                Palette {
                    name: "My colors".into(),
                    colors: vec![color("#123456"), color("#abcdef")],
                },
                Palette {
                    name: "Empty".into(),
                    colors: vec![],
                },
            ],
            ..Saved::default()
        };
        saved.note(color("#ffffff"), false);
        saved.wear(7);
        saved.wear(7);
        assert_eq!(Saved::read(&saved.write()), saved);
        let odd = Saved::read(
            "recent x\nplace 1\nplace NaN 2\ncolor #fff\ncrayon 9999999 1\ncrayon #123456 2\ncrayon a\nwhat\n",
        );
        assert_eq!(odd, Saved::default());
    }

    #[test]
    fn only_the_last_of_those_that_someone_tries() {
        let mut saved = Saved::default();
        saved.note(color("#111111"), false);
        saved.note(color("#222222"), false);
        saved.note(color("#333333"), true);
        saved.note(color("#111111"), true);
        assert_eq!(saved.recent, [color("#111111")]);
        (0..100).for_each(|i| saved.note(Color::from_bytes([i, 0, 0, 255]), false));
        assert_eq!(saved.recent.len(), RECENT);
    }

    #[test]
    fn names_of_palettes() {
        let mut saved = Saved::default();
        for name in ["A", "A 2"] {
            assert_eq!(saved.free_name("A"), name);
            saved.palettes.push(Palette {
                name: name.into(),
                colors: vec![],
            });
        }
        assert_eq!(saved.free_name("A"), "A 3");
    }

    #[test]
    fn files_are_complete() {
        let folder = std::env::temp_dir().join(format!("byo-pickers-{}", std::process::id()));
        let path = folder.join("in/a.txt");
        write_file(&path, b"one").unwrap();
        write_file(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(folder.join("in")).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
