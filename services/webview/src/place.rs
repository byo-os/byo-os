//! Whose pages know each other. Each place has an engine of its own, with its own processes, cookies and settings.

use std::io;
use std::path::{Path, PathBuf};

/// What folders for a while are called, with the number of our process
const TEMPORARY: &str = "byo-webview";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    /// The pages of an app, which keep what they store
    Own(String),
    /// Those of an app that keep nothing
    Private(String),
    /// Documents that someone has sent. They have no scripts, and no network either, unless there may be pictures.
    Document { client: String, has_remote: bool },
}

impl Place {
    pub fn is_document(&self) -> bool {
        matches!(self, Self::Document { .. })
    }

    pub fn keeps(&self) -> bool {
        matches!(self, Self::Own(_))
    }

    pub fn has_network(&self) -> bool {
        !matches!(
            self,
            Self::Document {
                has_remote: false,
                ..
            }
        )
    }

    /// Where what is stored is, if it is kept. `data` is the folder for all apps.
    pub fn folder(&self, data: &Path) -> Option<PathBuf> {
        match self {
            Self::Own(client) => Some(folder_of(client, data)),
            _ => None,
        }
    }
}

/// Where an app has its own, by the name of its process
pub fn folder_of(client: &str, data: &Path) -> PathBuf {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    let name: String = client
        .chars()
        .map(|c| if is_fine(c) { c } else { '_' })
        .collect();
    data.join(name)
}

/// Where the folders of all apps are
pub fn data_folder() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    data.filter(|d| d.is_absolute())
        .unwrap_or_else(|| byo_kit::folders::home().join(".local/share"))
        .join("byo-os/webview")
}

/// What is there is gone when the computer is turned off, if the system has such a folder.
fn runtime() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    runtime
        .filter(|r| r.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

/// A new folder that nobody else can look into
pub fn temporary(number: u64) -> io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let path = runtime().join(format!("{TEMPORARY}-{}-{number}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&path)?;
    Ok(path)
}

/// The process that made such a folder
fn owner(name: &str) -> Option<i32> {
    let rest = name.strip_prefix(TEMPORARY)?.strip_prefix('-')?;
    let (process, _) = rest.split_once('-')?;
    process.parse().ok().filter(|p| *p > 0)
}

/// Remove the folders of processes that have crashed.
pub fn tidy() {
    for entry in std::fs::read_dir(runtime()).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(process) = name.to_str().and_then(owner) else {
            continue;
        };
        // SAFETY: Signal 0 does nothing, it only says whether there is such a process.
        let is_gone = unsafe { libc::kill(process, 0) } == -1
            && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if is_gone && let Err(error) = std::fs::remove_dir_all(entry.path()) {
            tracing::warn!("can't remove {}: {error}", entry.path().display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_has_their_own() {
        let data = Path::new("/d");
        let own = |client: &str| Place::Own(client.into()).folder(data);
        assert_eq!(own("app-a_b"), Some("/d/app-a_b".into()));
        assert_eq!(own("../x"), Some("/d/___x".into()));
        assert_eq!(Place::Private("a".into()).folder(data), None);
        let document = |has_remote| Place::Document {
            client: "mail".into(),
            has_remote,
        };
        assert!(!document(false).has_network() && document(true).has_network());
        assert_eq!(document(true).folder(data), None);
        assert_eq!(owner("byo-webview-12-3"), Some(12));
        assert_eq!(owner("byo-webview-x"), None);
    }
}
