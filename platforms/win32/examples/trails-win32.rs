#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(not(windows))]
fn main() {
    eprintln!("Build for Windows");
}
#[cfg(windows)]
#[path = "../../../examples/trails/mod.rs"]
mod trails;

#[cfg(windows)]
fn main() -> Result<(), String> {
    let mut trails = trails::App;
    let web = std::env::args().any(|arg| arg == "--web");
    let mut initial = trails.start();
    if let Some(link) =
        std::env::args().find_map(|arg| arg.strip_prefix("--route=").map(str::to_owned))
    {
        initial = byo_runtime::links::launch(initial, &link, |event| trails.update(event))?;
    }
    byo_win32::run(initial, move |event| trails.update(event), web);
    Ok(())
}
