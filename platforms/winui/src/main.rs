//! Shows our apps on Windows with WinUI 3
#![allow(non_snake_case)]

#[cfg(windows)]
mod windows;

#[cfg(windows)]
fn main() -> windows_core::Result<()> {
    windows::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("byo-host-winui only runs on Windows. Build it with --target x86_64-pc-windows-gnu.");
    std::process::exit(1);
}
