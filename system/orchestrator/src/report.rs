//! The answer to `?rules`: everything that there is to know about who may do what, in TOML. The app
//! `byo-rules` reads it with the same types.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::firewall::{Firewall, Profile};
use crate::people::Own;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Report {
    /// Changes have to say which one they were made from.
    pub revision: u64,
    /// Nothing is refused, only written to the log.
    pub log_only: bool,
    /// The rules of people don't count until the next start.
    pub is_safe: bool,
    /// Where they are
    pub file: String,
    /// What is wrong with the file, if something is
    pub trouble: String,
    /// Types that something has or handles now
    pub types: Vec<String>,
    /// What is wrong with each in `rule`, or nothing
    pub mistakes: Vec<String>,
    pub sets: BTreeMap<String, String>,
    /// Those of people, in order
    pub rule: Vec<Own>,
    pub program: Vec<Runs>,
    pub profile: Vec<ProfileRules>,
}

/// A process, or one that could be
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Runs {
    pub name: String,
    /// If it was started as an app: the name without a number, and where the program is
    pub app: String,
    pub program: String,
    pub is_running: bool,
    /// It is in `system.toml`.
    pub is_configured: bool,
    pub is_ours: bool,
    /// Rules of people take nothing away from it.
    pub is_kept: bool,
    /// Its profiles, in the order in which their rules come
    pub profiles: Vec<String>,
    /// Those of them that it has because of its name
    pub matched: Vec<String>,
    /// Those that `system.toml` has only for this one
    pub rules: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct ProfileRules {
    pub name: String,
    /// The profiles whose rules come before its own
    pub include: Vec<String>,
    pub rules: Vec<String>,
}

impl Report {
    pub fn read(content: &str) -> Result<Self, String> {
        toml::from_str(content).map_err(|e| e.message().to_owned())
    }

    /// What checks rules in the same way as the orchestrator does
    pub fn firewall(&self) -> Firewall {
        let profiles = self.profile.iter().map(|p| {
            let profile = Profile {
                include: p.include.clone(),
                rules: p.rules.clone(),
            };
            (p.name.clone(), profile)
        });
        Firewall::built_in().with_names(self.sets.clone(), profiles.collect())
    }
}
