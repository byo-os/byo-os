//! Data in shared memory.
//!
//! Only where it is goes over stdout: the path of a file, which can also be one without a
//! name, `/proc/<pid>/fd/<n>`. Once someone has opened it, it stays until they close it.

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
#[cfg(target_os = "linux")]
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
#[cfg(target_os = "linux")]
pub fn path_of(file: &File) -> String {
    use std::os::fd::AsRawFd as _;
    format!("/proc/{}/fd/{}", std::process::id(), file.as_raw_fd())
}

#[cfg(not(target_os = "linux"))]
pub fn anonymous() -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "linux"))]
fn on_disk() -> io::Result<File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "linux"))]
pub fn path_of(_: &File) -> String {
    String::new()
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
