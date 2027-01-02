//! `platforms/<name>/platform.toml`: what builds a platform, and what it has.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::Result;
use crate::apps::{App, folders, name_of};
use crate::build::Look;
use crate::words::Words;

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
    pub start: Vec<Vec<Part>>,
    /// If it isn't that of the computer which builds
    pub target: Option<String>,
    /// A toolchain of Rust, if it isn't the usual one
    pub toolchain: Option<String>,
    /// Folders that can be in different places. Each is a word for commands and so on, also for those after it.
    #[serde(default)]
    pub folder: Vec<Folder>,
    /// What `run` builds for, if it isn't always the same
    pub device: Option<Device>,
    /// Variables for cargo, and for what makes an app of what it has built
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub bundle: Kind,
    /// Where the icon of the app goes in what people get, as an `.ico` or `.icns`
    pub icon: Option<String>,
    /// More for the `Info.plist` of an app bundle
    #[serde(default)]
    pub info: toml::Table,
    /// The same, only for apps with a need
    #[serde(default)]
    pub info_with: BTreeMap<String, toml::Table>,
    /// Keys in there that say what an app wants something for
    #[serde(default)]
    pub reasons: BTreeMap<String, String>,
    /// What the system calls that an app with a need has to ask for
    #[serde(default)]
    pub permissions: BTreeMap<String, Vec<String>>,
    /// For an APK
    pub gradle: Option<Gradle>,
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
    /// Those of Android
    Apk,
}

impl Kind {
    /// Whether something of the system loads our code, instead of starting it
    pub fn is_library(self) -> bool {
        self == Self::Apk
    }
}

/// A word of a command in `start`
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Part {
    Word(String),
    /// Only there if the app gets arguments
    WithArguments(Vec<String>),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Folder {
    pub name: String,
    /// Those of the environment that say where it is
    #[serde(default)]
    pub variables: Vec<String>,
    /// Where it is otherwise. `~` is the folder of the user, and `*` any name.
    pub usual: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// A command that says what the one that is connected has
    pub ask: Vec<String>,
    /// The target of Rust for each answer
    pub targets: BTreeMap<String, String>,
}

/// What builds an APK. Paths are in our folder.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Gradle {
    pub version: String,
    /// The SHA-256 of `gradle-<version>-bin.zip`
    pub sum: String,
    /// Where the small program is that gets Gradle
    pub wrapper: String,
    pub wrapper_sum: String,
    /// The catalog with the versions of everything else
    pub versions: String,
    /// The module with the host
    pub host: String,
    /// The one in there that opens files and so on
    pub activity: String,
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

/// Something that has to be installed to build it. It is one of the first four.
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
    /// A folder, with words as in commands
    pub folder: Option<String>,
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

    /// What the system calls a target of Rust, such as `x86_64`
    pub fn name_of_target(&self, target: &str) -> Option<&str> {
        let all = self.device.iter().flat_map(|d| &d.targets);
        all.into_iter()
            .find(|(_, one)| *one == target)
            .map(|(name, _)| name.as_str())
    }

    /// Have a command use the right version of Rust.
    pub fn prepare(&self, command: &mut std::process::Command, words: &Words) {
        command.envs(self.env.iter().map(|(key, text)| (key, words.fill(text))));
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
