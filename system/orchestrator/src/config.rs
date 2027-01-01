//! Configuration loading for the orchestrator.
//!
//! Reads a TOML config file describing which processes to spawn.

use std::collections::BTreeMap;

use serde::Deserialize;
use std::path::Path;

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
        let firewall = Firewall::built_in().with(config.firewall.clone());
        firewall.check().map_err(ConfigError::Rule)?;
        for process in &config.process {
            let access = firewall.access(&process.name, &process.rules, &process.profile);
            access.map_err(|e| ConfigError::Rule(format!("{}: {e}", process.name)))?;
            if let Some(name) = &process.sandbox
                && firewall.sandbox(name).is_none()
            {
                let why = format!("{}: there is no sandbox '{name}'", process.name);
                return Err(ConfigError::Rule(why));
            }
        }
        if let Some(profiles) = config.attach.profiles() {
            let access = firewall.access("attached", &[], &profiles);
            access.map_err(ConfigError::Rule)?;
        }
        // These are objects of the orchestrator, as processes are by their names.
        let reserved = ["orchestrator", crate::session::SESSION];
        match config
            .process
            .iter()
            .find(|p| reserved.contains(&p.name.as_str()) || p.name.starts_with("attached-"))
        {
            Some(process) => Err(ConfigError::Reserved(process.name.clone())),
            None => Ok(config),
        }
    }
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Toml(toml::de::Error),
    Reserved(String),
    /// A mistake in what programs may do
    Rule(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Io(e) => write!(f, "config IO error: {e}"),
            ConfigError::Toml(e) => write!(f, "config parse error: {e}"),
            ConfigError::Rule(e) => write!(f, "{e}"),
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
