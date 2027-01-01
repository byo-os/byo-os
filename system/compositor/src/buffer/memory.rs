//! Reading memory that other processes share.

use std::io;

/// Where the pixels are.
#[derive(Debug, Clone, PartialEq)]
pub enum Memory {
    /// The name of a POSIX shared memory object, such as `/name`.
    Shm(String),
    /// A file, which can also be an unnamed one: `/proc/<pid>/fd/<n>`.
    Path(String),
}

impl Memory {
    pub fn open(&self) -> io::Result<Source> {
        let file = match self {
            #[cfg(any(target_os = "linux", target_os = "android"))]
            Self::Shm(name) => open_file(&format!("/dev/shm/{}", name.trim_start_matches('/')))?,
            #[cfg(not(any(target_os = "linux", target_os = "android")))]
            Self::Shm(name) => open_shm(name)?,
            Self::Path(path) => open_file(path)?,
        };
        let size = file.metadata()?.len();
        Ok(Source { file, size })
    }
}

/// Opened for one frame only: `/proc/<pid>/fd/<n>` may be something else in the next.
pub struct Source {
    file: std::fs::File,
    size: u64,
}

impl Source {
    /// Whether there is as much as someone says.
    pub fn check(&self, offset: u64, length: u64) -> io::Result<()> {
        match offset.checked_add(length) {
            Some(end) if end <= self.size => Ok(()),
            _ => Err(io::Error::other("the memory is too small")),
        }
    }

    /// All of it, unless it is more than `limit`.
    pub fn read_all(&self, limit: u64) -> io::Result<Vec<u8>> {
        if self.size > limit {
            return Err(io::Error::other("too large"));
        }
        let mut data = vec![0; self.size as usize];
        self.read(0, &mut data)?;
        Ok(data)
    }

    pub fn read(&self, offset: u64, into: &mut [u8]) -> io::Result<()> {
        self.check(offset, into.len() as u64)?;
        // This isn't mapped, because access to what has been cut off in the meantime
        // would end the process.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        return std::os::unix::fs::FileExt::read_exact_at(&self.file, into, offset);
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        return read_mapped(&self.file, self.size, offset, into);
    }
}

fn open_file(path: &str) -> io::Result<std::fs::File> {
    let mut options = std::fs::File::options();
    options.read(true);
    // A pipe would make everything wait.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NONBLOCK);
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a file"));
    }
    Ok(file)
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
fn open_shm(name: &str) -> io::Result<std::fs::File> {
    use std::os::fd::FromRawFd;
    let name = std::ffi::CString::new(name)?;
    // SAFETY: The name is a valid string, and nobody else has the new descriptor.
    unsafe {
        let fd = libc::shm_open(name.as_ptr(), libc::O_RDONLY, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(std::fs::File::from_raw_fd(fd))
    }
}

/// Shared memory can't be read like a file everywhere.
#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
fn read_mapped(file: &std::fs::File, size: u64, offset: u64, into: &mut [u8]) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    if into.is_empty() {
        return Ok(());
    }
    // SAFETY: The range was checked against the size, and the copy is all that is done
    // with the mapping.
    unsafe {
        let map = libc::mmap(
            std::ptr::null_mut(),
            size as usize,
            libc::PROT_READ,
            libc::MAP_SHARED,
            file.as_raw_fd(),
            0,
        );
        if map == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let from = map.cast::<u8>().add(offset as usize);
        std::ptr::copy_nonoverlapping(from, into.as_mut_ptr(), into.len());
        libc::munmap(map, size as usize);
    }
    Ok(())
}

#[cfg(not(unix))]
fn open_shm(_name: &str) -> io::Result<std::fs::File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(unix))]
fn read_mapped(file: &std::fs::File, _: u64, offset: u64, into: &mut [u8]) -> io::Result<()> {
    use std::io::{Read, Seek};
    let mut file = file;
    file.seek(io::SeekFrom::Start(offset))?;
    file.read_exact(into)
}
