//! Folders that mean the same to all programs.

#[cfg(unix)]
use std::fs::Permissions;
use std::fs::{self, DirBuilder};
use std::io;
use std::ops::Deref;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(unix)]
use rustix::process::getuid;

#[cfg(any(unix, windows))]
use crate::programs::is_there;
use crate::tr_later;

/// The path of a socket has to be shorter than 104 bytes on a Mac. The names of folders and sockets in it come after this.
const LONGEST: usize = 60;
/// The names in a temporary folder can be longer.
const LONGEST_TEMPORARY: usize = 52;

pub fn home() -> PathBuf {
    let home = match cfg!(windows) {
        // The profile
        true => std::env::home_dir(),
        false => std::env::var_os("HOME").map(PathBuf::from),
    };
    home.filter(|h| h.is_absolute()).unwrap_or_else(root)
}

/// Where paths begin. On Windows, each drive has a beginning of its own, and this is the one of the system.
pub fn root() -> PathBuf {
    let drive = std::env::var_os("SystemDrive").filter(|_| cfg!(windows));
    let Some(mut drive) = drive else {
        return "/".into();
    };
    drive.push("\\");
    drive.into()
}

/// The drives that there is something in, such as `C:\`
#[cfg(windows)]
pub fn drives() -> Vec<PathBuf> {
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows::core::HSTRING;

    const NONE: u32 = 1;
    const REMOTE: u32 = 4;
    // SAFETY: It only gives a number.
    let there = unsafe { GetLogicalDrives() };
    let letters = ('A'..='Z').enumerate().filter(|(i, _)| there >> i & 1 != 0);
    let is_ready = |path: &String| {
        // SAFETY: The text is there until it is done.
        match unsafe { GetDriveTypeW(&HSTRING::from(path)) } {
            NONE => false,
            // Looking for one that is away can take long.
            REMOTE => true,
            _ => Path::new(path).is_dir(),
        }
    };
    let paths = letters.map(|(_, letter)| format!("{letter}:\\"));
    paths.filter(is_ready).map(PathBuf::from).collect()
}

/// Where Windows has a folder with a meaning, as people can move them, such as into OneDrive
#[cfg(windows)]
fn known(role: &str) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;

    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
        FOLDERID_Pictures, FOLDERID_Public, FOLDERID_Videos, KNOWN_FOLDER_FLAG,
        SHGetKnownFolderPath,
    };

    let id = match role {
        "desktop" => FOLDERID_Desktop,
        "documents" => FOLDERID_Documents,
        "downloads" => FOLDERID_Downloads,
        "pictures" => FOLDERID_Pictures,
        "music" => FOLDERID_Music,
        "videos" => FOLDERID_Videos,
        "public" => FOLDERID_Public,
        _ => return None,
    };
    // SAFETY: The text that it gives is ours, ends with 0, and is freed after it was copied.
    let path = unsafe {
        let text = SHGetKnownFolderPath(&id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let path = std::ffi::OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        path
    };
    Some(path.into())
}

/// Elsewhere, only `user-dirs.dirs` says that.
#[cfg(not(windows))]
fn known(_: &str) -> Option<PathBuf> {
    None
}

/// Folders of the user with a meaning, as in `user-dirs.dirs`, and what they are for: the `role` of
/// [`crate::types::folder_for`]
pub fn special() -> Vec<(PathBuf, &'static str)> {
    const ALL: [(&str, &str, &str); 7] = [
        ("DESKTOP", tr_later!("Desktop"), "desktop"),
        ("DOCUMENTS", tr_later!("Documents"), "documents"),
        ("DOWNLOAD", tr_later!("Downloads"), "downloads"),
        ("PICTURES", tr_later!("Pictures"), "pictures"),
        ("MUSIC", tr_later!("Music"), "music"),
        ("VIDEOS", tr_later!("Videos"), "videos"),
        // Translators: The name of the folder for files that others may see
        ("PUBLICSHARE", tr_later!("Public"), "public"),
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
            _ => known(role).unwrap_or_else(|| home.join(default)),
        };
        (path, role)
    });
    // Those that people don't want are set to the home folder.
    folders.into_iter().filter(|(p, _)| *p != home).collect()
}

/// The folder in a variable, if it is a whole path
fn set_in(variable: &str) -> Option<PathBuf> {
    let set = std::env::var_os(variable).map(PathBuf::from);
    set.filter(|p| p.is_absolute())
}

/// The folder in a variable, or else one at home. Windows says where its own are, and has only two of them, so ours that others
/// don't have are in a folder of ours there.
fn of_user(variable: &str, usual: &str, (place, inside): (&str, &str)) -> PathBuf {
    let of_windows = || {
        let place = set_in(place).filter(|_| cfg!(windows))?;
        Some(place.join(inside))
    };
    set_in(variable)
        .or_else(of_windows)
        .unwrap_or_else(|| home().join(usual))
}

/// Folders for all people of a computer, from a variable. Windows has no `usual` ones that only administrators can write to.
pub fn shared(variable: &str, usual: &str) -> Vec<PathBuf> {
    let set = std::env::var(variable).ok().filter(|v| !v.is_empty());
    if cfg!(windows) {
        let set = set.unwrap_or_default();
        let all = std::env::split_paths(&set);
        return all.filter(|p| p.is_absolute()).collect();
    }
    let all = set.as_deref().unwrap_or(usual).split(':');
    all.map(PathBuf::from).collect()
}

/// Where settings of programs are. Ours are in `byo-os`, also in the next three.
pub fn config() -> PathBuf {
    of_user("XDG_CONFIG_HOME", ".config", ("APPDATA", ""))
}

/// Where programs keep what has to stay
pub fn data() -> PathBuf {
    of_user("XDG_DATA_HOME", ".local/share", ("LOCALAPPDATA", ""))
}

/// What they remember, but nobody would miss on another computer
pub fn state() -> PathBuf {
    let windows = ("LOCALAPPDATA", "byo-os\\state");
    of_user("XDG_STATE_HOME", ".local/state", windows)
}

/// Where they have what can be made or fetched again
pub fn cache() -> PathBuf {
    let windows = ("LOCALAPPDATA", "byo-os\\cache");
    of_user("XDG_CACHE_HOME", ".cache", windows)
}

// Without the users and permissions of Unix, folders are as private as the one that they are in: that of the person, or
// the sandbox of the page in a browser.
#[cfg(not(unix))]
pub fn make_private(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)
}

/// A new one, which is an error if there is something
#[cfg(not(unix))]
pub fn create_private(folder: &Path) -> io::Result<()> {
    DirBuilder::new().create(folder)
}

#[cfg(not(unix))]
pub fn keep_private(folder: &Path) -> io::Result<()> {
    make_private(folder)?;
    if !fs::symlink_metadata(folder)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn runtime(name: &str) -> io::Result<PathBuf> {
    let folder = place_of_temporary().join(name);
    keep_private(&folder)?;
    Ok(folder)
}

/// Nobody can say in a browser whether whoever has made one is still there.
#[cfg(not(any(unix, windows)))]
fn tidy_in(_: &Path, _: &str) {}

/// Make a folder that only this person can look into, if it isn't there yet.
#[cfg(unix)]
pub fn make_private(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

/// A new one, which is an error if there is something
#[cfg(unix)]
pub fn create_private(folder: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(folder)
}

/// The same as `make_private`, and nobody else can look into one that is there already. A link isn't followed for that, as whoever made it
/// may share the folder that it leads to.
#[cfg(unix)]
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
#[cfg(unix)]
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
#[cfg(unix)]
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
    // Windows has no sockets in folders, and longer names for them.
    let is_short = |f: &PathBuf| cfg!(windows) || f.as_os_str().len() <= LONGEST_TEMPORARY;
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
        match create_private(&path) {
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

#[cfg(any(unix, windows))]
fn tidy_in(place: &Path, name: &str) {
    for entry in fs::read_dir(place).into_iter().flatten().flatten() {
        let file = entry.file_name();
        let maker = file.to_str().and_then(|f| maker(f, name));
        let Some(maker) = maker else {
            continue;
        };
        let is_our_folder = || entry.metadata().is_ok_and(|m| m.is_dir() && is_ours(&m));
        if !is_there(maker) && is_our_folder() {
            drop(Temporary(entry.path()));
        }
    }
}

#[cfg(unix)]
fn is_ours(info: &fs::Metadata) -> bool {
    info.uid() == getuid().as_raw()
}

/// The folder for temporary files belongs to one person.
#[cfg(windows)]
fn is_ours(_: &fs::Metadata) -> bool {
    true
}

/// The process that has made a temporary folder with this name
#[cfg(any(unix, windows))]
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
    // It has a folder for each person, in which files have other names, see `recycle.rs`.
    if cfg!(windows) {
        return root().join(crate::recycle::FOLDER);
    }
    data().join("Trash")
}

/// Its files, of which the names can be different from before.
pub fn trash_files() -> PathBuf {
    match cfg!(any(target_os = "macos", windows)) {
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
