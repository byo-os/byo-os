//! A small extension of ours in the engine, which gives pages the [style sheet](crate::style) of the desktop.
//!
//! The engine has no message for user styles, but it takes them from extensions. This one isn't in private pages.

use std::io;
use std::path::{Path, PathBuf};

use crate::theme::Look;

const FILES: [(&str, &str); 2] = [
    ("manifest.json", include_str!("../extension/manifest.json")),
    ("background.js", include_str!("../extension/background.js")),
];

/// The key in the manifest. Nobody has to press it, and pages still get it: the engine only looks at keys of extensions
/// if it is told about them, and this is how it hears that there is another style sheet.
pub const SIGNAL: &str = "Ctrl+Shift+F12";

/// Where it is. The engine knows it by its folder, so that has to stay the same for a profile.
#[derive(Debug, Clone)]
pub struct Extension {
    folder: PathBuf,
}

impl Extension {
    /// Writes it into the folder of a profile, before the engine starts.
    pub fn write(profile: &Path, sheet: &str) -> io::Result<Self> {
        let folder = profile.join("byo-extension");
        std::fs::create_dir_all(&folder)?;
        for (name, content) in FILES {
            std::fs::write(folder.join(name), content)?;
        }
        let extension = Self { folder };
        extension.set_sheet(sheet)?;
        Ok(extension)
    }

    /// The same for what the desktop looks like. Pages can do without it.
    pub fn try_write(profile: &Path, look: &Look) -> Option<Self> {
        Self::write(profile, &look.sheet())
            .map_err(|error| tracing::warn!("pages can't look like the desktop: {error}"))
            .ok()
    }

    /// The engine never sees half of it.
    pub fn set_sheet(&self, sheet: &str) -> io::Result<()> {
        let new = self.folder.join("style.new");
        std::fs::write(&new, sheet)?;
        std::fs::rename(new, self.folder.join("style.css"))
    }

    pub fn argument(&self) -> String {
        format!("--load-extension={}", self.folder.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_written_and_changed() {
        let profile = std::env::temp_dir().join(format!("byo-extension-{}", std::process::id()));
        let extension = Extension::write(&profile, "a{}").unwrap();
        extension.set_sheet("b{}").unwrap();
        let folder = profile.join("byo-extension");
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
        assert_eq!(read("style.css"), "b{}");
        assert!(read("manifest.json").contains(SIGNAL));
        assert!(extension.argument().ends_with("/byo-extension"));
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn it_is_never_in_private_pages() {
        assert!(FILES[0].1.contains("\"incognito\": \"not_allowed\""));
    }
}
