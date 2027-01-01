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

impl Options {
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
        let all = byo_kit::settings::Settings::new(
            byo_kit::here!(),
            DOMAIN,
            "",
            "",
            &crate::settings::CARDS,
        );
        let mut options = Options {
            rules: Rules {
                draws_three: false,
                scoring: Scoring::None,
                is_timed: false,
            },
            is_cumulative: true,
            turns: false,
            has_status: false,
            has_outline: true,
            back: String::new(),
        };
        for key in [
            "draw",
            "scoring",
            "timed",
            "cumulative",
            "turn",
            "status-bar",
            "outline",
        ] {
            options.set(key, all.get(key));
        }
        assert_eq!(options, Options::default());
    }

    #[test]
    fn what_makes_no_sense() {
        let mut options = Options::default();
        options.set("scoring", "vegas");
        options.set("scoring", "else");
        assert_eq!(options.rules.scoring, Scoring::Vegas);
        options.set("draw", "1");
        options.set("back", "fish");
        assert!(!options.rules.draws_three);
        assert_eq!(options.back, "fish");
    }
}
