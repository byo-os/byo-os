//! Data in shared memory.
//!
//! Only where it is goes over stdout: the path of a file, which can also be one without a
//! name, `/proc/<pid>/fd/<n>`. Once someone has opened it, it stays until they close it.
//!
//! Only Linux has such files. Elsewhere, they have a name, see [`named`].

use std::fs::File;
use std::io::{self, Read, Seek, Write};

/// What is larger goes to a disk instead.
const IN_MEMORY: u64 = 64 * 1024 * 1024;

/// A file without a name. It starts in memory and moves to a disk if it gets large. Nothing
/// is left of it once everyone has closed it, also after a crash.
pub struct Stash {
    file: File,
    length: u64,
    /// How much may be in memory. It is `u64::MAX` once it isn't.
    limit: u64,
}

impl Stash {
    /// It is an error if the system has no such files.
    pub fn new() -> io::Result<Self> {
        Self::with_limit(IN_MEMORY)
    }

    fn with_limit(limit: u64) -> io::Result<Self> {
        Ok(Self {
            file: anonymous()?,
            length: 0,
            limit,
        })
    }

    pub fn len(&self) -> u64 {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// It can be read from its start.
    pub fn into_file(mut self) -> io::Result<File> {
        self.file.rewind()?;
        Ok(self.file)
    }

    fn move_to_disk(&mut self) -> io::Result<()> {
        // If there is no disk, there may still be enough memory.
        self.limit = u64::MAX;
        let Ok(mut new) = on_disk() else {
            return Ok(());
        };
        self.file.rewind()?;
        io::copy(&mut self.file, &mut new)?;
        self.file = new;
        Ok(())
    }
}

impl Write for Stash {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.length.saturating_add(data.len() as u64) > self.limit {
            self.move_to_disk()?;
        }
        let count = self.file.write(data)?;
        self.length += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Android lets nobody open memory by a path, not even the program that it is from, but files of the app.
#[cfg(target_os = "android")]
pub fn anonymous() -> io::Result<File> {
    on_disk()
}

/// A file that is only in memory.
#[cfg(target_os = "linux")]
pub fn anonymous() -> io::Result<File> {
    use std::os::fd::FromRawFd as _;
    // SAFETY: The name ends with 0.
    let fd = unsafe { libc::memfd_create(c"byo".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: It is new, so nobody else owns it.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// Not `/tmp`, which is often in memory as well.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn on_disk() -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    let cache = var("XDG_CACHE_HOME").map(std::path::PathBuf::from);
    let cache = cache.or_else(|| Some(std::path::Path::new(&var("HOME")?).join(".cache")));
    let folders = cache
        .into_iter()
        .chain([std::path::PathBuf::from("/var/tmp")]);
    let mut result = Err(io::ErrorKind::NotFound.into());
    for folder in folders {
        let mut options = File::options();
        options.read(true).write(true).mode(0o600);
        options.custom_flags(libc::O_TMPFILE);
        result = options.open(folder);
        if result.is_ok() {
            break;
        }
    }
    result
}

/// Where others can open it for as long as this process has it open.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn path_of(file: &File) -> String {
    use std::os::fd::AsRawFd as _;
    format!("/proc/{}/fd/{}", std::process::id(), file.as_raw_fd())
}

#[cfg(target_vendor = "apple")]
pub use named::{anonymous, path_of};

/// They are on one already.
#[cfg(target_vendor = "apple")]
fn on_disk() -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(windows)]
pub use temporary::{anonymous, path_of};

/// They are on one, though they are only written to it if there is too little memory.
#[cfg(windows)]
fn on_disk() -> io::Result<File> {
    anonymous()
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    windows
)))]
pub fn anonymous() -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    windows
)))]
fn on_disk() -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    windows
)))]
pub fn path_of(_: &File) -> String {
    String::new()
}

/// Memory for the pixels of a `buffer`. It never goes to a disk, except on iOS, where apps can't give memory a name.
#[cfg(target_os = "macos")]
pub use named::Shared;

#[cfg(not(target_os = "macos"))]
pub struct Shared(File);

#[cfg(not(target_os = "macos"))]
impl Shared {
    pub fn new(length: u64) -> io::Result<Self> {
        let file = anonymous()?;
        file.set_len(length)?;
        Ok(Self(file))
    }

    /// To map it. Reading it like a file doesn't work everywhere.
    pub fn file(&self) -> &File {
        &self.0
    }

    /// What says to the compositor where it is
    pub fn prop(&self) -> crate::Prop {
        crate::Prop::val("path", path_of(&self.0))
    }
}

/// For macOS and iOS, where all that others can open has a name.
///
/// Names stay after a crash. So each is a file that whoever needs it has locked, which ends with
/// them, and whoever makes a new one removes those that nobody has locked.
#[cfg(any(target_vendor = "apple", all(test, target_os = "linux")))]
mod named {
    use std::ffi::CString;
    use std::fs::{DirBuilder, File};
    use std::io;
    use std::os::fd::AsRawFd as _;
    #[cfg(not(target_os = "ios"))]
    use std::os::fd::FromRawFd as _;
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// The files that stand for shared memory start with this. They are empty.
    const MEMORY: &str = "byo-m";
    const FILE: &str = "byo-f";

    /// Nobody else may look into it.
    pub(super) fn folder() -> io::Result<PathBuf> {
        // SAFETY: It can't fail.
        let user = unsafe { libc::getuid() };
        let path = std::env::temp_dir().join(format!("byo-shared-{user}"));
        match DirBuilder::new().mode(0o700).create(&path) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let found = std::fs::symlink_metadata(&path)?;
        if !found.is_dir() || found.uid() != user || found.mode() & 0o077 != 0 {
            return Err(io::Error::other("the folder for shared files isn't ours"));
        }
        Ok(path)
    }

    /// Returns whether nobody else has it.
    fn lock(file: &File) -> bool {
        // SAFETY: The descriptor is open.
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
    }

    fn unlink(name: &str) {
        if let Ok(name) = CString::new(format!("/{name}")) {
            // SAFETY: It ends with 0.
            unsafe { libc::shm_unlink(name.as_ptr()) };
        }
    }

    /// Remove what is left of others that have ended.
    fn sweep(folder: &Path) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let is_left = File::open(entry.path()).is_ok_and(|file| lock(&file));
            if !is_left {
                continue;
            }
            let name = entry.file_name();
            if let Some(name) = name.to_str().filter(|n| n.starts_with(MEMORY)) {
                unlink(name);
            }
            let _ = std::fs::remove_file(entry.path());
        }
    }

    /// A new file that is locked, and its name.
    fn create(folder: &Path, kind: &str) -> io::Result<(File, String)> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        sweep(folder);
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            // The name of memory can only have 30 characters.
            let name = format!("{kind}{:x}-{number:x}", std::process::id());
            let mut options = File::options();
            options.read(true).write(true).create_new(true).mode(0o600);
            // Otherwise, someone could remove it before it is locked.
            #[cfg(target_vendor = "apple")]
            options.custom_flags(libc::O_EXLOCK);
            match options.open(folder.join(&name)) {
                Ok(file) => {
                    lock(&file);
                    return Ok((file, name));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// A file that goes away some time after this process has closed it.
    pub fn anonymous() -> io::Result<File> {
        Ok(create(&folder()?, FILE)?.0)
    }

    /// Where others can open it for as long as this process has it open.
    #[cfg(target_vendor = "apple")]
    pub fn path_of(file: &File) -> String {
        let mut path = [0_u8; libc::PATH_MAX as usize];
        // SAFETY: There is as much space as that needs.
        let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, path.as_mut_ptr()) };
        let length = path.iter().position(|b| *b == 0).filter(|_| result >= 0);
        String::from_utf8_lossy(&path[..length.unwrap_or(0)]).into_owned()
    }

    /// Memory with a name, for the pixels of a `buffer`
    #[cfg(not(target_os = "ios"))]
    pub struct Shared {
        file: File,
        name: String,
        folder: PathBuf,
        /// It is locked for as long as this is there.
        _lock: File,
    }

    #[cfg(not(target_os = "ios"))]
    impl Shared {
        pub fn new(length: u64) -> io::Result<Self> {
            let folder = folder()?;
            let (lock, name) = create(&folder, MEMORY)?;
            // From before a restart of the computer, or so
            unlink(&name);
            let path = CString::new(format!("/{name}"))?;
            let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL;
            // SAFETY: It ends with 0, and nobody else has the new descriptor.
            let file = unsafe {
                let fd = libc::shm_open(path.as_ptr(), flags, 0o600);
                if fd < 0 {
                    return Err(io::Error::last_os_error());
                }
                File::from_raw_fd(fd)
            };
            let shared = Self {
                file,
                name,
                folder,
                _lock: lock,
            };
            shared.file.set_len(length)?;
            Ok(shared)
        }

        /// To map it. It can't be read like a file.
        pub fn file(&self) -> &File {
            &self.file
        }

        /// What says to the compositor where it is
        pub fn prop(&self) -> crate::Prop {
            crate::Prop::val("shm", format!("/{}", self.name))
        }
    }

    #[cfg(not(target_os = "ios"))]
    impl Drop for Shared {
        fn drop(&mut self) {
            unlink(&self.name);
            let _ = std::fs::remove_file(self.folder.join(&self.name));
        }
    }
}

/// For Windows, where a temporary file goes away with whoever has opened it, also after a crash, and stays in memory if there is
/// enough. The folder for them belongs to one person.
#[cfg(windows)]
mod temporary {
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::OsStringExt as _;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::{AsRawHandle as _, RawHandle};
    use std::sync::atomic::{AtomicU32, Ordering};

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const DELETE: u32 = 0x0001_0000;
    const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFinalPathNameByHandleW(
            file: RawHandle,
            path: *mut u16,
            length: u32,
            flags: u32,
        ) -> u32;
    }

    pub fn anonymous() -> io::Result<File> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let mut options = File::options();
        options
            .read(true)
            .write(true)
            .create_new(true)
            .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
            .attributes(FILE_ATTRIBUTE_TEMPORARY)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
        loop {
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("byo-{}-{next}.tmp", std::process::id());
            match options.open(std::env::temp_dir().join(name)) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                result => return result,
            }
        }
    }

    /// Where others can open it for as long as this process has it open.
    pub fn path_of(file: &File) -> String {
        let mut path = vec![0; 1024];
        loop {
            let length = path.len() as u32;
            // SAFETY: It writes no more than `length`, and the file is open.
            let written = unsafe {
                GetFinalPathNameByHandleW(file.as_raw_handle(), path.as_mut_ptr(), length, 0)
            };
            // If it is too long, this is how much it needs.
            if written >= length {
                path.resize(written as usize + 1, 0);
                continue;
            }
            let path = std::ffi::OsString::from_wide(&path[..written as usize]);
            return path.to_string_lossy().into_owned();
        }
    }
}

/// Open what someone else has. It has to be a file, as anything else could make us wait.
pub fn open(path: &str) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a file"));
    }
    Ok(file)
}

/// All that is in a file of someone else, unless it is more than `limit`.
pub fn read(path: &str, limit: u64) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    open(path)?
        .take(limit.saturating_add(1))
        .read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(io::Error::other("too large"));
    }
    Ok(data)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn large_ones_go_to_a_disk() {
        let mut stash = Stash::with_limit(1000).unwrap();
        let data: Vec<u8> = (0..3000_u32).map(|i| i as u8).collect();
        let is_in_memory = |stash: &Stash| {
            let target = std::fs::read_link(path_of(&stash.file)).unwrap();
            target.to_string_lossy().starts_with("/memfd:")
        };
        stash.write_all(&data[..900]).unwrap();
        assert!(is_in_memory(&stash));
        stash.write_all(&data[900..]).unwrap();
        assert!(!is_in_memory(&stash));
        assert_eq!(stash.len(), 3000);
        let file = stash.into_file().unwrap();
        assert_eq!(read(&path_of(&file), 3000).unwrap(), data);
        assert!(read(&path_of(&file), 2999).is_err());
    }

    #[test]
    fn names_go_away_with_whoever_has_them() {
        use std::io::Read as _;
        let is_there = |name: &str| std::path::Path::new("/dev/shm").join(name).exists();
        let name_of = |shared: &named::Shared| {
            let crate::Prop::Value { value, .. } = shared.prop() else {
                panic!("it says where it is");
            };
            value.trim_start_matches('/').to_owned()
        };
        let shared = named::Shared::new(5000).unwrap();
        let first = name_of(&shared);
        assert_eq!(shared.file().metadata().unwrap().len(), 5000);
        assert!(first.len() < 30 && is_there(&first));
        let folder = named::folder().unwrap();
        // Someone who has crashed
        std::fs::write(folder.join("byo-mdead"), "").unwrap();
        std::fs::write("/dev/shm/byo-mdead", "abc").unwrap();
        let mut file = named::anonymous().unwrap();
        file.write_all(b"abc").unwrap();
        assert!(!is_there("byo-mdead") && !folder.join("byo-mdead").exists());
        let other = named::Shared::new(10).unwrap();
        assert!(is_there(&first) && is_there(&name_of(&other)));
        let path = std::fs::read_link(path_of(&file)).unwrap();
        let mut text = String::new();
        File::open(&path)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "abc");
        drop((shared, file));
        assert!(!is_there(&first));
        drop(named::anonymous().unwrap());
        assert!(!path.exists());
    }

    #[test]
    fn what_is_open_stays() {
        let mut stash = Stash::new().unwrap();
        stash.write_all(b"abc").unwrap();
        let file = stash.into_file().unwrap();
        let mut other = open(&path_of(&file)).unwrap();
        drop(file);
        let mut text = String::new();
        other.read_to_string(&mut text).unwrap();
        assert_eq!(text, "abc");
        assert!(open("/dev/null").is_err());
    }
}
