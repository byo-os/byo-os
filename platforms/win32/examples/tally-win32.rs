#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(not(windows))]
fn main() {
    eprintln!("Build for a Windows target");
}
#[cfg(windows)]
#[path = "../../../examples/tally/mod.rs"]
mod tally;

#[cfg(windows)]
fn main() {
    let mut tally = tally::Tally::default();
    let web = std::env::args().any(|arg| arg == "--web");
    byo_win32::run(tally.start(), move |event| tally.update(event), web);
}
