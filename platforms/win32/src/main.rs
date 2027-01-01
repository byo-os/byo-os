//! Shows our apps on Windows with its own windows and widgets. See `README.md`.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod blur;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod geometry;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod keys;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod signs;

#[cfg(windows)]
mod access;
#[cfg(windows)]
mod dialogs;
#[cfg(windows)]
mod draw;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod hint;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod ime;
#[cfg(windows)]
mod input;
#[cfg(windows)]
mod menus;
#[cfg(windows)]
mod messages;
#[cfg(windows)]
mod scene;
#[cfg(windows)]
mod shot;
#[cfg(windows)]
mod surroundings;
#[cfg(windows)]
mod text;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod widgets;
#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() {
    if let Err(e) = host::run() {
        eprintln!("byo-host-win32: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("byo-host-win32 only runs on Windows. Build it with --target x86_64-pc-windows-gnu.");
    std::process::exit(1);
}
