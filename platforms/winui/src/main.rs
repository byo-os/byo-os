//! Shows our apps on Windows with WinUI 3. See `platforms/PLATFORMS.md`.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod access;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod ask;
#[cfg(windows)]
mod cursor;
#[cfg(windows)]
mod deeds;
#[cfg(windows)]
mod dialogs;
#[cfg(windows)]
mod holder;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod ink;
#[cfg(windows)]
mod input;
#[cfg(windows)]
mod keyboard;
#[cfg(windows)]
mod look;
#[cfg(windows)]
mod menus;

#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod draft;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod order;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod plan;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod tiles;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod typing;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod values;

#[cfg(windows)]
mod pane;
#[cfg(windows)]
mod sheet;
#[cfg(windows)]
mod shot;
#[cfg(windows)]
mod signs;
#[cfg(windows)]
mod start;
#[cfg(windows)]
mod surroundings;
#[cfg(windows)]
mod title;
#[cfg(windows)]
mod view;
#[cfg(windows)]
mod waker;
#[cfg(windows)]
mod widgets;
#[cfg(windows)]
mod window;
#[cfg(windows)]
mod writer;
#[cfg(windows)]
mod xaml;

#[cfg(windows)]
fn main() {
    if let Err(e) = start::run() {
        eprintln!("byo-host-winui: {e}");
        std::process::exit(1);
    }
    // Nothing of WinUI may be used any more, so nothing is cleaned up.
    std::process::exit(0);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("byo-host-winui only runs on Windows. Build it with --target x86_64-pc-windows-gnu.");
    std::process::exit(1);
}
