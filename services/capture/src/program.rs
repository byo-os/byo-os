//! Programs of others that we use.

use std::path::{Path, PathBuf};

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
