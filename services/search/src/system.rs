//! What is different between systems: opening files that nobody trusts, disks, and staying out of the way.

use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::Path;
use std::time::Duration;

/// Open a file to read it. It is an error if it is a link or anything else that isn't a file, as some of those would
/// make us wait for ever.
pub fn open(path: &Path) -> io::Result<File> {
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY;
    let open = |flags| OpenOptions::new().read(true).custom_flags(flags).open(path);
    // Reading isn't using it. Only its owner may ask for that.
    #[cfg(target_os = "linux")]
    let file = open(flags | libc::O_NOATIME).or_else(|_| open(flags))?;
    #[cfg(not(target_os = "linux"))]
    let file = open(flags)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a file"));
    }
    Ok(file)
}

/// In nanoseconds since 1970. SQLite has no larger numbers.
pub fn changed(data: &Metadata) -> i64 {
    data.mtime()
        .saturating_mul(1_000_000_000)
        .saturating_add(data.mtime_nsec())
}

pub fn touched(data: &Metadata) -> i64 {
    data.ctime()
        .saturating_mul(1_000_000_000)
        .saturating_add(data.ctime_nsec())
}

/// How many bytes are free on the disk of a folder, for people who aren't administrators
pub fn free(folder: &Path) -> Option<u64> {
    let found = rustix::fs::statvfs(folder).ok()?;
    Some(found.f_bavail.saturating_mul(found.f_frsize))
}

/// Whether what is there is on another computer, or made by a program. Reading it could download everything.
#[cfg(target_os = "linux")]
pub fn is_far(folder: &Path) -> bool {
    // As in `linux/magic.h`
    const FAR: [u32; 13] = [
        0x6969,      // NFS
        0xff53_4d42, // CIFS
        0xfe53_4d42, // SMB 2
        0x517b,      // SMB
        0x6573_5546, // FUSE
        0x00c3_6400, // Ceph
        0x5346_414f, // AFS
        0x0102_1997, // 9P
        0x0187,      // Automatic mounts, which would begin by looking
        0x9fa0,      // /proc
        0x6265_6572, // /sys
        0x2011_bab0, // ZoneFS
        0x7461_636f, // OCFS2
    ];
    // What can't be looked at isn't read, either.
    rustix::fs::statfs(folder).map_or(true, |s| FAR.contains(&(s.f_type as u32)))
}

#[cfg(target_os = "macos")]
pub fn is_far(folder: &Path) -> bool {
    rustix::fs::statfs(folder).map_or(true, |s| s.f_flags & libc::MNT_LOCAL as u32 == 0)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn is_far(_: &Path) -> bool {
    true
}

/// Let everyone else go first. This is for the thread that calls it, and the programs that it starts.
#[cfg(target_os = "linux")]
pub fn step_back() {
    // SAFETY: These only change how this thread is scheduled. The structure is on the stack.
    unsafe {
        let parameters: libc::sched_param = std::mem::zeroed();
        if libc::sched_setscheduler(0, libc::SCHED_IDLE, &raw const parameters) != 0 {
            tracing::debug!("can't be idle: {}", io::Error::last_os_error());
        }
        // For threads, it is only for this one.
        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
        // `IOPRIO_CLASS_IDLE` for this thread
        libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13);
    }
}

#[cfg(target_os = "macos")]
pub fn step_back() {
    // `PRIO_DARWIN_THREAD` and `PRIO_DARWIN_BG`
    // SAFETY: It only changes how this thread is scheduled.
    unsafe { libc::setpriority(3, 0, 0x1000) };
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn step_back() {}

/// What others can't get enough of
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Short {
    Processor,
    Disk,
    Memory,
}

/// Tells when others have to wait for something. The kernel does that, so nothing is done while all is fine.
#[cfg(target_os = "linux")]
#[derive(Default)]
pub struct Pressure(Vec<(File, Short)>);

#[cfg(target_os = "linux")]
impl Pressure {
    pub fn new() -> Self {
        use std::io::Write as _;
        let all = [
            ("cpu", Short::Processor),
            ("io", Short::Disk),
            ("memory", Short::Memory),
        ];
        let open = |(name, short)| {
            let mut options = OpenOptions::new();
            options
                .read(true)
                .write(true)
                .custom_flags(libc::O_NONBLOCK);
            let mut file = options.open(format!("/proc/pressure/{name}")).ok()?;
            // For 200 ms within 2 seconds, the shortest that anyone may ask for
            file.write_all(b"some 200000 2000000\0").ok()?;
            Some((file, short))
        };
        Self(all.into_iter().filter_map(open).collect())
    }

    /// Wait for that long, or until something is short
    pub fn wait(&self, time: Duration) -> Option<Short> {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        if self.0.is_empty() {
            std::thread::sleep(time);
            return None;
        }
        let mut all: Vec<_> = self
            .0
            .iter()
            .map(|(f, _)| PollFd::new(f, PollFlags::PRI))
            .collect();
        let time = Timespec {
            tv_sec: time.as_secs() as i64,
            tv_nsec: i64::from(time.subsec_nanos()),
        };
        poll(&mut all, Some(&time)).ok()?;
        let mut told = all.iter().zip(&self.0);
        told.find(|(p, _)| p.revents().contains(PollFlags::PRI))
            .map(|(_, (_, short))| *short)
    }
}

#[cfg(not(target_os = "linux"))]
#[derive(Default)]
pub struct Pressure;

#[cfg(not(target_os = "linux"))]
impl Pressure {
    pub fn new() -> Self {
        Self
    }

    pub fn wait(&self, time: Duration) -> Option<Short> {
        std::thread::sleep(time);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_are_opened() {
        let root = std::env::temp_dir().join(format!("byo-search-open-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("a");
        std::fs::write(&file, "x").unwrap();
        assert!(open(&file).is_ok());
        assert!(open(&root).is_err());
        let link = root.join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(open(&link).is_err());
        // This would wait for ever.
        let pipe = root.join("pipe");
        let path = std::ffi::CString::new(pipe.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: The path ends with a zero.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        assert!(open(&pipe).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn disks() {
        assert!(free(&std::env::temp_dir()).is_some());
        #[cfg(target_os = "linux")]
        assert!(is_far(Path::new("/proc")));
    }
}
