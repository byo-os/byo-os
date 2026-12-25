#[cfg(target_os = "linux")]
fn main() {
    byo_wayland::main();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Wayland and X11 apps only work on Linux.");
}
