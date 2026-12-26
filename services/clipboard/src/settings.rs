//! What people have chosen, in the domain `clipboard`.

use byo::Prop;
use byo_kit::out::val;

pub const DOMAIN: &str = "clipboard";

/// Password managers, by the start of their `app-id`. Not all of them say that what they copy is secret.
pub const PASSWORD_APPS: [&str; 9] = [
    "org.byo.passwords",
    "org.keepassxc",
    "keepassxc",
    "org.gnome.secrets",
    "org.gnome.seahorse",
    "com.bitwarden",
    "bitwarden",
    "1password",
    "com.1password",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// There is a history at all.
    pub has_history: bool,
    pub is_paused: bool,
    /// How many are kept, not counting those that are pinned
    pub count: usize,
    /// For how many days. 0 is forever.
    pub days: u32,
    /// How large one can be, and all of them together, in MB
    pub largest: u32,
    pub total: u32,
    pub has_pictures: bool,
    /// It is also on the disk.
    pub is_saved: bool,
    /// Choosing one pastes it at once.
    pub pastes: bool,
    pub has_tray: bool,
    /// Empty for the usual ones
    pub shortcut: String,
    /// The `app-id` of apps that nothing is kept from
    pub ignored: Vec<String>,
}

/// The keys, and what they are by default
pub const KEYS: [(&str, &str); 12] = [
    ("history", "true"),
    ("paused", "false"),
    ("count", "200"),
    ("days", "7"),
    ("largest", "16"),
    ("total", "64"),
    ("pictures", "true"),
    ("save", "false"),
    ("paste", "true"),
    ("menu-bar", "true"),
    ("shortcut", ""),
    ("ignore", ""),
];

impl Default for Settings {
    fn default() -> Self {
        Self {
            has_history: true,
            is_paused: false,
            count: 200,
            days: 7,
            largest: 16,
            total: 64,
            has_pictures: true,
            is_saved: false,
            pastes: true,
            has_tray: true,
            shortcut: String::new(),
            ignored: Vec::new(),
        }
    }
}

/// The `setting` objects for all of them: their IDs and props
pub fn wishes() -> impl Iterator<Item = (String, [Prop; 3])> {
    KEYS.iter().map(|(key, default)| {
        let props = [
            val("domain", DOMAIN),
            val("key", *key),
            val("default", *default),
        ];
        (format!("set-{key}"), props)
    })
}

impl Settings {
    /// What `!change` says. What makes no sense changes nothing, apart from limits, which get as close as
    /// possible.
    pub fn set(&mut self, key: &str, value: &str) {
        let is = value == "true";
        let number = |old: u32, least: u32, most: u32| {
            value
                .parse()
                .map_or(old, |n: f64| n as u32)
                .clamp(least, most)
        };
        match key {
            "history" => self.has_history = is,
            "paused" => self.is_paused = is,
            "count" => self.count = number(self.count as u32, 1, 5000) as usize,
            "days" => self.days = number(self.days, 0, 3650),
            "largest" => self.largest = number(self.largest, 1, 256),
            "total" => self.total = number(self.total, 1, 1024),
            "pictures" => self.has_pictures = is,
            "save" => self.is_saved = is,
            "paste" => self.pastes = is,
            "menu-bar" => self.has_tray = is,
            "shortcut" => value.clone_into(&mut self.shortcut),
            "ignore" => {
                let all = value.split(['\n', ' ', ',']).map(str::trim);
                self.ignored = all.filter(|a| !a.is_empty()).map(str::to_owned).collect();
            }
            _ => {}
        }
    }

    /// Whether something is kept that was copied now
    pub fn is_on(&self) -> bool {
        self.has_history && !self.is_paused
    }

    /// Whether nothing is kept from this app
    pub fn ignores(&self, app_id: &str) -> bool {
        let app_id = app_id.to_lowercase();
        PASSWORD_APPS.iter().any(|p| app_id.starts_with(p))
            || self.ignored.iter().any(|i| i.to_lowercase() == app_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_someone_writes() {
        let mut settings = Settings::default();
        // The defaults are written down twice.
        for (key, value) in KEYS {
            settings.set(key, value);
        }
        assert_eq!(settings, Settings::default());
        settings.set("count", "0");
        settings.set("days", "30");
        settings.set("total", "x");
        settings.set("ignore", "org.gnome.Maps, foot");
        settings.set("paused", "true");
        assert_eq!((settings.count, settings.days, settings.total), (1, 30, 64));
        assert!(!settings.is_on());
        assert!(settings.ignores("Foot") && settings.ignores("org.keepassxc.KeePassXC"));
        assert!(!settings.ignores("org.gnome.Mapsy") && !settings.ignores(""));
    }
}
