//! What is written to stdout and stderr goes to the log of the system, as nobody sees them on Android.

use std::ffi::{CString, c_char, c_int};
use std::io::{self, BufRead, BufReader, PipeReader};
use std::os::fd::AsRawFd;
use std::{panic, thread};

const INFO: c_int = 4;
const ERROR: c_int = 6;

#[link(name = "log")]
unsafe extern "C" {
    safe fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

unsafe extern "C" {
    safe fn dup2(from: c_int, to: c_int) -> c_int;
}

fn write(priority: c_int, text: &str) {
    // An entry has its tag and time only once, so each line is one.
    for line in text.lines().filter(|l| !l.is_empty()) {
        if let Ok(line) = CString::new(line.replace('\0', " ")) {
            __android_log_write(priority, c"byo".as_ptr(), line.as_ptr());
        }
    }
}

fn read(from: PipeReader) {
    let mut from = BufReader::new(from);
    let mut line = Vec::new();
    while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        write(INFO, &String::from_utf8_lossy(&line));
        line.clear();
    }
}

/// Once, before there are other threads of ours
pub fn start() -> io::Result<()> {
    let (from, to) = io::pipe()?;
    for end in [1, 2] {
        if dup2(to.as_raw_fd(), end) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    thread::Builder::new()
        .name("log".into())
        .spawn(move || read(from))?;
    // Not through the pipe, as the process may be gone before someone has read it.
    panic::set_hook(Box::new(|info| {
        let thread = thread::current();
        let name = thread.name().unwrap_or("?");
        write(ERROR, &format!("thread {name} has {info}"));
    }));
    let _ = tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_ansi(false)
        .without_time()
        .try_init();
    Ok(())
}
