//! Programs of others that we use.

use std::path::{Path, PathBuf};

use byo_kit::component::{Component, Manager, Package};

/// What makes and reads videos and most kinds of sound. The project itself only has its source code.
pub static FFMPEG: Component = Component {
    name: "ffmpeg",
    why: "This free program reads and makes videos and sound. It only runs while there is something for it to do.",
    from: "ffmpeg.org",
    license: "LGPL or GPL, depending on how it was built",
    size: "",
    download: None,
    packages: &[
        Package::new(Manager::Apt, "ffmpeg"),
        Package {
            manager: Manager::Dnf,
            name: "ffmpeg-free",
            note: "The one of RPM Fusion is called “ffmpeg”, and knows more formats.",
        },
        Package::new(Manager::Pacman, "ffmpeg"),
        Package::new(Manager::Zypper, "ffmpeg"),
        Package::new(Manager::Apk, "ffmpeg"),
        Package::new(Manager::Brew, "ffmpeg"),
        Package::new(Manager::Nix, "ffmpeg"),
    ],
};

/// Where a program is, if it is installed. Those that aren't started by a terminal don't find the
/// ones of Homebrew on macOS in `PATH`.
pub fn find(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let others: &[&str] = match cfg!(target_os = "macos") {
        true => &["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"],
        false => &[],
    };
    let others = others.iter().map(PathBuf::from);
    let mut folders = std::env::split_paths(&path)
        .filter(|f| f.is_absolute())
        .chain(others);
    folders.find_map(|folder| {
        let path = folder.join(name);
        is_program(&path).then_some(path)
    })
}

fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    let found = std::fs::metadata(path);
    found.is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
