#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() {
    byo_browser::main();
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {
    eprintln!(
        "The browser only works on Linux and macOS, as its engine works differently elsewhere."
    );
}
