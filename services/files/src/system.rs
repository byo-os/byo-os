//! What each system knows about files in its own way: who may do what with them, links, and which disks there are.

#[cfg(not(any(unix, windows)))]
pub use plain::*;
#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;

/// Something that may be done with a file or not: its name, what people read, and whether it is so
pub type Right = (&'static str, &'static str, bool);

#[cfg(unix)]
mod unix {
    use std::fs::{self, File, Metadata, Permissions};
    use std::io;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    use super::Right;
    use byo_kit::tr_later;

    /// The longest attribute that is read
    const LONGEST: usize = 4096;

    pub fn attribute(path: &Path, name: &str) -> Option<Vec<u8>> {
        let mut data = vec![0; LONGEST];
        let length = rustix::fs::getxattr(path, name, &mut data[..]).ok()?;
        data.truncate(length);
        Some(data)
    }

    /// When a file was changed in any way
    pub fn touched(info: &Metadata) -> Option<SystemTime> {
        let since = Duration::from_secs(info.ctime().max(0) as u64);
        SystemTime::UNIX_EPOCH.checked_add(since)
    }

    /// Its number on the disk
    pub fn number_of(_: &Path, info: &Metadata, _may_look: bool) -> u64 {
        info.ino()
    }

    /// Only names say that here.
    pub fn is_hidden(_: &Metadata) -> bool {
        false
    }

    /// What is different once someone has changed a file
    pub fn state_of(info: &Metadata) -> [i64; 4] {
        let (id, size) = (info.ino().cast_signed(), info.len().cast_signed());
        [id, size, info.mtime(), info.mtime_nsec()]
    }

    // -- Who may do what ------------------------------------------------------------

    pub fn rights(info: &Metadata) -> Vec<Right> {
        let mode = info.permissions().mode();
        vec![
            ("locked", tr_later!("file", "Locked"), mode & 0o200 == 0),
            ("runs", tr_later!("state", "Executable"), mode & 0o100 != 0),
        ]
    }

    /// Only the owner of a file, and root, can change its permissions.
    pub fn may_change_rights(info: &Metadata) -> bool {
        let us = rustix::process::geteuid();
        us.is_root() || info.uid() == us.as_raw()
    }

    /// The permissions of a file with one of its `rights` changed
    pub fn with_right(info: &Metadata, name: &str, is_on: bool) -> Permissions {
        let mode = info.permissions().mode() & 0o7777;
        Permissions::from_mode(match (name, is_on) {
            ("locked", true) => mode & !0o222,
            ("locked", false) => mode | 0o200,
            // Everyone who can read it
            (_, true) => mode | (mode & 0o444) >> 2,
            (_, false) => mode & !0o111,
        })
    }

    pub fn only_to_read(info: &Metadata) -> Permissions {
        Permissions::from_mode(info.permissions().mode() & 0o555 | 0o400)
    }

    // -- Changing files -------------------------------------------------------------

    pub fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
        std::os::unix::fs::symlink(fs::read_link(from)?, to)
    }

    /// Nothing is kept here about where a file is from.
    pub fn copy_origin(_: &Path, _: &Path) {}

    pub fn set_time(path: &Path, time: SystemTime) -> io::Result<()> {
        File::open(path)?.set_modified(time)
    }

    /// Also a link, which isn't followed
    pub fn remove_file(path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    /// Remove a folder with all that is in it, also if parts of it are read-only.
    pub fn remove_folder(folder: &Path) -> io::Result<()> {
        match fs::remove_dir_all(folder) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                unlock(folder)?;
                fs::remove_dir_all(folder)
            }
            other => other,
        }
    }

    /// Let us remove what is in these folders. Links aren't followed.
    fn unlock(folder: &Path) -> io::Result<()> {
        let mode = fs::symlink_metadata(folder)?.permissions().mode();
        if mode & 0o700 != 0o700 {
            fs::set_permissions(folder, Permissions::from_mode(mode | 0o700))?;
        }
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                unlock(&entry.path())?;
            }
        }
        Ok(())
    }

    pub fn open_folder(folder: &Path) -> io::Result<File> {
        File::open(folder)
    }

    /// Have all of a file on the disk, or hear that it doesn't fit.
    #[cfg(not(target_os = "linux"))]
    pub fn sync_file(path: &Path) -> io::Result<()> {
        Ok(rustix::fs::fsync(File::open(path)?)?)
    }

    // -- Disks ----------------------------------------------------------------------

    /// The folder that all others are in
    pub fn root() -> Option<PathBuf> {
        Some("/".into())
    }

    /// Those that someone has connected
    pub fn disks() -> Vec<PathBuf> {
        let user = std::env::var("USER").unwrap_or_default();
        let roots = ["/run/media", "/media"].map(|r| Path::new(r).join(&user));
        let roots = roots.into_iter().chain(["/Volumes".into()]);
        let disks = roots.flat_map(|root| fs::read_dir(root).into_iter().flatten().flatten());
        disks.map(|d| d.path()).filter(|p| p.is_dir()).collect()
    }
}

#[cfg(windows)]
mod windows {
    use std::fs::{self, File, Metadata, OpenOptions, Permissions};
    use std::io;
    use std::os::windows::fs::{
        FileTypeExt, MetadataExt, OpenOptionsExt, symlink_dir, symlink_file,
    };
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    use byo_kit::files::Identity;

    use super::Right;

    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    /// Folders can only be opened with it.
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;

    /// Neither tags nor apps are written down in a way that others know.
    pub fn attribute(_: &Path, _: &str) -> Option<Vec<u8>> {
        None
    }

    /// It would have to be opened for that.
    pub fn touched(_: &Metadata) -> Option<SystemTime> {
        None
    }

    /// Its number on the disk, or 0 if nobody knows it
    pub fn number_of(path: &Path, _: &Metadata, may_look: bool) -> u64 {
        let known = may_look.then(|| Identity::of(path).ok()).flatten();
        known.map_or(0, |i| i.number)
    }

    pub fn is_hidden(info: &Metadata) -> bool {
        info.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
    }

    /// What is different once someone has changed a file
    pub fn state_of(info: &Metadata) -> [i64; 4] {
        let numbers = [info.creation_time(), info.len(), info.last_write_time()];
        let [made, size, changed] = numbers.map(u64::cast_signed);
        [made, size, changed, info.file_attributes().into()]
    }

    // -- Who may do what ------------------------------------------------------------

    /// Whether something can be started only depends on its name.
    pub fn rights(info: &Metadata) -> Vec<Right> {
        vec![(
            "locked",
            byo_kit::tr_later!("file", "Locked"),
            info.permissions().readonly(),
        )]
    }

    /// Only trying it out shows that.
    pub fn may_change_rights(_: &Metadata) -> bool {
        true
    }

    /// The permissions of a file with one of its `rights` changed
    pub fn with_right(info: &Metadata, name: &str, is_on: bool) -> Permissions {
        let mut permissions = info.permissions();
        if name == "locked" {
            permissions.set_readonly(is_on);
        }
        permissions
    }

    pub fn only_to_read(info: &Metadata) -> Permissions {
        with_right(info, "locked", true)
    }

    // -- Changing files -------------------------------------------------------------

    pub fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
        let is_to_folder = fs::symlink_metadata(from)?.file_type().is_symlink_dir();
        let target = fs::read_link(from)?;
        let made = match is_to_folder {
            true => symlink_dir(target, to),
            false => symlink_file(target, to),
        };
        made.map_err(|e| match e.raw_os_error() {
            Some(ERROR_PRIVILEGE_NOT_HELD) => io::Error::other(byo_kit::tr!(
                "Windows only allows links to be created in Developer Mode"
            )),
            _ => e,
        })
    }

    /// Windows warns people about files from the internet, and does so for copies of them as well.
    pub fn copy_origin(from: &Path, to: &Path) {
        let of = |path: &Path| {
            let mut path = path.as_os_str().to_owned();
            path.push(":Zone.Identifier");
            path
        };
        if let Ok(origin) = fs::read(of(from))
            && let Err(e) = fs::write(of(to), origin)
        {
            tracing::warn!("{} doesn't say where it is from: {e}", to.display());
        }
    }

    /// This also works if the file is read-only, or a folder.
    pub fn set_time(path: &Path, time: SystemTime) -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.access_mode(FILE_WRITE_ATTRIBUTES);
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        options.open(path)?.set_modified(time)
    }

    /// Also a link, which isn't followed. Those to folders are removed like folders.
    pub fn remove_file(path: &Path) -> io::Result<()> {
        match fs::symlink_metadata(path)?.file_type().is_symlink_dir() {
            true => fs::remove_dir(path),
            false => fs::remove_file(path),
        }
    }

    /// Remove a folder with all that is in it, also if parts of it are read-only.
    pub fn remove_folder(folder: &Path) -> io::Result<()> {
        match fs::remove_dir_all(folder) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                unlock(folder)?;
                fs::remove_dir_all(folder)
            }
            other => other,
        }
    }

    /// Let us remove what is in these folders. Links aren't followed.
    fn unlock(path: &Path) -> io::Result<()> {
        let info = fs::symlink_metadata(path)?;
        if info.is_symlink() {
            return Ok(());
        }
        if info.permissions().readonly() {
            fs::set_permissions(path, with_right(&info, "locked", false))?;
        }
        if info.is_dir() {
            for entry in fs::read_dir(path)? {
                unlock(&entry?.path())?;
            }
        }
        Ok(())
    }

    pub fn open_folder(folder: &Path) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        options.open(folder)
    }

    /// Have all of a file on the disk, or hear that it doesn't fit. This needs to write to it, so it can't be read-only for that.
    pub fn sync_file(path: &Path) -> io::Result<()> {
        let info = fs::metadata(path)?;
        let is_locked = info.permissions().readonly();
        if is_locked {
            fs::set_permissions(path, with_right(&info, "locked", false))?;
        }
        let synced = OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(|f| f.sync_all());
        if is_locked {
            fs::set_permissions(path, info.permissions())?;
        }
        synced
    }

    // -- Disks ----------------------------------------------------------------------

    /// Each disk has its own.
    pub fn root() -> Option<PathBuf> {
        None
    }

    pub fn disks() -> Vec<PathBuf> {
        byo_kit::folders::drives()
    }
}

/// A page on the web, where all files are ours
#[cfg(not(any(unix, windows)))]
mod plain {
    use std::fs::{self, File, Metadata, Permissions};
    use std::io;
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    use super::Right;

    pub fn attribute(_: &Path, _: &str) -> Option<Vec<u8>> {
        None
    }

    pub fn touched(_: &Metadata) -> Option<SystemTime> {
        None
    }

    pub fn number_of(_: &Path, _: &Metadata, _may_look: bool) -> u64 {
        0
    }

    pub fn is_hidden(_: &Metadata) -> bool {
        false
    }

    /// What is different once someone has changed a file
    pub fn state_of(info: &Metadata) -> [i64; 4] {
        let since = |time: SystemTime| time.duration_since(SystemTime::UNIX_EPOCH).ok();
        let changed = info.modified().ok().and_then(since).unwrap_or_default();
        let (seconds, rest) = (changed.as_secs().cast_signed(), changed.subsec_nanos());
        [0, info.len().cast_signed(), seconds, rest.into()]
    }

    pub fn rights(_: &Metadata) -> Vec<Right> {
        Vec::new()
    }

    pub fn may_change_rights(_: &Metadata) -> bool {
        false
    }

    pub fn with_right(info: &Metadata, _: &str, _: bool) -> Permissions {
        info.permissions()
    }

    pub fn only_to_read(info: &Metadata) -> Permissions {
        info.permissions()
    }

    pub fn copy_link(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Nothing is kept here about where a file is from.
    pub fn copy_origin(_: &Path, _: &Path) {}

    pub fn set_time(path: &Path, time: SystemTime) -> io::Result<()> {
        File::open(path)?.set_modified(time)
    }

    pub fn remove_file(path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    pub fn remove_folder(folder: &Path) -> io::Result<()> {
        fs::remove_dir_all(folder)
    }

    pub fn open_folder(folder: &Path) -> io::Result<File> {
        File::open(folder)
    }

    pub fn sync_file(path: &Path) -> io::Result<()> {
        File::open(path)?.sync_all()
    }

    /// The folder that all others are in
    pub fn root() -> Option<PathBuf> {
        Some("/".into())
    }

    pub fn disks() -> Vec<PathBuf> {
        Vec::new()
    }
}
