//! `platforms/platforms.toml`: what all platforms have in common.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::Result;
use crate::apps::App;

pub const FILE: &str = "platforms/platforms.toml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Common {
    /// The services that every app has
    pub every: Vec<String>,
    /// Needs that people are asked for by the platform
    pub asks: Vec<String>,
    /// Those that others can't do without
    pub with: BTreeMap<String, Vec<String>>,
    /// What they make use of if the platform has it
    pub uses: BTreeMap<String, Vec<String>>,
    /// What they are told if they are only there for one app
    pub args: BTreeMap<String, Vec<String>>,
    /// What an app can need, and what that is
    pub needs: BTreeMap<String, String>,
    pub data: Vec<Data>,
}

/// Files that programs look for
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Data {
    pub from: String,
    pub to: String,
    /// Only with this one
    pub service: Option<String>,
    /// Only for apps with this in `data`
    #[serde(rename = "for")]
    pub used_for: Option<String>,
    /// The platforms that it is for, if not all
    #[serde(default)]
    pub only: Vec<String>,
    /// Platforms that have no use for it
    #[serde(default)]
    pub without: Vec<String>,
}

impl Common {
    pub fn read(root: &Path) -> Result<Self> {
        crate::parse(&root.join(FILE))
    }

    /// All services for an app, each once, without those that the platform does itself
    pub fn services(&self, app: &App, without: &[String]) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let mut next: Vec<&String> = self.every.iter().chain(&app.services).collect();
        while let Some(name) = next.pop() {
            if found.contains(name) || without.contains(name) {
                continue;
            }
            found.push(name.clone());
            next.extend(self.with.get(name).into_iter().flatten());
        }
        found.sort();
        found
    }

    /// What an app needs, and what its services make use of
    pub fn uses<'a>(
        &'a self,
        app: &'a App,
        services: &'a [String],
    ) -> impl Iterator<Item = &'a String> {
        let used = services.iter().filter_map(|s| self.uses.get(s)).flatten();
        app.needs.iter().chain(used)
    }

    /// The files for an app with these services on a platform
    pub fn data<'a>(
        &'a self,
        app: &App,
        services: &[String],
        platform: &str,
    ) -> impl Iterator<Item = &'a Data> {
        self.data.iter().filter(move |data| {
            let has_service = data.service.as_ref().is_none_or(|s| services.contains(s));
            let is_used = data.used_for.as_ref().is_none_or(|f| app.data.contains(f));
            let is_for = data.only.is_empty() || data.only.iter().any(|p| p == platform);
            has_service && is_used && is_for && data.without.iter().all(|p| p != platform)
        })
    }
}
