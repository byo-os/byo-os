#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() {
    byo_web_app::main();
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "wasi")))]
fn main() {
    eprintln!(
        "Apps from websites only work on Linux and macOS, where there is an engine for them."
    );
}

#[cfg(target_os = "wasi")]
#[path = "website.rs"]
mod website;

#[cfg(target_os = "wasi")]
fn main() {
    website::run(true);
}
