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

/// Both sides: ours, and that of the program
pub fn open(size: Size) -> io::Result<(File, OwnedFd)> {
    let flags = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC;
    // SAFETY: These only get a file descriptor that is open, and a buffer with its real size.
    let (ours, theirs) = unsafe {
        let ours = File::from_raw_fd(check(libc::posix_openpt(flags))?);
        check(libc::grantpt(ours.as_raw_fd()))?;
        check(libc::unlockpt(ours.as_raw_fd()))?;
        let mut name = [0; 128];
        let result = libc::ptsname_r(ours.as_raw_fd(), name.as_mut_ptr(), name.len());
        if result != 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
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
