//! What people can choose, in the domain `keyboard`.

use crate::board::Spot;
use crate::large::Extra;

/// The settings, and what they are by default
#[rustfmt::skip]
pub const SETTINGS: [(&str, &str); 37] = [
    ("show", "auto"), ("layouts", "auto"), ("size", "normal"), ("capitals", "true"), ("full-stops", "true"),
    ("previews", "true"),
    // Words: whether there are some above the keys, whether wrong ones are corrected, and what is never offered
    ("suggestions", "true"), ("corrections", "true"), ("learn", "true"), ("never", ""), ("emoji-suggestions", "true"),
    ("phrases", "false"), ("multilingual", "true"), ("swipe", "true"), ("smart-punctuation", "true"),
    // Keys that not everyone wants. Modifiers are there `always`, `never`, or for commands and programs with `auto`.
    ("number-row", "false"), ("modifiers", "auto"), ("arrows", "false"), ("number-pad", "phone"),
    ("dictation-key", "true"), ("writing-tools", "false"), ("trackpad", "false"),
    // Those with a few large keys, by the names of their layouts, and how one types on them
    ("pads", ""), ("pad-typing", "predictive"),
    // Where it is, also on a phone that lies on its side, and where someone has put one that floats
    ("place", "full"), ("place-sideways", "full"), ("moved", ""),
    ("haptics", "false"), ("sounds", "false"),
    // Other keys of a computer if the screen has space for them
    ("large-keys", ""), ("function-keys", "false"),
    // The panel on a desktop: whether it is there, how wide it is, where (`floating`, `docked` or `screen`), which other
    // keys it has (`navigation`, `numbers`), and a trackpad
    ("panel", "false"), ("panel-width", ""), ("panel-place", "floating"), ("panel-keys", ""), ("panel-trackpad", "false"),
    ("stickers", "true"),
];

/// When it is there
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Show {
    /// On a phone, and if someone has touched the field
    #[default]
    Auto,
    Always,
    /// Also if nothing takes text
    Pinned,
    Never,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Modifiers {
    /// Where one types commands or programs
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub show: Show,
    pub scale: f64,
    pub has_capitals: bool,
    pub has_full_stops: bool,
    pub has_previews: bool,
    pub suggests: bool,
    /// Several words at once
    pub suggests_phrases: bool,
    pub corrects: bool,
    pub learns: bool,
    pub suggests_emoji: bool,
    pub is_multilingual: bool,
    pub can_swipe: bool,
    pub has_smart_punctuation: bool,
    pub has_digits: bool,
    pub modifiers: Modifiers,
    pub has_arrows: bool,
    pub is_calculator: bool,
    pub can_dictate: bool,
    pub has_tools: bool,
    pub has_track: bool,
    pub has_stickers: bool,
    /// Names of layouts
    pub pads: Vec<String>,
    /// Keys with several letters are pressed until it is the right one.
    pub is_multitap: bool,
    pub spot: Spot,
    pub spot_sideways: Spot,
    pub moved: Option<(f64, f64)>,
    pub vibrates: bool,
    pub clicks: bool,
    pub extra: Extra,
    pub has_functions: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            show: Show::Auto,
            scale: 1.0,
            has_capitals: true,
            has_full_stops: true,
            has_previews: true,
            suggests: true,
            suggests_phrases: false,
            corrects: true,
            learns: true,
            suggests_emoji: true,
            is_multilingual: true,
            can_swipe: true,
            has_smart_punctuation: true,
            has_digits: false,
            modifiers: Modifiers::Auto,
            has_arrows: false,
            is_calculator: false,
            can_dictate: true,
            has_tools: false,
            has_track: false,
            has_stickers: true,
            pads: Vec::new(),
            is_multitap: false,
            spot: Spot::Full,
            spot_sideways: Spot::Full,
            moved: None,
            vibrates: false,
            clicks: false,
            extra: Extra::None,
            has_functions: false,
        }
    }
}

pub fn extra(value: &str) -> Extra {
    match value {
        "navigation" => Extra::Navigation,
        "numbers" => Extra::Numbers,
        _ => Extra::None,
    }
}

impl Options {
    /// Returns whether it is one of these.
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        let is_on = value == "true";
        match key {
            "show" => {
                self.show = match value {
                    "always" => Show::Always,
                    "pinned" => Show::Pinned,
                    "never" => Show::Never,
                    _ => Show::Auto,
                }
            }
            "size" => {
                self.scale = match value {
                    "small" => 0.88,
                    "large" => 1.14,
                    _ => 1.0,
                }
            }
            // What is on by itself is only off if someone says so.
            "capitals" => self.has_capitals = value != "false",
            "full-stops" => self.has_full_stops = value != "false",
            "previews" => self.has_previews = value != "false",
            "suggestions" => self.suggests = value != "false",
            "corrections" => self.corrects = value != "false",
            "learn" => self.learns = value != "false",
            "emoji-suggestions" => self.suggests_emoji = value != "false",
            "multilingual" => self.is_multilingual = value != "false",
            "swipe" => self.can_swipe = value != "false",
            "smart-punctuation" => self.has_smart_punctuation = value != "false",
            "dictation-key" => self.can_dictate = value != "false",
            "stickers" => self.has_stickers = value != "false",
            "phrases" => self.suggests_phrases = is_on,
            "number-row" => self.has_digits = is_on,
            "arrows" => self.has_arrows = is_on,
            "writing-tools" => self.has_tools = is_on,
            "trackpad" => self.has_track = is_on,
            "haptics" => self.vibrates = is_on,
            "sounds" => self.clicks = is_on,
            "function-keys" => self.has_functions = is_on,
            "modifiers" => {
                self.modifiers = match value {
                    "always" => Modifiers::Always,
                    "never" => Modifiers::Never,
                    _ => Modifiers::Auto,
                }
            }
            "number-pad" => self.is_calculator = value == "calculator",
            "pads" => self.pads = value.split_whitespace().map(str::to_owned).collect(),
            "pad-typing" => self.is_multitap = value == "multitap",
            "place" => self.spot = Spot::parse(value),
            "place-sideways" => self.spot_sideways = Spot::parse(value),
            "moved" => {
                let (x, y) = value.split_once(' ').unwrap_or_default();
                let of = |v: &str| v.parse().ok().filter(|v: &f64| v.is_finite());
                self.moved = of(x).zip(of(y));
            }
            "large-keys" => self.extra = extra(value),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_set_is_as_usual() {
        let usual = format!("{:?}", Options::default());
        let mut options = Options::default();
        for (key, value) in SETTINGS {
            options.set(key, value);
        }
        assert_eq!(format!("{options:?}"), usual);
        for (key, _) in SETTINGS {
            options.set(key, "");
        }
        assert_eq!(format!("{options:?}"), usual);
        options.set("moved", "12 40.5");
        assert_eq!(options.moved, Some((12.0, 40.5)));
        options.set("moved", "NaN 1");
        assert_eq!(options.moved, None);
    }
}
