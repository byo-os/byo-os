//! What is made of an app in the end: a folder, an app bundle, an APK, or something for a web server.

mod apk;
mod app_bundle;
mod folder;
mod web;

use std::path::{Path, PathBuf};

use crate::Result;
use crate::apps::App;
use crate::build::Look;
use crate::platforms::{Kind, Platform, Programs};
use crate::words::Words;

#[cfg(test)]
pub use apk::{list, manifest, names as names_for_android, number_of, project};
#[cfg(test)]
pub use app_bundle::{info, names, words};

/// Where files of the system are if nobody says so
pub const DATA_FOLDERS: &str = "/usr/local/share:/usr/share";

/// Where things belong in the folder of an app
pub struct Place {
    /// What people get, such as `Notes.app`
    pub bundle: PathBuf,
    pub programs: PathBuf,
    /// Programs find it next to their own folder, as in `/usr`.
    pub share: PathBuf,
    /// The configuration of the orchestrator
    pub config: PathBuf,
    /// If something else makes the bundle, the folder with all that goes into it
    pub source: Option<PathBuf>,
}

/// An app whose files are all where they belong
pub struct Made<'a> {
    pub root: &'a Path,
    pub platform: &'a Platform,
    pub place: &'a Place,
    pub app: &'a App,
    /// What it and its services make use of, in words of `[needs]`
    pub uses: &'a [String],
    pub look: Look,
    pub words: &'a Words,
    pub is_windows: bool,
    pub is_release: bool,
}

impl Place {
    /// `work` is for what isn't a part of the result.
    pub fn new(
        platform: &Platform,
        folder: &Path,
        work: &Path,
        app: &App,
        target: Option<&str>,
    ) -> Result<Self> {
        let has_many = platform.programs == Programs::Processes;
        Ok(match platform.bundle {
            Kind::Folder => folder::place(folder),
            Kind::AppBundle => app_bundle::place(folder, app, has_many),
            Kind::Web => web::place(folder),
            Kind::Apk => apk::place(platform, folder, work, app, target)?,
        })
    }
}

/// Write what is around the programs. Returns what starts it, in the folder of the app.
pub fn finish(made: &Made) -> Result<String> {
    match made.platform.bundle {
        Kind::Folder => folder::finish(made.place, made.app, made.is_windows),
        Kind::AppBundle => app_bundle::finish(made),
        Kind::Web => web::finish(made.place, made.app, made.look),
        Kind::Apk => apk::finish(made),
    }
}

/// A script that starts the orchestrator. `up` is the way from its folder to that with `share`.
fn script(up: &str, programs: &str, config: &str) -> String {
    format!(
        "#!/bin/sh\n\
         # Made by byo-native.\n\
         set -eu\n\
         here=$(cd \"$(dirname \"$0\")\" && pwd)\n\
         share=$(cd \"$here{up}\" && pwd)/share\n\
         export PATH=\"$here{programs}:$PATH\"\n\
         export BYO_CONFIG=\"$here{config}\"\n\
         export BYO_ASSETS=\"$share/byo-os/assets\"\n\
         export XDG_DATA_DIRS=\"$share:${{XDG_DATA_DIRS:-{DATA_FOLDERS}}}\"\n\
         exec byo-orchestrator \"$@\"\n"
    )
}

/// Write a file that can be started.
fn write_program(path: &Path, content: &str) -> Result<()> {
    crate::write(path, content)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(path, mode)
            .map_err(|e| format!("{} can’t be made a program: {e}", path.display()))?;
    }
    Ok(())
}
