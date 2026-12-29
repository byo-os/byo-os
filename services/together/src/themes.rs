//! The files that belong to settings: wallpapers, and themes that people have made themselves. All devices call a file by
//! the hash of what is in it, with the end of its name, such as `af13….png`. So nobody has to believe what
//! another device says about one, and none is sent twice.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use byo_kit::{files, folders};
use serde::{Deserialize, Serialize};

use crate::cx::Part;

/// Of a single file
pub const LARGEST: u64 = 64 * 1024 * 1024;

/// How much of a file goes into one answer
pub const PART: usize = 512 * 1024;

const ENDINGS: [&str; 7] = ["png", "jpg", "jpeg", "webp", "gif", "avif", "jxl"];

const LARGEST_TOML: u64 = 64 * 1024;
const LARGEST_THEME: u64 = 32 * 1024 * 1024;
const MOST_FILES: usize = 64;
const MOST_THEMES: usize = 50;

/// What a theme is made of
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bundle {
    pub toml: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<BundleFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BundleFile {
    /// In the folder of the theme, such as `blue/button.png`
    pub path: String,
    pub name: String,
    pub size: u64,
}

pub fn is_theme(id: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "_-".contains(c);
    (1..=64).contains(&id.len()) && !id.starts_with('-') && id.chars().all(is_fine)
}

/// Whether it can be the name of a file of ours. It can't lead anywhere else.
pub fn is_file_name(name: &str) -> bool {
    let is_hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    let Some((hash, ending)) = name.split_once('.') else {
        return false;
    };
    hash.len() == 64 && hash.chars().all(is_hex) && ENDINGS.contains(&ending)
}

fn is_path(path: &str) -> bool {
    let is_part = |part: &str| {
        let is_fine = |c: char| c.is_ascii_alphanumeric() || "._- @".contains(c);
        (1..=100).contains(&part.len())
            && !part.starts_with(['.', '-'])
            && part.chars().all(is_fine)
    };
    let ending = path.rsplit('.').next().unwrap_or_default().to_lowercase();
    path.split('/').count() <= 2 && path.split('/').all(is_part) && ENDINGS.contains(&&*ending)
}

impl Bundle {
    pub fn is_sound(&self) -> bool {
        let is_right =
            |f: &BundleFile| is_path(&f.path) && is_file_name(&f.name) && f.size <= LARGEST;
        let paths: BTreeSet<&str> = self.files.iter().map(|f| f.path.as_str()).collect();
        self.toml.len() as u64 <= LARGEST_TOML
            && self.toml.parse::<toml_edit::DocumentMut>().is_ok()
            && self.files.len() <= MOST_FILES
            && paths.len() == self.files.len()
            && self.files.iter().all(is_right)
            && self.files.iter().map(|f| f.size).sum::<u64>() <= LARGEST_THEME
    }
}

/// The files themselves. Only the thread for the disk has it.
#[derive(Debug)]
pub struct Shelf {
    /// Files from other devices
    folder: PathBuf,
    /// Themes of the person
    themes: PathBuf,
    known: HashMap<String, PathBuf>,
}

fn name_of(path: &Path) -> io::Result<(String, u64)> {
    let ending = path.extension().and_then(|e| e.to_str());
    let ending = ending.map(str::to_lowercase).unwrap_or_default();
    if !ENDINGS.contains(&&*ending) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let file = File::open(path)?;
    let about = file.metadata()?;
    if !about.is_file() || about.len() > LARGEST {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    let mut hasher = blake3::Hasher::new();
    let size = io::copy(&mut file.take(LARGEST), &mut hasher)?;
    Ok((format!("{}.{ending}", hasher.finalize().to_hex()), size))
}

impl Shelf {
    pub fn new(folder: PathBuf, themes: PathBuf) -> Self {
        Self {
            folder,
            themes,
            known: HashMap::new(),
        }
    }

    pub fn ours() -> Self {
        let data = folders::data().join("byo-os");
        Self::new(data.join("together/files"), data.join("themes"))
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The names of files that are here already
    pub fn names(&self) -> BTreeSet<String> {
        let all = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let names = all.filter_map(|e| e.file_name().into_string().ok());
        names.filter(|n| is_file_name(n)).collect()
    }

    pub fn hash(&mut self, path: &str) -> Option<String> {
        let path = PathBuf::from(path);
        let (name, _) = name_of(&path)
            .map_err(|e| tracing::info!("{} stays on this computer: {e}", path.display()))
            .ok()?;
        self.known.insert(name.clone(), path);
        Some(name)
    }

    fn find(&self, name: &str) -> Option<PathBuf> {
        if !is_file_name(name) {
            return None;
        }
        let known = self.known.get(name).cloned();
        Some(known.unwrap_or_else(|| self.folder.join(name)))
    }

    /// Only files that others were told about can be read.
    pub fn read(&self, name: &str, at: u64) -> Option<(u64, Vec<u8>)> {
        let mut file = File::open(self.find(name)?).ok()?;
        let size = file.metadata().ok()?.len();
        if size > LARGEST || at > size {
            return None;
        }
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut data = Vec::new();
        file.take(PART as u64).read_to_end(&mut data).ok()?;
        Some((size, data))
    }

    /// Returns the path once all of it is there and right.
    pub fn keep(&mut self, part: &Part) -> io::Result<Option<String>> {
        if !is_file_name(&part.name) || part.at + part.data.len() as u64 > LARGEST {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        folders::make_private(&self.folder)?;
        let half = self.folder.join(format!(".{}.part", part.name));
        let mut options = OpenOptions::new();
        options
            .create(true)
            .truncate(part.at == 0)
            .write(true)
            .mode(0o600);
        let mut file = options.open(&half)?;
        if file.metadata()?.len() != part.at {
            return Err(io::Error::other("a part is missing"));
        }
        file.seek(SeekFrom::End(0))?;
        file.write_all(&part.data)?;
        if !part.is_last {
            return Ok(None);
        }
        file.sync_all()?;
        let mut hasher = blake3::Hasher::new();
        io::copy(&mut File::open(&half)?, &mut hasher)?;
        if part.name.split('.').next() != Some(&*hasher.finalize().to_hex()) {
            let _ = fs::remove_file(&half);
            return Err(io::Error::other("it isn't the right file"));
        }
        let path = self.folder.join(&part.name);
        fs::rename(&half, &path)?;
        Ok(path.to_str().map(str::to_owned))
    }

    pub fn tidy(&self, kept: &BTreeSet<String>) {
        for name in self.names().difference(kept) {
            let _ = fs::remove_file(self.folder.join(name));
        }
    }

    /// The themes in the person's folder
    pub fn themes(&mut self) -> BTreeMap<String, Bundle> {
        let mut all = BTreeMap::new();
        let entries = fs::read_dir(&self.themes).into_iter().flatten().flatten();
        for entry in entries {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let id = name.strip_suffix(".toml").filter(|id| is_theme(id));
            let Some(id) = id.filter(|_| all.len() < MOST_THEMES) else {
                continue;
            };
            match self.bundle(id, &entry.path()) {
                Ok(bundle) if bundle.is_sound() => drop(all.insert(id.to_owned(), bundle)),
                Ok(_) => tracing::info!("the theme {id} is too large for other devices"),
                Err(e) => tracing::warn!("the theme {id} can't be read: {e}"),
            }
        }
        all
    }

    fn bundle(&mut self, id: &str, file: &Path) -> io::Result<Bundle> {
        let mut toml = String::new();
        let file = File::open(file)?;
        file.take(LARGEST_TOML + 1).read_to_string(&mut toml)?;
        let mut bundle = Bundle {
            toml,
            files: Vec::new(),
        };
        self.pictures(&self.themes.join(id), "", &mut bundle)?;
        bundle.files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(bundle)
    }

    fn pictures(&mut self, folder: &Path, before: &str, bundle: &mut Bundle) -> io::Result<()> {
        let entries = match fs::read_dir(folder) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            entries => entries?,
        };
        for entry in entries {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let path = format!("{before}{name}");
            // Links aren't followed.
            let kind = entry.file_type()?;
            if kind.is_dir() && before.is_empty() {
                self.pictures(&entry.path(), &format!("{name}/"), bundle)?;
            } else if kind.is_file() && is_path(&path) && bundle.files.len() <= MOST_FILES {
                let (name, size) = name_of(&entry.path())?;
                self.known.insert(name.clone(), entry.path());
                bundle.files.push(BundleFile { path, name, size });
            }
        }
        Ok(())
    }

    pub fn install(&mut self, id: &str, bundle: &Bundle) -> io::Result<()> {
        if !is_theme(id) || !bundle.is_sound() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let folder = self.themes.join(id);
        for file in &bundle.files {
            let to = folder.join(&file.path);
            let from = self.find(&file.name).unwrap_or_default();
            if from != to {
                files::store(&to, fs::read(from)?)?;
            }
        }
        // This one last, as `byo-settings` looks at the theme when it changes.
        files::store(&self.themes.join(format!("{id}.toml")), &bundle.toml)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = format!("byo-together-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn shelf(folder: &Path) -> Shelf {
        fs::create_dir_all(folder.join("themes")).unwrap();
        Shelf::new(folder.join("files"), folder.join("themes"))
    }

    #[test]
    fn names_lead_nowhere_else() {
        let hash = "a".repeat(64);
        assert!(is_file_name(&format!("{hash}.png")));
        for bad in ["../a.png", "a.png", "", ".", "/etc/passwd"] {
            assert!(
                !is_file_name(bad) && !is_path(&format!("{bad}/..")),
                "{bad}"
            );
        }
        assert!(!is_file_name(&format!("{hash}.sh")) && !is_file_name(&format!("{hash}.a/b.png")));
        assert!(is_path("blue/button@2x.png") && !is_path("a/b/c.png") && !is_path(".a.png"));
        assert!(is_theme("my-theme") && !is_theme("../a") && !is_theme("a.b"));
    }

    #[test]
    fn a_theme_moves() {
        let (a, b) = (folder("a"), folder("b"));
        let (mut one, mut other) = (shelf(&a), shelf(&b));
        fs::write(a.join("themes/mine.toml"), "name = \"Mine\"\n").unwrap();
        fs::create_dir_all(a.join("themes/mine/blue")).unwrap();
        let picture = vec![7; PART + 10];
        fs::write(a.join("themes/mine/blue/a.png"), &picture).unwrap();
        fs::write(a.join("themes/mine/run.sh"), "no").unwrap();
        let all = one.themes();
        let bundle = &all["mine"];
        assert_eq!(bundle.files.len(), 1);
        let name = &bundle.files[0].name;
        assert!(other.install("mine", bundle).is_err());
        assert!(!b.join("themes/mine.toml").exists());

        let mut at = 0;
        loop {
            let (size, data) = one.read(name, at).unwrap();
            let next = at + data.len() as u64;
            let part = Part {
                name: name.clone(),
                at,
                data,
                is_last: next == size,
            };
            let done = other.keep(&part).unwrap();
            // The same once more doesn't fit any more.
            assert!(
                at == 0
                    || other
                        .keep(&Part {
                            is_last: false,
                            ..part
                        })
                        .is_err()
            );
            at = next;
            if done.is_some() {
                break;
            }
        }
        other.install("mine", bundle).unwrap();
        assert_eq!(fs::read(b.join("themes/mine/blue/a.png")).unwrap(), picture);
        assert_eq!(other.themes(), all);

        let wrong = Part {
            name: name.clone(),
            at: 0,
            data: b"something else".to_vec(),
            is_last: true,
        };
        assert!(other.keep(&wrong).is_err());
        assert_eq!(other.names().len(), 1);
        other.tidy(&BTreeSet::new());
        assert!(other.names().is_empty());
        for folder in [a, b] {
            let _ = fs::remove_dir_all(folder);
        }
    }
}
