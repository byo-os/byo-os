#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() {
    byo_web_app::main();
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {
    eprintln!(
        "Apps from websites only work on Linux and macOS, where there is an engine for them."
    );
}
