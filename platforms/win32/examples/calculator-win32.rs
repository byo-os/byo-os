#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(not(windows))]
fn main() {
    eprintln!("Build for a Windows target");
}
#[cfg(windows)]
fn main() {
    let mut app = byo_calculator::portable::App::default();
    let web = std::env::args().any(|arg| arg == "--web");
    byo_win32::run(app.start(), move |event| app.update(event), web);
}
