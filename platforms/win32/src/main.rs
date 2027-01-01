//! Shows our apps on Windows with its own windows and widgets. See `README.md`.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    if let Err(e) = byo_host_win32::host::run() {
        eprintln!("byo-host-win32: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("byo-host-win32 only runs on Windows. Build it with --target x86_64-pc-windows-gnu.");
    std::process::exit(1);
}
