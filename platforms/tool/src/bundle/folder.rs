//! A folder that can be anywhere, with `bin`, `share`, and a script that starts it.

use std::path::Path;

use super::{Place, script, write_program};
use crate::Result;
use crate::apps::App;

pub fn place(folder: &Path) -> Place {
    Place {
        bundle: folder.to_owned(),
        programs: folder.join("bin"),
        share: folder.join("share"),
        config: folder.to_owned(),
        source: None,
    }
}

pub fn finish(place: &Place, app: &App, is_windows: bool) -> Result<String> {
    if !is_windows {
        let script = script("", "/bin", "/system.toml");
        write_program(&place.bundle.join(&app.folder), &script)?;
        return Ok(app.folder.clone());
    }
    let start = format!("{}.cmd", app.folder);
    let lines = [
        "@echo off",
        "rem Made by byo-native.",
        "setlocal",
        "set \"PATH=%~dp0bin;%PATH%\"",
        "set \"BYO_CONFIG=%~dp0system.toml\"",
        "set \"BYO_ASSETS=%~dp0share\\byo-os\\assets\"",
        "start \"\" /b \"%~dp0bin\\byo-orchestrator.exe\" %*",
        "",
    ];
    crate::write(&place.bundle.join(&start), lines.join("\r\n"))?;
    Ok(start)
}
