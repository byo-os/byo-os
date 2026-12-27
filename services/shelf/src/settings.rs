//! What people have chosen, in the domain `shelf`.

use byo::Prop;
use byo_kit::out::val;

/// When the shelf appears while something is dragged
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shows {
    /// At the edge of the screen, or if someone shakes what they drag
    AtEdge,
    Always,
    /// Only with the shortcut
    Never,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub shows: Shows,
    /// Which edge of the screen people have chosen: `left`, `right`, or `auto`
    side: String,
    /// Where the dock is, or `auto` if that is up to the theme, and where that has it
    dock: String,
    hint: String,
    pub shortcut: String,
}

/// Domains and keys, what they are by default, and the end of the ID of their `setting`
pub const KEYS: [(&str, &str, &str, &str); 4] = [
    ("shelf", "show", "edge", "show"),
    ("shelf", "side", "auto", "side"),
    ("shelf", "shortcut", "Ctrl+Meta+S", "shortcut"),
    ("dock", "position", "auto", "dock"),
];

impl Default for Settings {
    fn default() -> Self {
        Self {
            shows: Shows::AtEdge,
            side: "auto".to_owned(),
            dock: "auto".to_owned(),
            hint: String::new(),
            shortcut: "Ctrl+Meta+S".to_owned(),
        }
    }
}

/// The `setting` objects for all of them: their IDs and props
pub fn wishes() -> impl Iterator<Item = (String, [Prop; 3])> {
    KEYS.iter().map(|(domain, key, default, id)| {
        let props = [
            val("domain", *domain),
            val("key", *key),
            val("default", *default),
        ];
        (format!("set-{id}"), props)
    })
}

impl Settings {
    /// What `!change` says
    pub fn set(&mut self, id: &str, value: &str) {
        match id {
            "show" => {
                self.shows = match value {
                    "always" => Shows::Always,
                    "never" => Shows::Never,
                    _ => Shows::AtEdge,
                };
            }
            "side" => value.clone_into(&mut self.side),
            "dock" => value.clone_into(&mut self.dock),
            "shortcut" => value.clone_into(&mut self.shortcut),
            _ => {}
        }
    }

    /// Where the theme has the dock if nobody has chosen
    pub fn set_hint(&mut self, side: Option<&str>) {
        self.hint = side.unwrap_or_default().to_owned();
    }

    fn dock(&self) -> &str {
        match self.dock.as_str() {
            "auto" => &self.hint,
            dock => dock,
        }
    }

    /// Whether the shelf is at the left. Without a choice, it is where the dock isn't.
    pub fn is_left(&self) -> bool {
        match self.side.as_str() {
            "left" => true,
            "right" => false,
            _ => self.dock() == "right",
        }
    }

    /// Whether the dock is at the same edge
    pub fn is_at_dock(&self) -> bool {
        self.dock() == if self.is_left() { "left" } else { "right" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_it_is() {
        let mut settings = Settings::default();
        for (.., value, id) in KEYS {
            settings.set(id, value);
        }
        // The defaults are written down twice.
        assert_eq!(settings, Settings::default());
        assert!(!settings.is_left() && !settings.is_at_dock());
        settings.set_hint(Some("right"));
        assert!(settings.is_left() && !settings.is_at_dock());
        settings.set("dock", "bottom");
        assert!(!settings.is_left() && !settings.is_at_dock());
        settings.set("dock", "right");
        assert!(settings.is_left() && !settings.is_at_dock());
        settings.set("side", "right");
        assert!(!settings.is_left() && settings.is_at_dock());
        settings.set("show", "never");
        assert_eq!(settings.shows, Shows::Never);
        settings.set("show", "what");
        assert_eq!(settings.shows, Shows::AtEdge);
    }
}
