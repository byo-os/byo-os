//! Whose pages know each other. Each place has an engine of its own, with its own processes, cookies and settings.

use std::path::{Path, PathBuf};

/// What folders for a while are called
pub const TEMPORARY: &str = "byo-webview";

/// How long the path of a folder can be, in bytes. The engine has a socket in `runtime/Ladybird.socket` there, and paths of
/// those have less than 104 on a Mac, and 108 on Linux.
const LONGEST: usize = 78;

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
    let folder = data.join(&name);
    if folder.as_os_str().len() <= LONGEST {
        return folder;
    }
    // Apps from websites with long names
    let start: String = name.chars().take(20).collect();
    data.join(format!("{start}-{:08x}", hash(client)))
}

/// FNV-1a, which is always the same
fn hash(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// Where the folders of all apps are
pub fn data_folder() -> PathBuf {
    byo_kit::folders::data().join("byo-os/webview")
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
        // The socket in it still has to fit.
        let data = Path::new("/home/someone/.local/share/byo-os/webview");
        let site = |end: &str| format!("app-org.byo.WebApp.a-long-name.example.org_{end}");
        let folder = folder_of(&site("857bd13a"), data);
        let folder = folder.to_str().unwrap();
        assert!(folder.contains("/app-org_byo_WebApp_") && folder.len() <= LONGEST);
        assert_ne!(folder_of(&site("857bd13b"), data), Path::new(folder));
        assert_eq!(Place::Private("a".into()).folder(data), None);
        let document = |has_remote| Place::Document {
            client: "mail".into(),
            has_remote,
        };
        assert!(!document(false).has_network() && document(true).has_network());
        assert_eq!(document(true).folder(data), None);
    }
}
