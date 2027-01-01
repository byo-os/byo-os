//! `platforms/<name>/platform.toml`: what builds a platform, and what it has.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::Result;
use crate::apps::{App, folders, name_of};
use crate::build::Look;

const FILE: &str = "platform.toml";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Platform {
    /// The name of its folder in `platforms`
    #[serde(skip)]
    pub name: String,
    pub title: String,
    /// The systems that can build for it, as Rust calls them: `linux`, `macos` and `windows`
    pub builds_on: Vec<String>,
    /// Those that can start what was built, as if it was any program of theirs
    pub runs_on: Vec<String>,
    /// How to start it elsewhere, one command after the other
    #[serde(default)]
    pub start: Vec<Vec<String>>,
    /// If it isn't that of the computer which builds
    pub target: Option<String>,
    /// A toolchain of Rust, if it isn't the usual one
    pub toolchain: Option<String>,
    /// Variables for cargo
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub bundle: Kind,
    /// Where the icon of the app goes in what people get, as an `.ico` or `.icns`
    pub icon: Option<String>,
    /// More for the `Info.plist` of an app bundle
    #[serde(default)]
    pub info: toml::Table,
    /// Keys in there that say what an app wants something for
    #[serde(default)]
    pub reasons: BTreeMap<String, String>,
    pub programs: Programs,
    /// The looks that it has, the usual one first
    pub looks: Vec<Look>,
    /// What there is of what apps need
    pub provides: Vec<String>,
    /// Why the rest isn't there
    pub lacks: BTreeMap<String, String>,
    /// Services that it does itself
    #[serde(default)]
    pub without: Vec<String>,
    pub host: Host,
    /// Commands around that of cargo
    #[serde(default)]
    pub step: Vec<Step>,
    /// More files, with places in the folder of the app
    #[serde(default)]
    pub file: Vec<File>,
    #[serde(default)]
    pub requires: Vec<Requirement>,
}

/// What is made of an app
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Folder,
    /// Those of Apple
    AppBundle,
    Web,
}

/// Whether one program can start others there
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Programs {
    Processes,
    /// All are threads of one, see “One process” in `PLATFORMS.md`.
    Threads,
}

/// What draws
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Host {
    /// The crate, unless a step makes it. With threads, it is a library with `run`, see `TOOL.md`.
    pub package: Option<String>,
    /// What it is called when it is started, unless all are threads of one program
    #[serde(default)]
    pub program: String,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub args: Vec<String>,
    /// Where a step has put the program, if it isn't from cargo
    pub made: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub run: Vec<String>,
    /// In which folder of ours
    #[serde(rename = "in", default)]
    pub folder: String,
    /// Only once cargo is done
    #[serde(default)]
    pub after: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub from: String,
    pub to: String,
}

/// Something that has to be installed to build it. It is one of the first three.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    /// What people call it
    pub name: String,
    pub program: Option<String>,
    /// A library, as pkg-config calls it
    pub library: Option<String>,
    /// A target of Rust
    pub target: Option<String>,
    /// The oldest version of a library that is new enough
    pub version: Option<String>,
    /// Only on this system
    pub on: Option<String>,
    /// What it is called for a package manager, or in `any`, what else to do
    #[serde(default)]
    pub get: BTreeMap<String, String>,
}

/// Why an app isn't there
#[derive(Debug, PartialEq)]
pub struct Lack<'a> {
    pub need: &'a str,
    pub reason: &'a str,
}

impl Platform {
    pub fn lacks_for<'a>(&'a self, app: &'a App) -> Vec<Lack<'a>> {
        let missing = app.needs.iter().filter(|n| !self.provides.contains(n));
        let reason = |need: &String| self.lacks.get(need).map_or("", String::as_str);
        let lacks = missing.map(|need| Lack {
            need,
            reason: reason(need),
        });
        lacks.collect()
    }

    pub fn builds_here(&self) -> bool {
        self.builds_on.iter().any(|on| on == std::env::consts::OS)
    }

    pub fn runs_here(&self) -> bool {
        self.runs_on.iter().any(|on| on == std::env::consts::OS)
    }

    /// Have a command use the right version of Rust.
    pub fn prepare(&self, command: &mut std::process::Command) {
        command.envs(&self.env);
        if let Some(name) = &self.toolchain {
            command.env("RUSTUP_TOOLCHAIN", name);
        }
    }

    /// Whether its programs are for Windows
    pub fn is_windows(&self, target: Option<&str>) -> bool {
        target.map_or(cfg!(windows), |t| t.contains("-windows-"))
    }
}

pub fn read_all(root: &Path) -> Result<Vec<Platform>> {
    let mut all = Vec::new();
    for folder in folders(&root.join("platforms"))? {
        let file = folder.join(FILE);
        if file.is_file() {
            let mut platform: Platform = crate::parse(&file)?;
            platform.name = name_of(&folder);
            all.push(platform);
        }
    }
    Ok(all)
}
