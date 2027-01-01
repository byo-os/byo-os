//! Which fonts there are, and installing, removing and disabling those of the user.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use byo_kit::find::compare_names;
use byo_kit::folders::{self, home};
use byo_kit::tr;
use byo_kit::{files, trash};

use crate::face::{self, Style};

/// How deep folders in folders are looked into
const MAX_DEPTH: usize = 8;

/// How many files with fonts there can be
const MAX_FILES: usize = 20_000;

/// Fonts for the web aren't among them, as nothing else can use these.
const ENDINGS: [&str; 4] = ["ttf", "otf", "ttc", "otc"];
/// Those of components can also be made of pictures. Nobody can choose these, but the compositor uses them, and has to hear of new ones.
const PICTURES: &str = "pcf";

/// It only has what other fonts of ours don't.
const SYMBOLS: &str = "BYO Symbols";

/// Whose fonts are in a folder
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    System,
    Byo,
    User,
}

impl Owner {
    pub fn name(self) -> &'static str {
        match self {
            Owner::System => "system",
            Owner::Byo => "byo",
            Owner::User => "user",
        }
    }
}

/// Where fonts are
#[derive(Debug, Clone)]
pub struct Folders {
    /// Those of the user, which one can change
    pub user: PathBuf,
    /// Those of the user that nobody should find for now
    pub disabled: PathBuf,
    pub trash: PathBuf,
    /// All others. What is in several of them counts for the first.
    pub others: Vec<(PathBuf, Owner)>,
}

/// Paths in a variable, or else these
fn paths(variable: &str, usual: &str) -> Vec<PathBuf> {
    let set = std::env::var_os(variable).filter(|v| !v.is_empty());
    let all = std::env::split_paths(&set.unwrap_or_else(|| usual.into())).collect::<Vec<_>>();
    all.into_iter().filter(|p| p.is_absolute()).collect()
}

impl Folders {
    pub fn of_user() -> Self {
        let data = folders::data();
        let is_apple = cfg!(target_vendor = "apple");
        let user = match std::env::var_os("LOCALAPPDATA") {
            _ if cfg!(target_os = "macos") => home().join("Library/Fonts"),
            // Where Windows has those that are for one person
            Some(local) if cfg!(windows) => PathBuf::from(local).join("Microsoft/Windows/Fonts"),
            _ => data.join("fonts"),
        };
        let assets = std::env::var_os("BYO_ASSETS").map(PathBuf::from);
        let assets = assets.filter(|a| a.is_absolute()).unwrap_or_else(|| {
            // When it runs from the folder with the sources
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets").into()
        });
        // What is next to that font are thousands of icons.
        let ours = [assets.join("fonts"), assets.join("nudge/NudgeEmoji.ttf")];
        let mut others = ours.map(|f| (f, Owner::Byo)).to_vec();
        // Those of components, such as the one that a theme was made for
        others.push((data.join("byo/fonts"), Owner::Byo));
        let shared = byo_kit::component::list::shared_folders().into_iter();
        others.extend(shared.map(|f| (f.join("fonts"), Owner::Byo)));
        others.push((home().join(".fonts"), Owner::User));
        let system = match is_apple {
            true => vec!["/Library/Fonts".into(), "/System/Library/Fonts".into()],
            false if cfg!(windows) => {
                let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:/Windows".into());
                vec![PathBuf::from(windows).join("Fonts")]
            }
            false => paths("XDG_DATA_DIRS", "/usr/local/share:/usr/share")
                .into_iter()
                .map(|d| d.join("fonts"))
                .collect(),
        };
        others.extend(system.into_iter().map(|f| (f, Owner::System)));
        Self {
            user,
            disabled: data.join("byo-os/fonts/disabled"),
            trash: folders::trash_folder(),
            others,
        }
    }

    /// Where fonts can come and go
    pub fn all(&self) -> impl Iterator<Item = &Path> {
        let mine = [self.user.as_path(), self.disabled.as_path()];
        mine.into_iter()
            .chain(self.others.iter().map(|(f, _)| f.as_path()))
    }
}

/// A font that is installed
#[derive(Debug, Clone, PartialEq)]
pub struct Font {
    pub path: PathBuf,
    /// Which one of the file
    pub index: u32,
    pub style: Style,
    pub from: Owner,
    pub is_disabled: bool,
    /// In seconds since 1970
    pub added: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Family {
    pub name: String,
    /// The one that shows best what the family looks like is the first.
    pub fonts: Vec<Font>,
}

impl Family {
    pub fn first(&self) -> &Font {
        &self.fonts[0]
    }

    pub fn is_disabled(&self) -> bool {
        self.fonts.iter().all(|f| f.is_disabled)
    }

    pub fn from(&self) -> Owner {
        let all = self.fonts.iter().map(|f| f.from);
        all.max().unwrap_or(Owner::System)
    }

    pub fn added(&self) -> u64 {
        self.fonts.iter().map(|f| f.added).max().unwrap_or(0)
    }
}

/// All fonts, by their names
#[derive(Debug, Default)]
pub struct Library {
    pub families: Vec<Family>,
    /// The same as long as there are the same fonts
    pub version: String,
}

impl Library {
    pub fn find(&self, name: &str) -> Option<&Family> {
        let name = name.to_lowercase();
        self.families.iter().find(|f| f.name.to_lowercase() == name)
    }
}

/// What a file had in it when it had this size, and was changed then
struct Known {
    size: u64,
    changed: SystemTime,
    styles: Arc<Vec<(u32, Style)>>,
}

/// Reads fonts, but each of them only once.
#[derive(Default)]
pub struct Scanner {
    known: HashMap<PathBuf, Known>,
}

struct Found {
    /// As it was found, which can be a link
    path: PathBuf,
    /// Where it really is
    real: PathBuf,
    from: Owner,
    is_disabled: bool,
}

/// Look for files with fonts in a folder. It can also be a single file.
fn walk(
    folder: &Path,
    from: Owner,
    is_disabled: bool,
    seen: &mut HashSet<PathBuf>,
    found: &mut Vec<Found>,
) {
    let mut folders = vec![(folder.to_owned(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        let paths: Vec<PathBuf> = match fs::read_dir(&folder) {
            Ok(entries) => entries.flatten().map(|e| e.path()).collect(),
            Err(_) if folder.is_file() => vec![folder],
            Err(_) => continue,
        };
        for path in paths {
            // These aren't meant to be seen, and names of the others have to fit in one line.
            let name = path.file_name().unwrap_or_default();
            let is_usable = !name.as_encoded_bytes().starts_with(b".")
                && path.to_str().is_some_and(|p| !p.contains(char::is_control));
            if !is_usable || found.len() >= MAX_FILES {
                continue;
            }
            let Ok(real) = path.canonicalize() else {
                continue;
            };
            if real.is_dir() {
                if depth < MAX_DEPTH && seen.insert(real) {
                    folders.push((path, depth + 1));
                }
            } else if (is_font(&path) || from == Owner::Byo && has_pictures(&path))
                && seen.insert(real.clone())
            {
                found.push(Found {
                    path,
                    real,
                    from,
                    is_disabled,
                });
            }
        }
    }
}

fn is_font(path: &Path) -> bool {
    let ending = path.extension().and_then(OsStr::to_str);
    ending.is_some_and(|e| ENDINGS.iter().any(|known| known.eq_ignore_ascii_case(e)))
}

fn has_pictures(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == PICTURES)
}

/// How far a font is from what one expects a family to look like
fn distance(font: &Font) -> (bool, u32, u16) {
    let Style {
        weight, stretch, ..
    } = font.style;
    let stretch = (100f32.clamp(stretch.0, stretch.1) - 100.0).abs();
    let weight = 400u16.clamp(weight.0, weight.1).abs_diff(400);
    (font.style.is_italic, stretch as u32, weight)
}

/// Put the best first, and leave out what is there twice, such as in a folder of the user and in
/// one of the system.
fn arrange(fonts: &mut Vec<Font>) {
    // Those that are disabled can't show anything.
    fonts.sort_by_key(|f| (f.is_disabled, distance(f), Reverse(f.from)));
    let mut seen = HashSet::new();
    fonts.retain(|f| {
        let style = &f.style;
        let is_same = (style.name.clone(), style.weight, style.is_italic);
        seen.insert((f.is_disabled, style.stretch.0 as u32, is_same))
    });
}

impl Scanner {
    fn read(&mut self, file: &Found, info: &fs::Metadata) -> Arc<Vec<(u32, Style)>> {
        let changed = info.modified().unwrap_or(UNIX_EPOCH);
        let known = self.known.get(&file.real);
        if let Some(known) = known.filter(|k| (k.size, k.changed) == (info.len(), changed)) {
            return known.styles.clone();
        }
        let styles = open(&file.real).and_then(|mut f| face::styles(&mut f));
        let styles = styles.unwrap_or_else(|e| {
            tracing::warn!("can't use {}: {e}", file.path.display());
            Vec::new()
        });
        let known = Known {
            size: info.len(),
            changed,
            styles: Arc::new(styles),
        };
        let styles = known.styles.clone();
        self.known.insert(file.real.clone(), known);
        styles
    }

    pub fn scan(&mut self, folders: &Folders) -> Library {
        let (mut seen, mut found) = (HashSet::new(), Vec::new());
        let mut look = |folder: &Path, from, is_disabled| {
            walk(folder, from, is_disabled, &mut seen, &mut found);
        };
        look(&folders.user, Owner::User, false);
        look(&folders.disabled, Owner::User, true);
        for (folder, from) in &folders.others {
            look(folder, *from, false);
        }
        // Folders have no order of their own.
        found.sort_by(|a, b| a.path.cmp(&b.path));

        let mut version = DefaultHasher::new();
        let mut families: BTreeMap<String, Family> = BTreeMap::new();
        for file in &found {
            let Ok(info) = fs::metadata(&file.real) else {
                continue;
            };
            let changed = info.modified().unwrap_or(UNIX_EPOCH);
            (&file.path, file.is_disabled, info.len(), changed).hash(&mut version);
            // Files can have been copied with the time that they are from.
            let added = info.created().unwrap_or(changed).max(changed);
            let added = added.duration_since(UNIX_EPOCH);
            let added = added.map_or(0, |t| t.as_secs());
            if has_pictures(&file.path) {
                continue;
            }
            for (index, style) in self.read(file, &info).iter() {
                // Those of a Mac that aren't for people start with a dot.
                if style.family.starts_with('.') || style.family == SYMBOLS {
                    continue;
                }
                let family = families.entry(style.family.to_lowercase());
                let family = family.or_insert_with(|| Family {
                    name: style.family.clone(),
                    fonts: Vec::new(),
                });
                family.fonts.push(Font {
                    path: file.path.clone(),
                    index: *index,
                    style: style.clone(),
                    from: file.from,
                    is_disabled: file.is_disabled,
                    added,
                });
            }
        }
        let real: HashSet<_> = found.into_iter().map(|f| f.real).collect();
        self.known.retain(|path, _| real.contains(path));

        let mut families: Vec<_> = families.into_values().collect();
        for family in &mut families {
            arrange(&mut family.fonts);
        }
        families.sort_by(|a, b| compare_names(&a.name, &b.name));
        Library {
            families,
            version: format!("{:016x}", version.finish()),
        }
    }
}

/// Open a file that may be anything.
pub fn open(path: &Path) -> Result<BufReader<File>, String> {
    let path = path
        .to_str()
        .ok_or(tr!("The file name has unsupported characters"))?;
    let file = byo::memory::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    match size > face::MAX_FILE {
        true => Err(tr!("The file is too large").into()),
        false => Ok(BufReader::new(file)),
    }
}

/// Move a file to another place on the same disk, without replacing anything.
fn move_to(path: &Path, folder: &Path) -> io::Result<PathBuf> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let new = files::free(folder, name);
    match fs::rename(path, &new) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            fs::copy(path, &new)?;
            fs::remove_file(path)?;
        }
        result => result?,
    }
    Ok(new)
}

/// Bring a file back from the trash, unless there is another in its place.
fn take_back(trashed: &Path, path: &Path) -> Result<(), String> {
    let name = path.file_name().unwrap_or_default();
    let shown = name.to_string_lossy();
    if fs::symlink_metadata(path).is_ok() {
        return Err(tr!("“{name}” already exists", name = shown));
    }
    if fs::symlink_metadata(trashed).is_err() {
        return Err(tr!("“{name}” is no longer in the Trash", name = shown));
    }
    let folder = path.parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    trash::take_back(trashed, path).map_err(|e| trash::describe(&e))
}

/// Install a file for the user, and return the families in it. One with the same name that has
/// the same fonts is an older version, and goes to the trash.
pub fn install(path: &Path, folders: &Folders) -> Result<Vec<String>, String> {
    let text = |e: io::Error| e.to_string();
    let source = path
        .to_str()
        .ok_or(tr!("The file name has unsupported characters"))?;
    if source.contains(char::is_control) {
        return Err(tr!("The file name has unsupported characters").into());
    }
    let data = byo::memory::read(source, face::MAX_FILE).map_err(text)?;
    let styles = face::check(&data)?;
    let mut families: Vec<_> = styles.iter().map(|(_, s)| s.family.clone()).collect();
    families.dedup();

    let name = path.file_name().ok_or(tr!("The file has no name"))?;
    let mut name = name.to_owned();
    if !is_font(Path::new(&name)) {
        let ending = match &data[..4] {
            b"ttcf" => ".ttc",
            b"OTTO" => ".otf",
            _ => ".ttf",
        };
        name.push(ending);
    }
    if name.as_encoded_bytes().starts_with(b".") {
        return Err(tr!("Files with names that start with a dot can’t be installed").into());
    }
    fs::create_dir_all(&folders.user).map_err(text)?;
    let mut new = folders.user.join(&name);
    if let Ok(mut old) = open(&new) {
        let same = |all: &[(u32, Style)]| -> Vec<_> {
            let names = all.iter().map(|(_, s)| (s.family.clone(), s.name.clone()));
            names.collect()
        };
        if face::styles(&mut old).is_ok_and(|old| same(&old) == same(&styles)) {
            if fs::read(&new).is_ok_and(|old| old == data) {
                return Ok(families);
            }
            trash::put_with(&folders.trash, &new).map_err(text)?;
        }
    }
    if fs::symlink_metadata(&new).is_ok() {
        new = files::free(&folders.user, &name);
    }
    files::write(&new, data).map_err(text)?;
    Ok(families)
}

/// The files of a family that belong to the user, and whether these are disabled
fn files_of(family: &Family, is_disabled: Option<bool>) -> Result<Vec<&Path>, String> {
    let mine = family.fonts.iter().filter(|f| f.from == Owner::User);
    let mine = mine.filter(|f| is_disabled.is_none_or(|d| f.is_disabled == d));
    // Collections have several in one file.
    let files: HashSet<_> = mine.map(|f| f.path.as_path()).collect();
    let mut files: Vec<_> = files.into_iter().collect();
    files.sort();
    match family.from() == Owner::User {
        true => Ok(files),
        false => Err(tr!(
            "“{font}” is a system font and can’t be changed",
            font = family.name
        )),
    }
}

/// The files of families that were removed, by the name of the family: where they are in the trash, and where they
/// were.
#[derive(Default)]
pub struct Removed(Vec<(String, Vec<(PathBuf, PathBuf)>)>);

/// More aren't remembered. All are still in the trash.
const REMEMBERED: usize = 100;

pub fn remove(family: &Family, folders: &Folders, removed: &mut Removed) -> Result<(), String> {
    let mut gone = Vec::new();
    let files = files_of(family, None)?.into_iter();
    let result = files.map(|file| {
        gone.push((trash::put_with(&folders.trash, file)?, file.to_owned()));
        Ok(())
    });
    let result = result.collect::<io::Result<()>>();
    removed.0.push((family.name.clone(), gone));
    if removed.0.len() > REMEMBERED {
        removed.0.remove(0);
    }
    result.map_err(|e| e.to_string())
}

/// Bring back what was removed last by this name.
pub fn restore(name: &str, removed: &mut Removed) -> Result<(), String> {
    let at = removed.0.iter().rposition(|(n, _)| n == name);
    let at = at.ok_or_else(|| tr!("“{name}” wasn’t moved to the Trash", name))?;
    let (_, files) = removed.0.remove(at);
    let mut result = Ok(());
    // One that is in the way doesn't matter to the others.
    for (trashed, path) in files {
        result = result.and(take_back(&trashed, &path));
    }
    result
}

/// Fonts that are disabled are in another folder, so that no program finds them.
pub fn set_enabled(family: &Family, folders: &Folders, is_enabled: bool) -> Result<(), String> {
    let (from, to) = match is_enabled {
        true => (&folders.disabled, &folders.user),
        false => (&folders.user, &folders.disabled),
    };
    for file in files_of(family, Some(is_enabled))? {
        let is_link = fs::read_link(file).is_ok_and(|to| to.is_relative());
        if is_link {
            // It would point to somewhere else.
            return Err(tr!(
                "“{file}” is a symbolic link and can’t be moved",
                file = file.display()
            ));
        }
        // Those from other folders of the user go where the rest is.
        let inside = file.strip_prefix(from).unwrap_or(Path::new(""));
        let folder = to.join(inside.parent().unwrap_or(Path::new("")));
        move_to(file, &folder).map_err(|e| e.to_string())?;
    }
    Ok(())
}
