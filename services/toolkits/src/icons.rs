//! Our icons for folders, drives and so on in programs that run in Wine. See `TOOLKITS.md`.
//!
//! A prefix has a copy of each program and library that is a part of Wine. Wine doesn't run them,
//! but its own ones, which are elsewhere. The copies are for those who read them as files, and that
//! is what its shell does to get icons, also its own. So other icons in them can't break anything,
//! and Wine writes new copies when it is updated.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, hash_map::DefaultHasher};
use std::fs::{File, Metadata, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use rustix::fs::{FlockOperation, fcntl_lock};

use crate::pe;
use crate::resources::{Data, Key, Name, u16_at, u32_at};

/// Where they are in a folder for data
const FOLDER: &str = "byo-os/wine-icons";
/// Where `fetch.sh` puts them if this is run from where it was built
const CHECKOUT: &str = "assets/nudge/wine-icons";
/// It says which file is for which number of which module.
const TABLE: &str = "numbers.json";

/// It has to change if we write the same icons in another way.
const FORMAT: u32 = 1;

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;

/// Where Wine has its copies, in `drive_c`
const PLACES: [&str; 7] = [
    "windows",
    SYSTEM[0],
    SYSTEM[1],
    "Program Files/Internet Explorer",
    "Program Files (x86)/Internet Explorer",
    "Program Files/Windows NT/Accessories",
    "Program Files (x86)/Windows NT/Accessories",
];
const SYSTEM: [&str; 2] = ["windows/system32", "windows/syswow64"];

/// Their icons are only read from memory, so ours would never be seen. Copy protection sometimes
/// compares the files with what is in memory, too.
const IN_MEMORY: [&str; 3] = ["user32.dll", "comctl32.dll", "comdlg32.dll"];

/// Windows has these, which are nothing but icons, and Wine doesn't.
const LIBRARIES: [&str; 3] = ["imageres.dll", "moricons.dll", "pifmgr.dll"];

/// All icons, for all modules
pub struct Set {
    /// It is another one if anything of it is.
    version: u64,
    /// The names of the icons in each module, and their files
    modules: BTreeMap<String, Vec<(Name, String)>>,
    files: BTreeMap<String, Vec<u8>>,
}

impl Set {
    /// Those that are installed, if any are
    pub fn find() -> Option<Self> {
        let program = std::env::current_exe().and_then(|p| p.canonicalize());
        let program = program.unwrap_or_default();
        // Next to the folder of our programs, such as `/usr/share` for `/usr/bin`
        let own = program.ancestors().nth(2);
        let own = own.map(|f| f.join("share").join(FOLDER));
        let built = program.ancestors().map(|f| f.join(CHECKOUT));
        let data = byo_kit::types::data_folders();
        let data = data.iter().rev().map(|f| f.join(FOLDER));
        let mut all = data.chain(own).chain(built);
        let folder = all.find(|f| f.join(TABLE).is_file())?;
        let set = Self::read(&folder);
        if set.is_none() {
            tracing::warn!("the icons in {} can't be read", folder.display());
        }
        set
    }

    pub fn read(folder: &Path) -> Option<Self> {
        let table = std::fs::read(folder.join(TABLE)).ok()?;
        let table: BTreeMap<String, BTreeMap<String, String>> =
            serde_json::from_slice(&table).ok()?;
        let is_inside = |path: &str| {
            let mut parts = Path::new(path).components();
            parts.all(|p| matches!(p, Component::Normal(_)))
        };
        let mut files = BTreeMap::new();
        let mut modules = BTreeMap::new();
        for (module, icons) in table {
            if module.contains(['/', '\\']) || IN_MEMORY.contains(&module.as_str()) {
                continue;
            }
            let mut found = Vec::new();
            for (name, file) in icons {
                if !files.contains_key(&file) {
                    let data = Some(&file).filter(|f| is_inside(f));
                    let data = data.and_then(|f| std::fs::read(folder.join(f)).ok());
                    let Some(data) = data.filter(|d| pictures(d).is_some()) else {
                        continue;
                    };
                    files.insert(file.clone(), data);
                }
                found.push((Name::new(&name), file));
            }
            modules.insert(module, found);
        }
        let mut hasher = DefaultHasher::new();
        FORMAT.hash(&mut hasher);
        modules.hash(&mut hasher);
        files.hash(&mut hasher);
        Some(Self {
            version: hasher.finish(),
            modules,
            files,
        })
    }

    /// A file with our pictures. The icons that it doesn't have stay out, as programs also count
    /// them. Nothing if there would be no difference, or if it can't be changed.
    fn change(&self, module: &str, file: &[u8]) -> Option<Vec<u8>> {
        let old = pe::resources(file)?;
        let icons = self.modules.get(module)?.iter().flat_map(|(name, file)| {
            let same = old
                .keys()
                .filter(move |(kind, n, _)| *kind == Name::Number(RT_GROUP_ICON) && n == name);
            same.map(move |(_, _, language)| (name, *language, file))
        });
        // Their pictures have numbers of their own.
        let last = old.keys().filter_map(|key| match key {
            (Name::Number(RT_ICON), Name::Number(number), _) => Some(*number),
            _ => None,
        });
        let mut all: BTreeMap<Key, Data> = old
            .iter()
            .map(|(key, (address, size))| (key.clone(), Data::Old(*address, *size)))
            .collect();
        self.add(&mut all, icons, last.max().unwrap_or(0) + 1)?;
        pe::add(file, &all, self.version, false)
    }

    /// A library with all icons of a module, for the same kind of programs as another one
    fn library(&self, module: &str, like: &[u8]) -> Option<Vec<u8>> {
        let icons = self.modules.get(module)?.iter();
        let mut all = BTreeMap::new();
        self.add(&mut all, icons.map(|(name, file)| (name, 0, file)), 1)?;
        pe::add(&pe::empty(like)?, &all, self.version, true)
    }

    /// Add icons by name, language and file, with pictures that are numbered from `next`.
    fn add<'a>(
        &'a self,
        all: &mut BTreeMap<Key, Data<'a>>,
        icons: impl Iterator<Item = (&'a Name, u32, &'a String)>,
        mut next: u32,
    ) -> Option<()> {
        // Many share a file.
        let mut groups: HashMap<&String, Vec<u8>> = HashMap::new();
        for (name, language, file) in icons {
            if !groups.contains_key(file) {
                let pictures = pictures(self.files.get(file)?)?;
                let mut group: Vec<u8> = vec![0, 0, 1, 0];
                group.extend((pictures.len() as u16).to_le_bytes());
                for (head, data) in pictures {
                    group.extend(head);
                    group.extend(u16::try_from(next).ok()?.to_le_bytes());
                    let key = (Name::Number(RT_ICON), Name::Number(next), language);
                    all.insert(key, Data::New(Cow::Borrowed(data)));
                    next += 1;
                }
                groups.insert(file, group);
            }
            let group = groups.get(file)?.clone();
            let key = (Name::Number(RT_GROUP_ICON), name.clone(), language);
            all.insert(key, Data::New(Cow::Owned(group)));
        }
        (!groups.is_empty()).then_some(())
    }
}

/// The pictures in an `.ico` file: what they are like, in the same bytes as in a resource, and data
fn pictures(file: &[u8]) -> Option<Vec<(&[u8], &[u8])>> {
    if file.get(..4)? != [0, 0, 1, 0] {
        return None;
    }
    let picture = |i: usize| {
        let entry = file.get(6 + 16 * i..22 + 16 * i)?;
        let (size, start) = (u32_at(entry, 8)? as usize, u32_at(entry, 12)? as usize);
        Some((&entry[..12], file.get(start..start + size)?))
    };
    let all: Vec<_> = (0..usize::from(u16_at(file, 4)?))
        .map(picture)
        .collect::<Option<_>>()?;
    (!all.is_empty()).then_some(all)
}

/// Where the server of Wine for a prefix can have its lock
fn servers(prefix: &Path) -> Vec<PathBuf> {
    let Ok(about) = std::fs::metadata(prefix) else {
        return Vec::new();
    };
    let name = format!("server-{:x}-{:x}", about.dev(), about.ino());
    let user = rustix::process::getuid().as_raw();
    let mut folders = vec![
        PathBuf::from(format!("/tmp/.wine-{user}")),
        // Debian and those that are made from it
        PathBuf::from(format!("/run/user/{user}/wine")),
    ];
    // Also Debian, if there is no such folder
    if let Ok(random) = std::fs::read_to_string(prefix.join("wineserver")) {
        let tmp = std::env::var_os("TMPDIR").unwrap_or_else(|| "/tmp".into());
        folders.push(Path::new(&tmp).join(random.trim()));
    }
    folders.into_iter().map(|f| f.join(&name)).collect()
}

/// While there is one, Wine can't start in a prefix. It tries again for some seconds.
struct Quiet {
    _locks: Vec<File>,
}

impl Quiet {
    /// Nothing if Wine runs there
    fn new(servers: &[PathBuf]) -> Option<Self> {
        let mut locks = Vec::new();
        for server in servers {
            let file = OpenOptions::new().write(true).open(server.join("lock"));
            let file = match file {
                Ok(file) => file,
                // It hasn't run since the computer was started.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => return None,
            };
            fcntl_lock(&file, FlockOperation::NonBlockingLockExclusive).ok()?;
            locks.push(file);
        }
        Some(Self { _locks: locks })
    }
}

/// Programs run in a prefix.
pub fn is_busy(prefix: &Path) -> bool {
    Quiet::new(&servers(prefix)).is_none()
}

/// Give programs in a prefix our icons, or, without any, those that they had. False if Wine was
/// started in the meantime, so that something is left to do.
pub fn apply(prefix: &Path, set: Option<&Set>) -> io::Result<bool> {
    let servers = servers(prefix);
    for place in PLACES {
        let folder = prefix.join("drive_c").join(place);
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let end = path.extension().and_then(|e| e.to_str());
            // Some make links to the files of Wine. These have to stay.
            if !matches!(end, Some("dll" | "exe" | "cpl"))
                || !entry.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            let about = entry.metadata()?;
            if let Some(new) = changed(&path, set)?
                && !replace(&path, Some(&about), &new, &servers)?
            {
                return Ok(false);
            }
        }
        let Some(set) = set.filter(|_| SYSTEM.contains(&place)) else {
            continue;
        };
        for module in LIBRARIES {
            let path = folder.join(module);
            if path.symlink_metadata().is_ok() {
                continue;
            }
            // Any library that is always there
            let Ok(like) = std::fs::read(folder.join("shell32.dll")) else {
                break;
            };
            if let Some(new) = set.library(module, &like)
                && !replace(&path, None, &new, &servers)?
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// What should be in a file, if that is something else. It is empty if there should be none.
fn changed(path: &Path, set: Option<&Set>) -> io::Result<Option<Vec<u8>>> {
    let module = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let set = set.filter(|s| s.modules.contains_key(module));
    let has = pe::version(path);
    if has == set.map(|s| s.version) {
        return Ok(None);
    }
    let file = std::fs::read(path)?;
    // Some install those of Windows, which are loaded themselves.
    if !pe::is_builtin(&file) {
        return Ok(None);
    }
    let original = match has {
        Some(_) => match pe::restore(&file) {
            Some(original) => original,
            None => return Ok(None),
        },
        None => file,
    };
    let new = set.and_then(|set| match original.is_empty() {
        true => {
            let like = std::fs::read(path.with_file_name("shell32.dll")).ok()?;
            set.library(module, &like)
        }
        false => set.change(module, &original),
    });
    // If ours don't fit, it should at least have no older ones.
    Ok(new.or_else(|| has.map(|_| original)))
}

/// Put another file in the place of one, or take it away. One finds either the old or the new one,
/// also after a crash. False if Wine was started, or has changed the file.
fn replace(
    path: &Path,
    old: Option<&Metadata>,
    new: &[u8],
    servers: &[PathBuf],
) -> io::Result<bool> {
    let part = path.with_extension("byo-new");
    let write = || -> io::Result<()> {
        let mut file = File::create(&part)?;
        file.write_all(new)?;
        if let Some(old) = old {
            file.set_permissions(old.permissions())?;
            file.set_modified(old.modified()?)?;
        }
        file.sync_all()
    };
    let put = || -> io::Result<bool> {
        let is_gone = new.is_empty();
        if !is_gone {
            write()?;
        }
        let Some(_quiet) = Quiet::new(servers) else {
            return Ok(false);
        };
        let now = path.symlink_metadata().ok();
        let state = |about: &Metadata| (about.ino(), about.len(), about.modified().ok());
        if now.as_ref().map(state) != old.map(state) {
            return Ok(false);
        }
        match is_gone {
            true => std::fs::remove_file(path)?,
            false => std::fs::rename(&part, path)?,
        }
        Ok(true)
    };
    let result = put();
    if !matches!(result, Ok(true)) {
        let _ = std::fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pe::tests::{content, library};

    const WIDE: u16 = 0x20b;
    const NARROW: u16 = 0x10b;

    /// An `.ico` with pictures of 16 and 256 pixels, which are only a few bytes here
    fn ico(name: &str) -> Vec<u8> {
        let pictures = [format!("{name} small"), format!("{name} large")];
        let mut out = vec![0, 0, 1, 0, 2, 0];
        let mut start = 6 + 2 * 16;
        for (size, data) in [16, 0].into_iter().zip(&pictures) {
            out.extend([size, size, 0, 0, 1, 0, 32, 0]);
            out.extend((data.len() as u32).to_le_bytes());
            out.extend((start as u32).to_le_bytes());
            start += data.len();
        }
        out.extend(pictures.concat().into_bytes());
        out
    }

    fn icon(name: &str, language: u32) -> Key {
        (Name::Number(RT_GROUP_ICON), Name::new(name), language)
    }

    /// What is in the last picture of an icon, found as Wine does it
    fn picture(file: &[u8], name: &str, language: u32) -> Option<String> {
        let group = content(file, &icon(name, language))?;
        let count = usize::from(u16_at(group, 4)?);
        let last = group.get(6 + 14 * (count - 1)..)?;
        let number = u16_at(last, 12)?.into();
        let data = content(
            file,
            &(Name::Number(RT_ICON), Name::Number(number), language),
        )?;
        assert_eq!(u32_at(last, 8)? as usize, data.len());
        Some(String::from_utf8_lossy(data).into_owned())
    }

    fn shell(magic: u16) -> Vec<u8> {
        let group: Vec<u8> = [
            0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0, 3, 0, 0, 0, 5, 0,
        ]
        .into();
        library(
            magic,
            &[
                ((Name::Number(RT_ICON), Name::Number(5), 1033), b"old"),
                (icon("4", 1033), &group),
                (icon("5", 1033), &group),
                (icon("6", 1033), &group),
            ],
        )
    }

    fn icons(folder: &Path, folder_name: &str) -> Set {
        std::fs::create_dir_all(folder.join("shell32.dll")).unwrap();
        std::fs::write(folder.join("shell32.dll/4.ico"), ico(folder_name)).unwrap();
        std::fs::write(folder.join("shell32.dll/6.ico"), ico("drive")).unwrap();
        std::fs::write(folder.join("bad.ico"), b"nothing").unwrap();
        let table = r#"{
            "shell32.dll": {"4": "shell32.dll/4.ico", "5": "shell32.dll/4.ico",
                            "6": "shell32.dll/6.ico", "7": "bad.ico", "8": "../outside.ico",
                            "900": "shell32.dll/6.ico"},
            "user32.dll": {"1": "shell32.dll/6.ico"},
            "pifmgr.dll": {"1": "shell32.dll/6.ico", "2": "shell32.dll/6.ico"}
        }"#;
        std::fs::write(folder.join(TABLE), table).unwrap();
        Set::read(folder).unwrap()
    }

    #[test]
    fn prefixes_change_and_change_back() {
        let root = std::env::temp_dir().join(format!("byo-wine-icons-{}", std::process::id()));
        let prefix = root.join("prefix");
        let system = SYSTEM.map(|s| prefix.join("drive_c").join(s));
        let mut before = BTreeMap::new();
        for (folder, magic) in system.iter().zip([WIDE, NARROW]) {
            std::fs::create_dir_all(folder).unwrap();
            let mut native = shell(magic);
            native[0x40] = b'w';
            for (name, file) in [
                ("shell32.dll", shell(magic)),
                ("user32.dll", shell(magic)),
                ("moricons.dll", native),
            ] {
                std::fs::write(folder.join(name), &file).unwrap();
                before.insert(folder.join(name), file);
            }
        }
        std::os::unix::fs::symlink("shell32.dll", system[0].join("notepad.exe")).unwrap();
        let all = || {
            let files = system.iter().flat_map(|f| std::fs::read_dir(f).unwrap());
            let files = files.map(|e| e.unwrap()).filter(|e| {
                let kind = e.file_type().unwrap();
                kind.is_file()
            });
            files
                .map(|e| (e.path(), std::fs::read(e.path()).unwrap()))
                .collect::<BTreeMap<_, _>>()
        };
        let date = |file: &Path| file.metadata().unwrap().modified().unwrap();
        let old_date = date(&system[0].join("shell32.dll"));

        let set = icons(&root.join("first"), "folder");
        assert!(!is_busy(&prefix));
        assert!(apply(&prefix, Some(&set)).unwrap());
        for folder in &system {
            let file = std::fs::read(folder.join("shell32.dll")).unwrap();
            assert_eq!(picture(&file, "4", 1033).unwrap(), "folder large");
            assert_eq!(picture(&file, "5", 1033).unwrap(), "folder large");
            assert_eq!(picture(&file, "6", 1033).unwrap(), "drive large");
            assert_eq!(picture(&file, "900", 1033), None, "it wasn't there");
            let old = (Name::Number(RT_ICON), Name::Number(5), 1033);
            assert_eq!(content(&file, &old), Some(&b"old"[..]));
            let file = std::fs::read(folder.join("pifmgr.dll")).unwrap();
            assert_eq!(picture(&file, "2", 0).unwrap(), "drive large");
        }
        assert_eq!(date(&system[0].join("shell32.dll")), old_date);
        let after = all();
        for (path, file) in &before {
            let is_changed = path.ends_with("shell32.dll");
            assert_eq!(after[path] != *file, is_changed, "{}", path.display());
        }

        // Nothing is written again if it is the same, but newer icons are.
        let number = |file: &str| system[0].join(file).metadata().unwrap().ino();
        let old_number = number("shell32.dll");
        assert!(apply(&prefix, Some(&set)).unwrap());
        assert_eq!(number("shell32.dll"), old_number);
        let newer = icons(&root.join("second"), "newer");
        assert!(apply(&prefix, Some(&newer)).unwrap());
        let file = std::fs::read(system[0].join("shell32.dll")).unwrap();
        assert_eq!(picture(&file, "4", 1033).unwrap(), "newer large");
        assert_eq!(pe::restore(&file).as_ref(), Some(&shell(WIDE)));

        // Wine has put its own there, as it does when it is updated.
        std::fs::write(system[0].join("shell32.dll"), shell(WIDE)).unwrap();
        assert!(apply(&prefix, Some(&newer)).unwrap());
        assert_ne!(all()[&system[0].join("shell32.dll")], shell(WIDE));

        assert!(apply(&prefix, None).unwrap());
        assert_eq!(all(), before);
        let link = std::fs::read_link(system[0].join("notepad.exe")).unwrap();
        assert_eq!(link, Path::new("shell32.dll"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn files_that_change_meanwhile_stay() {
        let root = std::env::temp_dir().join(format!("byo-wine-replace-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("a.dll");
        std::fs::write(&path, "old").unwrap();
        let about = path.metadata().unwrap();
        std::fs::write(&path, "from Wine").unwrap();
        assert!(!replace(&path, Some(&about), b"ours", &[]).unwrap());
        assert!(!replace(&path, None, b"ours", &[]).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"from Wine");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn broken_icons() {
        assert_eq!(pictures(&ico("a")).unwrap().len(), 2);
        assert!(pictures(b"").is_none());
        assert!(pictures(&[0, 0, 1, 0, 0, 0]).is_none(), "it is empty");
        let whole = ico("a");
        assert!(pictures(&whole[..whole.len() - 1]).is_none());
    }

    /// Only where Wine is installed
    #[test]
    fn libraries_of_wine() {
        let folder = Path::new("/usr/lib/x86_64-linux-gnu/wine/x86_64-windows");
        let root = std::env::temp_dir().join(format!("byo-wine-real-{}", std::process::id()));
        let set = icons(&root, "folder");
        std::fs::remove_dir_all(root).unwrap();
        let Ok(file) = std::fs::read(folder.join("shell32.dll")) else {
            return;
        };
        let new = set.change("shell32.dll", &file).unwrap();
        let (old, all) = (pe::resources(&file).unwrap(), pe::resources(&new).unwrap());
        let changed: Vec<_> = old.iter().filter(|(k, v)| all[*k] != **v).collect();
        assert!(changed.len() >= 3);
        let is_icon = |key: &Key| key.0 == Name::Number(RT_GROUP_ICON);
        assert!(changed.iter().all(|(key, _)| is_icon(key)));
        assert_eq!(all.len(), old.len() + 4, "two pictures of two files");
        assert!(pe::restore(&new).unwrap() == file);
    }
}
