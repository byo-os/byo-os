//! Configuration loading for the orchestrator.
//!
//! Reads a TOML config file describing which processes to spawn.

use std::collections::BTreeMap;

use serde::Deserialize;
use std::path::{Path, PathBuf};

use crate::firewall::{Firewall, Profiles};
use crate::permissions::App;

/// Top-level config.
#[derive(Debug, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub attach: Attach,
    #[serde(flatten)]
    pub firewall: Firewall,
    pub process: Vec<ProcessConfig>,
}

/// A file in a folder such as `/etc/byo-os/system.d`, which changes the configuration without being a copy of all of it
#[derive(Debug, Deserialize)]
struct Extra {
    /// Names of processes that don't run
    #[serde(default)]
    remove: Vec<String>,
    /// One with the name of another one takes its place, and others come after them.
    #[serde(default)]
    process: Vec<ProcessConfig>,
    #[serde(flatten)]
    firewall: Firewall,
}

/// Whether programs can attach themselves, see `attach.rs`, or the profiles that they have then
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Attach {
    May(bool),
    With(Profiles),
}

impl Default for Attach {
    fn default() -> Self {
        Self::May(true)
    }
}

impl Attach {
    pub fn profiles(&self) -> Option<Profiles> {
        match self {
            Self::May(may) => may.then(Profiles::default),
            Self::With(profiles) => Some(profiles.clone()),
        }
    }
}

/// A process to spawn and manage.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ProcessConfig {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// It also gets what the orchestrator itself was started with, as a session for one app does.
    #[serde(default)]
    pub takes_arguments: bool,
    /// Start it again if it crashes, or stops responding. It stays closed if it ends by
    /// itself.
    #[serde(default = "yes")]
    pub restart: bool,
    /// Nothing works without it. If it ends or keeps crashing, everything does.
    #[serde(default)]
    pub essential: bool,
    /// People can see what it writes for them, see `console.rs`.
    #[serde(skip)]
    pub has_console: bool,
    /// What it may do to others, see `firewall.rs`: lists of rules, and rules of its own that
    /// come before those.
    #[serde(default)]
    pub profile: Profiles,
    #[serde(default)]
    pub rules: Vec<String>,
    /// The folder to start it in, if not that of the orchestrator.
    #[serde(default)]
    pub folder: Option<String>,
    /// Variables that only this one gets.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// It doesn't use the protocol. What it writes to stdout goes to the log.
    #[serde(default)]
    pub foreign: bool,
    /// The name of its sandbox, see `SANDBOX.md`.
    #[serde(default)]
    pub sandbox: Option<String>,
    /// It only gets the time of the processor and disks that others leave.
    #[serde(skip)]
    pub is_background: bool,
    /// If someone has started it, instead of the configuration
    #[serde(skip)]
    pub app: Option<App>,
}

fn yes() -> bool {
    true
}

impl Config {
    /// Load config from a TOML file.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let content = std::fs::read_to_string(path).map_err(ConfigError::Io)?;
        Self::parse(&content)
    }

    /// Load what is in these folders, too: `*.toml`, in the order of their names. If there are two of one name, only that in the last
    /// folder counts, so an empty one turns another one off.
    pub fn add_folders(&mut self, folders: &[PathBuf]) -> Result<(), ConfigError> {
        let mut files = BTreeMap::new();
        for entry in folders.iter().filter_map(|f| f.read_dir().ok()).flatten() {
            let path = entry.map_err(ConfigError::Io)?.path();
            if path.extension().is_some_and(|e| e == "toml") {
                files.insert(path.file_name().map(ToOwned::to_owned), path);
            }
        }
        for path in files.into_values() {
            let content = std::fs::read_to_string(&path).map_err(ConfigError::Io)?;
            let added = self.add(&content);
            added.map_err(|e| ConfigError::In(path, Box::new(e)))?;
        }
        Ok(())
    }

    fn add(&mut self, content: &str) -> Result<(), ConfigError> {
        let extra: Extra = toml::from_str(content).map_err(ConfigError::Toml)?;
        self.process.retain(|p| !extra.remove.contains(&p.name));
        for process in extra.process {
            match self.process.iter_mut().find(|p| p.name == process.name) {
                Some(there) => *there = process,
                None => self.process.push(process),
            }
        }
        self.firewall = std::mem::take(&mut self.firewall).with(extra.firewall);
        self.check()
    }

    /// Give these to the process that takes them. Without one, they come back.
    pub fn pass_arguments(&mut self, arguments: Vec<String>) -> Vec<String> {
        match self.process.iter_mut().find(|p| p.takes_arguments) {
            Some(process) => process.args.extend(arguments),
            None => return arguments,
        }
        Vec::new()
    }

    /// Parse config from a TOML string.
    pub fn parse(content: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(content).map_err(ConfigError::Toml)?;
        config.check()?;
        Ok(config)
    }

    fn check(&self) -> Result<(), ConfigError> {
        let firewall = Firewall::built_in().with(self.firewall.clone());
        firewall.check().map_err(ConfigError::Rule)?;
        for process in &self.process {
            let access = firewall.access(&process.name, &process.rules, &process.profile);
            access.map_err(|e| ConfigError::Rule(format!("{}: {e}", process.name)))?;
            if let Some(name) = &process.sandbox
                && firewall.sandbox(name).is_none()
            {
                let why = format!("{}: there is no sandbox '{name}'", process.name);
                return Err(ConfigError::Rule(why));
            }
        }
        if let Some(profiles) = self.attach.profiles() {
            let access = firewall.access("attached", &[], &profiles);
            access.map_err(ConfigError::Rule)?;
        }
        // These are objects of the orchestrator, as processes are by their names.
        let reserved = ["orchestrator", crate::session::SESSION];
        match self
            .process
            .iter()
            .find(|p| reserved.contains(&p.name.as_str()) || p.name.starts_with("attached-"))
        {
            Some(process) => Err(ConfigError::Reserved(process.name.clone())),
            None => Ok(()),
        }
    }
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Toml(toml::de::Error),
    Reserved(String),
    /// What is wrong in another file
    In(PathBuf, Box<ConfigError>),
    /// A mistake in what programs may do
    Rule(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Io(e) => write!(f, "config IO error: {e}"),
            ConfigError::Toml(e) => write!(f, "config parse error: {e}"),
            ConfigError::Rule(e) => write!(f, "{e}"),
            ConfigError::In(path, e) => write!(f, "{}: {e}", path.display()),
            ConfigError::Reserved(name) => write!(f, "no process can be called '{name}'"),
        }
    }
}

impl std::error::Error for ConfigError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_basic_config() {
        let toml = r#"
            [[process]]
            name = "compositor"
            command = "byo-compositor"

            [[process]]
            name = "controls"
            command = "byo-controls"
        "#;
        let config = Config::parse(toml).unwrap();
        assert_eq!(config.process.len(), 2);
        assert_eq!(config.process[0].name, "compositor");
        assert_eq!(config.process[0].command, "byo-compositor");
        assert!(config.process[0].args.is_empty());
        assert_eq!(config.process[1].name, "controls");
        assert!(config.process[0].restart && !config.process[0].essential);
    }

    #[test]
    fn arguments_are_for_one_process() {
        let one = "[[process]]\nname = \"a\"\ncommand = \"a\"\n";
        let given = || vec!["/notes".to_owned()];
        let mut config = Config::parse(one).unwrap();
        assert_eq!(config.pass_arguments(given()), given());
        let taking = format!("{one}args = [\"-x\"]\ntakes-arguments = true");
        let mut config = Config::parse(&taking).unwrap();
        assert!(config.pass_arguments(given()).is_empty());
        assert_eq!(config.process[0].args, ["-x", "/notes"]);
    }

    #[test]
    fn parse_with_args() {
        let toml = r#"
            [[process]]
            name = "compositor"
            command = "byo-compositor"
            args = ["--fullscreen", "--scale=2"]
        "#;
        let config = Config::parse(toml).unwrap();
        assert_eq!(config.process[0].args, vec!["--fullscreen", "--scale=2"]);
    }

    #[test]
    fn parse_empty_process_list() {
        let toml = "process = []\n";
        let config = Config::parse(toml).unwrap();
        assert!(config.process.is_empty());
    }

    #[test]
    fn parse_invalid_toml() {
        assert!(Config::parse("not valid toml [[[").is_err());
    }

    #[test]
    fn rules() {
        let process = "[[process]]\nname = 'a'\ncommand = 'a'\n";
        for good in [
            "",
            "profile = 'input'\nrules = ['allow start foot']",
            "sandbox = 'small'",
            "[permission.x]\ncovers = ['observe org.x.Map']",
            "[sandbox.x]\nread = ['/a']\n[[match]]\nprocess = 'app-a'\nsandbox = 'x'",
            "[profile.x]\nrules = ['deny all']\n[[match]]\nprocess = 'app-*'\nprofile = 'x'",
        ] {
            Config::parse(&(process.to_owned() + good)).unwrap();
        }
        for bad in [
            "profile = 'x'",
            "rules = ['allow']",
            "can-start = true",
            "sandbox = 'x'",
            "[permission.x]\ncovers = ['dance']",
            "[[match]]\nprocess = 'app-a'\nsandbox = 'x'",
        ] {
            assert!(Config::parse(&(process.to_owned() + bad)).is_err(), "{bad}");
        }
        let attach = |value: &str| Config::parse(&format!("attach = {value}\n{process}"));
        assert!(attach("false").unwrap().attach.profiles().is_none());
        assert!(attach("'screen'").unwrap().attach.profiles().is_some());
        assert!(attach("'x'").is_err());
        Config::parse(include_str!("../../boot/system.toml")).unwrap();
    }

    #[test]
    fn folders_with_more() {
        let root = std::env::temp_dir().join(format!("byo-config-{}", std::process::id()));
        let folders = ["a", "b"].map(|f| root.join(f));
        folders
            .iter()
            .for_each(|f| std::fs::create_dir_all(f).unwrap());
        let write = |folder: usize, name: &str, text: &str| {
            std::fs::write(folders[folder].join(name), text).unwrap();
        };
        let base =
            "[[process]]\nname = 'a'\ncommand = 'a'\n[[process]]\nname = 'b'\ncommand = 'b'\n";
        let load = || {
            let mut config = Config::parse(base).unwrap();
            config.add_folders(&folders).map(|()| {
                let all = config.process.iter();
                let all: Vec<String> = all.map(|p| format!("{}={}", p.name, p.command)).collect();
                all.join(" ")
            })
        };
        assert_eq!(load().unwrap(), "a=a b=b");
        write(
            0,
            "10-x.toml",
            "remove = ['a']\n[[process]]\nname = 'c'\ncommand = 'c'",
        );
        write(
            1,
            "20-y.toml",
            "[[process]]\nname = 'b'\ncommand = 'other'\nprofile = 'x'\n[profile.x]\nrules = ['deny all']",
        );
        write(1, "notes.txt", "[[");
        assert_eq!(load().unwrap(), "b=other c=c");
        // That of the last folder counts.
        write(1, "10-x.toml", "");
        assert_eq!(load().unwrap(), "a=a b=other");
        write(
            1,
            "30-z.toml",
            "[[process]]\nname = 'd'\ncommand = 'd'\nprofile = 'nobody-knows'",
        );
        assert!(load().unwrap_err().to_string().contains("30-z.toml"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parse_missing_required_field() {
        let toml = r#"
            [[process]]
            name = "compositor"
        "#;
        assert!(Config::parse(toml).is_err());
    }

    #[test]
    fn parse_system_toml() {
        let content = include_str!("../config/system.toml");
        let config = Config::parse(content).unwrap();
        assert!(config.process.len() >= 2);
        assert_eq!(config.process[0].name, "compositor");
        let names: Vec<&str> = config.process.iter().map(|p| p.name.as_str()).collect();
        assert!(
            names.contains(&"controls"),
            "config should contain controls process"
        );
    }
}
