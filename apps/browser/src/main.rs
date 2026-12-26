#[cfg(target_os = "linux")]
fn main() {
    byo_browser::main();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!(
        "The browser only works on Linux, as its engine shares memory in ways that others don't have."
    );
}
