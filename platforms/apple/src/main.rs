//! The host as a program, which the orchestrator starts on a Mac

#[cfg(target_os = "macos")]
fn main() {
    std::process::exit(byo_apple::on_stdio());
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("This only works on macOS. On iOS, it is a library.");
    std::process::exit(1);
}
