#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("Build for Windows");
}

#[cfg(windows)]
#[path = "../src/lines.rs"]
mod lines;

#[cfg(windows)]
fn main() {
    let mut app = lines::App::default();
    byo_win32::run(
        app.start(),
        move |event| app.update(event),
        std::env::args().any(|arg| arg == "--web"),
    );
}
