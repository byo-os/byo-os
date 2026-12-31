//! Terminals that a program makes for others: whoever has the other side thinks that it is one.

use std::ffi::CStr;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    /// In pixels, or 0
    pub width: u16,
    pub height: u16,
}

/// The result of a call that sets `errno`.
pub fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    match result {
        -1 => Err(io::Error::last_os_error()),
        result => Ok(result),
    }
}

/// What the other side is called. The buffer is as large as macOS wants it.
fn name_of(ours: &File) -> io::Result<[libc::c_char; 128]> {
    let mut name = [0; 128];
    // SAFETY: Both fill a buffer that has this size, and end what they write with a zero.
    #[cfg(target_vendor = "apple")]
    check(unsafe { libc::ioctl(ours.as_raw_fd(), libc::TIOCPTYGNAME as _, name.as_mut_ptr()) })?;
    #[cfg(not(target_vendor = "apple"))]
    match unsafe { libc::ptsname_r(ours.as_raw_fd(), name.as_mut_ptr(), name.len()) } {
        0 => {}
        error => return Err(io::Error::from_raw_os_error(error)),
    }
    Ok(name)
}

/// Other programs must not get it, not even one that another thread starts just now.
#[cfg(not(target_vendor = "apple"))]
fn open_ours() -> io::Result<File> {
    let flags = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC;
    // SAFETY: Nobody else has the file descriptor, which is new.
    Ok(unsafe { File::from_raw_fd(check(libc::posix_openpt(flags))?) })
}

/// macOS only promises to know the first two flags, so there it takes two steps.
#[cfg(target_vendor = "apple")]
fn open_ours() -> io::Result<File> {
    // SAFETY: Nobody else has the file descriptor, which is new.
    unsafe {
        let ours = check(libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY))?;
        let ours = File::from_raw_fd(ours);
        check(libc::fcntl(
            ours.as_raw_fd(),
            libc::F_SETFD,
            libc::FD_CLOEXEC,
        ))?;
        Ok(ours)
    }
}

/// Both sides: ours, and that of the program
pub fn open(size: Size) -> io::Result<(File, OwnedFd)> {
    let flags = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC;
    // SAFETY: These only get a file descriptor that is open, and a buffer with its real size.
    let (ours, theirs) = unsafe {
        let ours = open_ours()?;
        check(libc::grantpt(ours.as_raw_fd()))?;
        check(libc::unlockpt(ours.as_raw_fd()))?;
        let name = name_of(&ours)?;
        let name = CStr::from_ptr(name.as_ptr());
        let theirs = OwnedFd::from_raw_fd(check(libc::open(name.as_ptr(), flags))?);
        (ours, theirs)
    };
    set_size(&ours, size)?;
    Ok((ours, theirs))
}

pub fn set_size(file: &impl AsRawFd, size: Size) -> io::Result<()> {
    let size = libc::winsize {
        ws_row: size.rows.max(1),
        ws_col: size.cols.max(1),
        ws_xpixel: size.width,
        ws_ypixel: size.height,
    };
    // SAFETY: It reads the size, which is there until it returns.
    check(unsafe { libc::ioctl(file.as_raw_fd(), libc::TIOCSWINSZ, &size) }).map(drop)
}

/// Some of what `stty` shows, such as `ECHO`
pub fn local_modes(file: &impl AsRawFd) -> libc::tcflag_t {
    // SAFETY: All zeros is a valid value, and is what stays if it isn't filled.
    unsafe {
        let mut modes: libc::termios = std::mem::zeroed();
        libc::tcgetattr(file.as_raw_fd(), &mut modes);
        modes.c_lflag
    }
}

/// The foreground program's name, when the OS exposes it to the terminal.
pub fn process_name(pid: i32) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let mut bytes = [0u8; 1024];
        // SAFETY: proc_name receives a writable buffer and its exact capacity.
        let count = unsafe { libc::proc_name(pid, bytes.as_mut_ptr().cast(), bytes.len() as u32) };
        if count <= 0 {
            return None;
        }
        let name = CStr::from_bytes_until_nul(&bytes).ok()?;
        Some(name.to_string_lossy().into_owned())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
        Some(name.trim().to_owned())
    }
}

/// The directory to inherit when starting another terminal beside this one.
pub fn process_folder(pid: i32) -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStringExt;
        let mut info = std::mem::MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
        let size = size_of::<libc::proc_vnodepathinfo>() as i32;
        // SAFETY: the selector matches the type and the supplied allocation.
        let count = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDVNODEPATHINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if count != size {
            return None;
        }
        // SAFETY: the complete C record was returned and all fields are plain data.
        let path = unsafe { info.assume_init() }.pvi_cdir.vip_path;
        let bytes: Vec<u8> = path
            .into_iter()
            .flatten()
            .take_while(|&b| b != 0)
            .map(|b| b as u8)
            .collect();
        (!bytes.is_empty()).then(|| std::ffi::OsString::from_vec(bytes).into())
    }
    #[cfg(not(target_os = "macos"))]
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}
