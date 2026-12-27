//! What people can choose. Each is a setting in the domain `solitaire`.

use crate::game::{Rules, Scoring};

pub const DOMAIN: &str = "solitaire";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// For the next game
    pub rules: Rules,
    /// Vegas goes on with what the last games have won or cost.
    pub is_cumulative: bool,
    /// Cards that aren't covered any more are turned over without a click.
    pub turns: bool,
    pub has_status: bool,
    /// Only a line follows the pointer.
    pub has_outline: bool,
    pub back: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            rules: Rules::default(),
            is_cumulative: false,
            turns: true,
            has_status: true,
            has_outline: false,
            back: String::new(),
        }
    }
}

#[cfg(test)]
const KEYS: [&str; 8] = [
    "draw",
    "scoring",
    "timed",
    "cumulative",
    "turn",
    "status-bar",
    "outline",
    "back",
];

impl Options {
    pub fn get(&self, key: &str) -> String {
        match key {
            "draw" if self.rules.draws_three => "3".into(),
            "draw" => "1".into(),
            "scoring" => self.rules.scoring.name().into(),
            "timed" => self.rules.is_timed.to_string(),
            "cumulative" => self.is_cumulative.to_string(),
            "turn" => self.turns.to_string(),
            "status-bar" => self.has_status.to_string(),
            "outline" => self.has_outline.to_string(),
            "back" => self.back.clone(),
            _ => String::new(),
        }
    }

    /// What makes no sense changes nothing.
    pub fn set(&mut self, key: &str, value: &str) {
        let is_on = value == "true";
        match key {
            "draw" => self.rules.draws_three = value != "1",
            "scoring" => {
                if let Some(scoring) = Scoring::by_name(value) {
                    self.rules.scoring = scoring;
                }
            }
            "timed" => self.rules.is_timed = is_on,
            "cumulative" => self.is_cumulative = is_on,
            "turn" => self.turns = is_on,
            "status-bar" => self.has_status = is_on,
            "outline" => self.has_outline = is_on,
            "back" => value.clone_into(&mut self.back),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_defaults() {
        let all = byo_kit::settings::Settings::new(DOMAIN, "", "", &crate::settings::CARDS);
        let shown = KEYS.iter().filter(|key| **key != "back");
        assert!(
            shown
                .clone()
                .all(|key| all.get(key) == Options::default().get(key))
        );
        let count = crate::settings::CARDS.iter().map(|c| c.settings.len());
        assert_eq!(count.sum::<usize>(), shown.count());
    }

    #[test]
    fn there_and_back() {
        let mut old = Options::default();
        for (key, value) in [
            ("draw", "1"),
            ("scoring", "vegas"),
            ("timed", "false"),
            ("cumulative", "true"),
            ("turn", "false"),
            ("status-bar", "false"),
            ("outline", "true"),
            ("back", "fish"),
        ] {
            assert_ne!(old.get(key), value);
            old.set(key, value);
            assert_eq!(old.get(key), value);
        }
        let mut new = Options::default();
        KEYS.iter().for_each(|key| new.set(key, &old.get(key)));
        assert_eq!(new, old);
        new.set("scoring", "else");
        assert_eq!(new, old);
    }
}
