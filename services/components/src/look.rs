//! Whether something in the list is there, who has installed it, and whether it can go.

use std::io;
use std::path::{Path, PathBuf};

use byo_kit::component::Package;
use byo_kit::component::list::{self, Entry};
use byo_kit::localized::Domain;
use byo_kit::{tr, trn};

use crate::managers::{self, Programs};

/// Who has installed something
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum By {
    /// It isn't there.
    Nobody,
    /// It is in our folder. The current version may be missing there.
    Download {
        is_old: bool,
    },
    Package(&'static Package),
    /// It came with the system, in one of the folders for everyone.
    System,
    /// Someone has built it, or we don't know their package manager.
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct There {
    pub entry: &'static Entry,
    pub by: By,
    pub version: String,
    pub bytes: u64,
    /// Whether it may be possible to remove it. Who else needs it is only asked when someone wants that, as it can take a while.
    pub is_removable: bool,
}

/// The files of a download that are there. `folder` is that of all downloads.
fn files_of(entry: &Entry, folder: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for file in entry.files {
        let Some(start) = file.strip_suffix('*') else {
            all.push(folder.join(file));
            continue;
        };
        let (inside, start) = start.rsplit_once('/').unwrap_or(("", start));
        let found = folder.join(inside).read_dir().into_iter().flatten();
        let found = found.flatten().filter(|e| {
            let name = e.file_name();
            name.to_str().is_some_and(|n| n.starts_with(start))
        });
        all.extend(found.map(|e| e.path()));
    }
    all.retain(|p| p.symlink_metadata().is_ok());
    all.sort();
    all
}

/// `2026.52.0` from `ladybird-2026.52.0`
fn version_in(path: &str) -> &str {
    match path.rsplit_once('-') {
        Some((_, end)) if end.starts_with(|c: char| c.is_ascii_digit()) => end,
        _ => "",
    }
}

/// `folder` is that of the user, and `shared` are those for everyone. `path` says where a program or library of it is, if there is
/// one.
pub fn look(
    entry: &'static Entry,
    folder: &Path,
    shared: &[PathBuf],
    path: impl Fn(&Entry) -> Option<PathBuf>,
    on: &dyn Programs,
) -> There {
    let mut there = There {
        entry,
        by: By::Nobody,
        version: String::new(),
        bytes: 0,
        is_removable: false,
    };
    let is_downloaded = entry.is_downloaded(folder);
    let files = files_of(entry, folder);
    if is_downloaded || !files.is_empty() {
        there.by = By::Download {
            is_old: !is_downloaded,
        };
        if is_downloaded {
            version_in(entry.there).clone_into(&mut there.version);
        }
        there.bytes = files.iter().map(|f| managers::size_of(f)).sum();
        there.is_removable = !files.is_empty();
    } else if let Some(shared) = shared.iter().find(|f| entry.is_downloaded(f)) {
        there.by = By::System;
        version_in(entry.there).clone_into(&mut there.version);
        let files = files_of(entry, shared);
        there.bytes = files.iter().map(|f| managers::size_of(f)).sum();
    } else if path(entry).is_some() {
        let mut packages = entry.component.packages.iter();
        let found = packages.find_map(|p| Some((p, managers::installed(p, on)?)));
        match found {
            Some((package, installed)) => {
                there.by = By::Package(package);
                there.version = installed.version;
                there.bytes = installed.bytes;
                there.is_removable = !entry.is_kept && managers::removal(package, on).is_some();
            }
            None => there.by = By::Other,
        }
    }
    there
}

/// All that make sense here
pub fn look_at_all(on: &dyn Programs) -> Vec<There> {
    let folder = list::own_folder();
    let shared = list::shared_folders();
    let all = list::all().iter();
    all.filter(|e| e.is_for(std::env::consts::OS))
        .map(|e| look(e, &folder, &shared, Entry::path, on))
        .collect()
}

/// Others in the list that are in the same package
pub fn also_in(entry: &Entry, package: &Package) -> Vec<&'static str> {
    let others = list::all().iter().filter(|e| e.id != entry.id);
    let same = others.filter(|e| e.component.packages.contains(package));
    same.map(|e| e.component.name).collect()
}

/// Whether something may be removed now: the package that it is in, or nothing for a download. Otherwise, it says why not.
pub fn may_remove(there: &There, on: &dyn Programs) -> Result<Option<&'static Package>, String> {
    if there.entry.is_kept {
        return Err(tr!("It’s part of your system.").to_owned());
    }
    let package = match there.by {
        By::Nobody => return Err(tr!("It isn’t installed.").to_owned()),
        By::System => return Err(tr!("It’s part of your system.").to_owned()),
        By::Other => {
            return Err(tr!("It wasn’t installed by a known package manager.").to_owned());
        }
        By::Download { .. } => return Ok(None),
        By::Package(package) => package,
    };
    let needed_by = managers::needed_by(package, on)?;
    if !needed_by.is_empty() {
        return Err(tr!(
            "Other software requires it: {name}.",
            name = names(&needed_by)
        ));
    }
    if managers::removal(package, on).is_none() {
        let command = managers::typed(package);
        return Err(tr!("Run this command in a terminal: {command}", command));
    }
    Ok(Some(package))
}

/// `a, b and c`, or `a, b, c and 4 more`
pub fn names(all: &[impl AsRef<str>]) -> String {
    const MOST: usize = 3;
    let mut shown: Vec<String> = all.iter().map(|n| n.as_ref().to_owned()).collect();
    if shown.len() > MOST + 1 {
        let more = shown.len() - MOST;
        shown.truncate(MOST);
        shown.push(trn!("{count} more", "{count} more", more));
    }
    byo_kit::formats::list(&shown)
}

/// The same for apps, by their names in English
pub fn apps(all: &[&'static str]) -> String {
    let all: Vec<&str> = all.iter().map(|name| Domain("apps").of(name)).collect();
    names(&all)
}

/// Remove what was downloaded. Everything in `files` is in our folder, which reading the list has checked.
pub fn remove_files(entry: &Entry, folder: &Path) -> io::Result<()> {
    for path in files_of(entry, folder) {
        // A link goes, and not what it is to.
        match path.symlink_metadata()?.is_dir() {
            true => std::fs::remove_dir_all(&path)?,
            false => std::fs::remove_file(&path)?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managers::tests::Invented;

    fn folder(name: &str) -> PathBuf {
        let folder = format!("byo-components-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn downloads() {
        let folder = folder("downloads");
        let ladybird = list::find("ladybird").unwrap();
        let nobody = Invented::default();
        let everyone = [folder.join("everyone")];
        let look = || look(ladybird, &folder, &everyone, |_| None, &nobody);
        assert_eq!(look().by, By::Nobody);
        let old = folder.join("ladybird-2025.1.0");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("hub"), [0; 50]).unwrap();
        std::fs::write(folder.join("other"), [0; 9]).unwrap();
        let there = look();
        assert_eq!(there.by, By::Download { is_old: true });
        assert!(there.is_removable && there.version.is_empty());
        std::fs::create_dir_all(folder.join(ladybird.there)).unwrap();
        let there = look();
        assert_eq!(there.by, By::Download { is_old: false });
        assert_eq!(there.bytes, 50);
        assert!(ladybird.there.ends_with(&there.version) && !there.version.is_empty());
        assert_eq!(may_remove(&there, &nobody), Ok(None));

        // That of the system counts if there is none of the user, and isn't ours to remove.
        remove_files(ladybird, &folder).unwrap();
        std::fs::create_dir_all(everyone[0].join(ladybird.there)).unwrap();
        let there = look();
        assert!(there.by == By::System && !there.is_removable);
        assert!(may_remove(&there, &nobody).is_err());
        std::fs::remove_dir_all(&everyone[0]).unwrap();

        // What isn't ours stays, also if it is behind a link.
        let link = folder.join("ladybird-link");
        let outside = folder.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("mine"), "a").unwrap();
        std::os::unix::fs::symlink(&outside, link).unwrap();
        remove_files(ladybird, &folder).unwrap();
        assert_eq!(look().by, By::Nobody);
        assert!(folder.join("other").exists() && outside.join("mine").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_dictionary_is_several_files() {
        let folder = folder("dictionary");
        let german = list::find("spelling-de-DE").unwrap();
        for file in ["de_DE.dic", "de_DE.aff", "fr.dic", "licenses/de_DE/README"] {
            let path = folder.join("dictionaries").join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "a").unwrap();
        }
        assert!(german.is_downloaded(&folder));
        remove_files(german, &folder).unwrap();
        let left = |name: &str| folder.join("dictionaries").join(name).exists();
        assert!(left("fr.dic") && !left("de_DE.dic") && !left("de_DE.aff"));
        assert!(left("licenses") && !left("licenses/de_DE"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    const DPKG: &str =
        "dpkg-query -W --showformat=${db:Status-Status}\\t${Version}\\t${Installed-Size}\\n ";

    #[test]
    fn packages() {
        let nowhere = Path::new("/nonexistent");
        let podman = list::find("podman").unwrap();
        let query = format!("{DPKG}podman");
        let programs = ["dpkg-query", "dpkg", "apt-get", "pkexec"];
        let says = [
            (query.as_str(), true, "installed\t5.4.2+ds1\t1000\n"),
            ("apt-get -s remove podman", true, "Remv podman [5.4.2]\n"),
        ];
        let on = Invented::new(&programs, &says);
        let somewhere = |_: &Entry| Some(PathBuf::from("/usr/bin/podman"));
        let there = look(podman, nowhere, &[], somewhere, &on);
        assert!(matches!(there.by, By::Package(p) if p.name == "podman"));
        assert_eq!((there.version.as_str(), there.bytes), ("5.4.2", 1024000));
        assert!(there.is_removable);
        assert_eq!(may_remove(&there, &on).unwrap().unwrap().name, "podman");

        // Something else needs it.
        let says = [
            says[0],
            (
                "apt-get -s remove podman",
                true,
                "Remv toolbox [1]\nRemv podman [5]\n",
            ),
        ];
        let on = Invented::new(&programs, &says);
        let why = may_remove(&there, &on).unwrap_err();
        assert_eq!(why, "Other software requires it: toolbox.");
        // Nothing here can ask for a password.
        let says = [("apt-get -s remove podman", true, "Remv podman [5.4.2]\n")];
        let on = Invented::new(&["apt-get"], &says);
        let why = may_remove(&there, &on).unwrap_err();
        assert!(why.ends_with("sudo apt remove podman"), "{why}");

        let on = Invented::default();
        let there = look(podman, nowhere, &[], somewhere, &on);
        assert!(there.by == By::Other && !there.is_removable);
        assert!(may_remove(&there, &on).is_err());
        assert_eq!(look(podman, nowhere, &[], |_| None, &on).by, By::Nobody);
    }

    #[test]
    fn what_stays() {
        let udisks = There {
            entry: list::find("udisks").unwrap(),
            by: By::Download { is_old: false },
            version: String::new(),
            bytes: 0,
            is_removable: false,
        };
        assert!(may_remove(&udisks, &Invented::default()).is_err());
    }

    #[test]
    fn several_in_one_package() {
        let qemu = list::find("qemu").unwrap();
        let brew = qemu.component.packages.iter().find(|p| p.name == "qemu");
        assert_eq!(also_in(qemu, brew.unwrap()), ["QEMU Disk Tools"]);
        assert_eq!(names(&["a", "b", "c", "d", "e"]), "a, b, c and 2 more");
        assert_eq!(names(&["a", "b", "c", "d"]), "a, b, c and d");
        assert_eq!(names(&["a"]), "a");
    }
}
