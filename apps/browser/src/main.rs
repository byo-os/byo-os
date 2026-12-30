#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() {
    byo_browser::main();
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "wasi")))]
fn main() {
    eprintln!(
        "The browser only works on Linux and macOS, as its engine works differently elsewhere."
    );
}

#[cfg(target_os = "wasi")]
#[path = "../../web-app/src/website.rs"]
mod website;

#[cfg(target_os = "wasi")]
fn main() {
    website::run(false);
}
