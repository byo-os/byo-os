//! Folders that mean the same to all programs.

#[cfg(not(target_os = "wasi"))]
use std::fs::Permissions;
use std::fs::{self, DirBuilder};
use std::io;
use std::ops::Deref;
#[cfg(not(target_os = "wasi"))]
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(not(target_os = "wasi"))]
use rustix::io::Errno;
#[cfg(not(target_os = "wasi"))]
use rustix::process::{Pid, getuid, test_kill_process};

/// The path of a socket has to be shorter than 104 bytes on a Mac. The names of folders and sockets in it come after this.
const LONGEST: usize = 60;
/// The names in a temporary folder can be longer.
const LONGEST_TEMPORARY: usize = 52;

pub fn home() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home.filter(|h| h.is_absolute())
        .unwrap_or_else(|| "/".into())
}

/// Folders of the user with a meaning, as in `user-dirs.dirs`, and what they are for: the `role` of
/// [`crate::types::folder_for`]
pub fn special() -> Vec<(PathBuf, &'static str)> {
    const ALL: [(&str, &str, &str); 7] = [
        ("DESKTOP", "Desktop", "desktop"),
        ("DOCUMENTS", "Documents", "documents"),
        ("DOWNLOAD", "Downloads", "downloads"),
        ("PICTURES", "Pictures", "pictures"),
        ("MUSIC", "Music", "music"),
        ("VIDEOS", "Videos", "videos"),
        ("PUBLICSHARE", "Public", "public"),
    ];
    let home = home();
    let config = config();
    let names = fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let folders = ALL.map(|(key, default, role)| {
        let start = format!("XDG_{key}_DIR=\"");
        let set = names.lines().find_map(|l| l.trim().strip_prefix(&start));
        let set = set.and_then(|l| l.strip_suffix('"'));
        let path = match set.map(|s| (s, s.strip_prefix("$HOME/"))) {
            Some((_, Some(inside))) => home.join(inside),
            Some((path, _)) if path.starts_with('/') => path.into(),
            _ => home.join(default),
        };
        (path, role)
    });
    // Those that people don't want are set to the home folder.
    folders.into_iter().filter(|(p, _)| *p != home).collect()
}

/// The folder in a variable, or else one at home. A path that isn't a whole one doesn't count.
fn of_user(variable: &str, usual: &str) -> PathBuf {
    let set = std::env::var_os(variable).map(PathBuf::from);
    let set = set.filter(|p| p.is_absolute());
    set.unwrap_or_else(|| home().join(usual))
}

/// Where settings of programs are. Ours are in `byo-os`, also in the next three.
pub fn config() -> PathBuf {
    of_user("XDG_CONFIG_HOME", ".config")
}

/// Where programs keep what has to stay
pub fn data() -> PathBuf {
    of_user("XDG_DATA_HOME", ".local/share")
}

/// What they remember, but nobody would miss on another computer
pub fn state() -> PathBuf {
    of_user("XDG_STATE_HOME", ".local/state")
}

/// Where they have what can be made or fetched again
pub fn cache() -> PathBuf {
    of_user("XDG_CACHE_HOME", ".cache")
}

// Each WASIX process gets a private sandbox. Its filesystem has no Unix
// users or permission bits, and goes away with the sandbox.
#[cfg(target_os = "wasi")]
pub fn make_private(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)
}

#[cfg(target_os = "wasi")]
pub fn keep_private(folder: &Path) -> io::Result<()> {
    make_private(folder)?;
    if !fs::symlink_metadata(folder)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(())
}

#[cfg(target_os = "wasi")]
pub fn runtime(name: &str) -> io::Result<PathBuf> {
    let folder = place_of_temporary().join(name);
    keep_private(&folder)?;
    Ok(folder)
}

#[cfg(target_os = "wasi")]
fn tidy_in(_: &Path, _: &str) {}

/// Make a folder that only this person can look into, if it isn't there yet.
#[cfg(not(target_os = "wasi"))]
pub fn make_private(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

/// The same, and nobody else can look into one that is there already. A link isn't followed for that, as whoever made it
/// may share the folder that it leads to.
#[cfg(not(target_os = "wasi"))]
pub fn keep_private(folder: &Path) -> io::Result<()> {
    make_private(folder)?;
    let old = fs::symlink_metadata(folder)?;
    let mode = old.permissions().mode();
    match old.is_dir() && mode & 0o077 != 0 {
        true => fs::set_permissions(folder, Permissions::from_mode(mode & 0o700)),
        false => Ok(()),
    }
}

/// The folder for what is only there as long as someone is logged in, if the system has one
fn of_session() -> Option<PathBuf> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let is_fine = |f: &PathBuf| f.is_absolute() && f.as_os_str().len() <= LONGEST && f.is_dir();
    folder.filter(is_fine)
}

/// A folder for sockets and so on, which stays the same as long as someone is logged in. Nobody else can look into it, and its path is
/// short enough for that.
#[cfg(not(target_os = "wasi"))]
pub fn runtime(name: &str) -> io::Result<PathBuf> {
    let user = getuid().as_raw();
    let folder = match of_session() {
        Some(folder) => folder.join(name),
        None => PathBuf::from(format!("/tmp/{name}-{user}")),
    };
    claim(&folder, user)?;
    Ok(folder)
}

/// Make it, and see that it is really ours: anyone can make things in `/tmp`.
#[cfg(not(target_os = "wasi"))]
fn claim(folder: &Path, user: u32) -> io::Result<()> {
    keep_private(folder)?;
    let found = fs::symlink_metadata(folder)?;
    match found.is_dir() && found.uid() == user && found.mode() & 0o077 == 0 {
        true => Ok(()),
        false => Err(io::Error::other(format!(
            "{} belongs to someone else",
            folder.display()
        ))),
    }
}

/// A folder that is removed with all that is in it when this is dropped
#[derive(Debug)]
pub struct Temporary(PathBuf);

impl Deref for Temporary {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Temporary {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0)
            && e.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!("can't remove {}: {e}", self.0.display());
        }
    }
}

fn place_of_temporary() -> PathBuf {
    let all = of_session().into_iter().chain([std::env::temp_dir()]);
    let is_short = |f: &PathBuf| f.as_os_str().len() <= LONGEST_TEMPORARY;
    all.into_iter().find(is_short).unwrap_or("/tmp".into())
}

/// A new folder that nobody else can look into, each time another one. Those with this name of processes that have crashed are
/// removed.
pub fn temporary(name: &str) -> io::Result<Temporary> {
    let place = place_of_temporary();
    tidy_in(&place, name);
    temporary_in(&place, name)
}

fn temporary_in(place: &Path, name: &str) -> io::Result<Temporary> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // There can be something: a folder of a process with our number that has crashed, or one that someone else has put there.
    for _ in 0..100 {
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = place.join(format!("{name}-{}-{next}", std::process::id()));
        #[cfg(not(target_os = "wasi"))]
        let made = DirBuilder::new().mode(0o700).create(&path);
        #[cfg(target_os = "wasi")]
        let made = DirBuilder::new().create(&path);
        match made {
            Ok(()) => return Ok(Temporary(path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Remove what processes that have crashed left of [`temporary`]. It is done with each new one, too, so this is only for the start of
/// programs that may not need one for long.
pub fn tidy(name: &str) {
    tidy_in(&place_of_temporary(), name);
}

#[cfg(not(target_os = "wasi"))]
fn tidy_in(place: &Path, name: &str) {
    for entry in fs::read_dir(place).into_iter().flatten().flatten() {
        let file = entry.file_name();
        let maker = file.to_str().and_then(|f| maker(f, name));
        let Some(maker) = maker.and_then(Pid::from_raw) else {
            continue;
        };
        let is_ours = || {
            let found = entry.metadata();
            found.is_ok_and(|m| m.is_dir() && m.uid() == getuid().as_raw())
        };
        if test_kill_process(maker) == Err(Errno::SRCH) && is_ours() {
            drop(Temporary(entry.path()));
        }
    }
}

/// The process that has made a temporary folder with this name
#[cfg(not(target_os = "wasi"))]
fn maker(file: &str, name: &str) -> Option<i32> {
    let rest = file.strip_prefix(name)?.strip_prefix('-')?;
    let (process, number) = rest.split_once('-')?;
    number.parse::<u32>().ok()?;
    process.parse().ok().filter(|p| *p > 0)
}

/// Where what was deleted at home is.
pub fn trash_folder() -> PathBuf {
    if cfg!(target_os = "macos") {
        return home().join(".Trash");
    }
    data().join("Trash")
}

/// Its files, of which the names can be different from before.
pub fn trash_files() -> PathBuf {
    match cfg!(target_os = "macos") {
        true => trash_folder(),
        false => trash_folder().join("files"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_else_can_look_into_them() {
        let all = std::env::temp_dir().join(format!("byo-kit-folders-{}", std::process::id()));
        let _ = fs::remove_dir_all(&all);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        keep_private(&all.join("new/own")).unwrap();
        assert_eq!(mode(&all.join("new/own")), 0o700);
        let old = all.join("old");
        fs::create_dir(&old).unwrap();
        fs::set_permissions(&old, Permissions::from_mode(0o755)).unwrap();
        let link = all.join("link");
        std::os::unix::fs::symlink("old", &link).unwrap();
        keep_private(&link).unwrap();
        make_private(&old).unwrap();
        assert_eq!(mode(&old), 0o755);
        keep_private(&old).unwrap();
        assert_eq!(mode(&old), 0o700);
        fs::remove_dir_all(all).unwrap();
    }

    #[test]
    fn folders_of_others_are_not_used() {
        let user = getuid().as_raw();
        let base = std::env::temp_dir().join(format!("byo-kit-claim-{}", std::process::id()));
        claim(&base, user).unwrap();
        claim(&base, user).unwrap();
        assert!(claim(&base, user + 1).is_err());
        let link = base.join("link");
        std::os::unix::fs::symlink(&base, &link).unwrap();
        assert!(claim(&link, user).is_err());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn what_is_only_there_for_a_while() {
        let base = std::env::temp_dir().join(format!("byo-kit-while-{}", std::process::id()));
        make_private(&base).unwrap();
        let one = temporary_in(&base, "x").unwrap();
        let other = temporary_in(&base, "x").unwrap();
        assert_ne!(&*one, &*other);
        assert_eq!(fs::metadata(&*one).unwrap().mode() & 0o777, 0o700);
        fs::write(one.join("a"), "a").unwrap();
        let path = one.to_path_buf();
        drop(one);
        assert!(!path.exists());

        // No process has such a number.
        let old = base.join(format!("x-{}-0", i32::MAX));
        let others = [base.join("x-y-0"), base.join(format!("y-{}-0", i32::MAX))];
        fs::create_dir(&old).unwrap();
        others.iter().for_each(|o| fs::create_dir(o).unwrap());
        tidy_in(&base, "x");
        assert!(!old.exists() && other.exists());
        assert!(others.iter().all(|o| o.exists()));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn who_made_them() {
        assert_eq!(maker("byo-x-12-3", "byo-x"), Some(12));
        for file in [
            "byo-x",
            "byo-x-12",
            "byo-x-y-12-3",
            "byo-x--1-3",
            "byo-x-12-",
        ] {
            assert_eq!(maker(file, "byo-x"), None, "{file}");
        }
    }
}
