//! What can be set, in the domain `torrents`, and how Transmission calls it.

use std::path::PathBuf;

use byo_kit::folders;
use serde_json::{Value, json};

pub const DOMAIN: &str = "torrents";

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// Empty for the usual one
    folder: String,
    /// In kilobytes per second, 0 for no limit
    pub down: u32,
    pub up: u32,
    /// How many times as much is sent as was received, 0 for no limit
    pub ratio: f64,
    /// How many download and seed at once, 0 for no limit
    pub downloads: u32,
    pub seeds: u32,
    pub opens_port: bool,
    pub finds_others: bool,
    pub is_encrypted: bool,
    pub notifies: bool,
}

/// Names and defaults
pub const KEYS: [(&str, &str); 10] = [
    ("folder", ""),
    ("down", "0"),
    ("up", "0"),
    ("ratio", "2"),
    ("downloads", "5"),
    ("seeds", "10"),
    ("open-port", "true"),
    ("find-others", "true"),
    ("only-encrypted", "false"),
    ("notify", "true"),
];

impl Default for Options {
    fn default() -> Self {
        let mut options = Self {
            folder: String::new(),
            down: 0,
            up: 0,
            ratio: 0.0,
            downloads: 0,
            seeds: 0,
            opens_port: false,
            finds_others: false,
            is_encrypted: false,
            notifies: false,
        };
        for (key, value) in KEYS {
            options.set(key, value);
        }
        options
    }
}

impl Options {
    /// Returns whether Transmission has to know about it. What makes no sense changes nothing.
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        let old = self.clone();
        let is_on = value == "true";
        let number = |old: u32| value.parse().unwrap_or(old);
        match key {
            "folder" => value.trim().clone_into(&mut self.folder),
            "down" => self.down = number(self.down),
            "up" => self.up = number(self.up),
            "ratio" => {
                let ratio = value
                    .parse()
                    .ok()
                    .filter(|r: &f64| (0.0..=1000.0).contains(r));
                self.ratio = ratio.unwrap_or(self.ratio);
            }
            "downloads" => self.downloads = number(self.downloads),
            "seeds" => self.seeds = number(self.seeds),
            "open-port" => self.opens_port = is_on,
            "find-others" => self.finds_others = is_on,
            "only-encrypted" => self.is_encrypted = is_on,
            "notify" => {
                self.notifies = is_on;
                return false;
            }
            _ => {}
        }
        *self != old
    }

    pub fn folder(&self) -> PathBuf {
        let home = folders::home();
        match self.folder.strip_prefix("~") {
            Some("") => home,
            Some(rest) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
            _ if self.folder.starts_with('/') => PathBuf::from(&self.folder),
            _ => {
                let special = folders::special().into_iter();
                let found = special.filter(|(_, role)| *role == "downloads");
                let mut found = found.map(|(path, _)| path);
                found.next().unwrap_or_else(|| home.join("Downloads"))
            }
        }
    }

    /// For `session-set`
    pub fn to_session(&self) -> Value {
        json!({
            "download-dir": self.folder().to_string_lossy(),
            "speed-limit-down": self.down,
            "speed-limit-down-enabled": self.down > 0,
            "speed-limit-up": self.up,
            "speed-limit-up-enabled": self.up > 0,
            "seedRatioLimit": self.ratio,
            "seedRatioLimited": self.ratio > 0.0,
            "download-queue-size": self.downloads.max(1),
            "download-queue-enabled": self.downloads > 0,
            "seed-queue-size": self.seeds.max(1),
            "seed-queue-enabled": self.seeds > 0,
            "port-forwarding-enabled": self.opens_port,
            "dht-enabled": self.finds_others,
            "pex-enabled": self.finds_others,
            "lpd-enabled": self.finds_others,
            "encryption": if self.is_encrypted { "required" } else { "preferred" },
        })
    }

    /// The same for its file with settings, where some have other names
    pub fn to_file(&self) -> Value {
        let mut all = self.to_session();
        all["ratio-limit"] = all["seedRatioLimit"].take();
        all["ratio-limit-enabled"] = all["seedRatioLimited"].take();
        all["encryption"] = json!(if self.is_encrypted { 2 } else { 1 });
        if let Some(all) = all.as_object_mut() {
            all.retain(|_, value| !value.is_null());
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_has_all() {
        let all = byo_kit::settings::Settings::new(
            byo_kit::here!(),
            DOMAIN,
            "",
            "",
            &crate::settings::CARDS,
        );
        assert!(KEYS.iter().all(|(key, value)| all.get(key) == *value));
        let shown = crate::settings::CARDS.iter().map(|c| c.settings.len());
        assert_eq!(shown.sum::<usize>(), KEYS.len());
    }

    #[test]
    fn limits() {
        let mut options = Options::default();
        assert_eq!(options.ratio, 2.0);
        assert!(options.set("down", "500"));
        assert!(!options.set("down", "500"));
        assert!(!options.set("down", "-3"));
        assert!(!options.set("ratio", "NaN"));
        assert!(options.set("downloads", "0"));
        assert!(!options.set("notify", "false"));
        let session = options.to_session();
        assert_eq!(session["speed-limit-down"], 500);
        assert_eq!(session["speed-limit-down-enabled"], true);
        assert_eq!(session["speed-limit-up-enabled"], false);
        assert_eq!(session["download-queue-enabled"], false);
        assert_eq!(session["encryption"], "preferred");
        let file = options.to_file();
        assert_eq!(file["ratio-limit"], 2.0);
        assert_eq!(file["encryption"], 1);
        assert!(file.get("seedRatioLimit").is_none());
    }

    #[test]
    fn folders() {
        let mut options = Options::default();
        assert!(options.folder().is_absolute());
        options.set("folder", "/data/torrents");
        assert_eq!(options.folder(), PathBuf::from("/data/torrents"));
        options.set("folder", "~/x");
        assert_eq!(options.folder(), byo_kit::folders::home().join("x"));
        options.set("folder", "x");
        assert_ne!(options.folder(), PathBuf::from("x"));
    }
}
