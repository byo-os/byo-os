#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() {
    byo_webview::main();
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() {
    eprintln!("Websites only work on Linux and macOS, as the engine works differently elsewhere.");
}
