//! What people have chosen, in the domain `capture`.

use byo::Prop;
use byo_capture::sound::Choice;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::geometry::Rect;

const DOMAIN: &str = "capture";

/// The keys, and what counts without them
const KEYS: [(&str, &str); 10] = [
    ("save-to", "desktop"),
    ("timer", "0"),
    ("pointer", "false"),
    ("thumbnail", "true"),
    ("shadow", "true"),
    ("microphone", "none"),
    ("computer-sound", "false"),
    ("pictures-per-second", "30"),
    ("mode", "area"),
    ("area", ""),
];

/// What the bar is about to do
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Screen,
    Window,
    Area,
    RecordScreen,
    RecordArea,
}

impl Mode {
    pub const ALL: [Self; 5] = [
        Self::Screen,
        Self::Window,
        Self::Area,
        Self::RecordScreen,
        Self::RecordArea,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Screen => "screen",
            Self::Window => "window",
            Self::Area => "area",
            Self::RecordScreen => "record-screen",
            Self::RecordArea => "record-area",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }

    pub fn records(self) -> bool {
        matches!(self, Self::RecordScreen | Self::RecordArea)
    }

    pub fn has_area(self) -> bool {
        matches!(self, Self::Area | Self::RecordArea)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// `desktop`, `documents`, `pictures`, `clipboard` or a path
    pub save_to: String,
    /// In seconds
    pub timer: u32,
    pub has_pointer: bool,
    /// Whether there is a small picture in the corner afterwards
    pub has_thumbnail: bool,
    /// Whether windows have their shadow
    pub has_shadow: bool,
    /// `none`, `default` or the ID of an input
    pub microphone: String,
    pub has_computer: bool,
    pub rate: u32,
    /// The last one, to begin with
    pub mode: Mode,
    pub area: Option<Rect>,
}

impl Default for Settings {
    fn default() -> Self {
        let mut settings = Self {
            save_to: String::new(),
            timer: 0,
            has_pointer: false,
            has_thumbnail: true,
            has_shadow: true,
            microphone: String::new(),
            has_computer: false,
            rate: 30,
            mode: Mode::Area,
            area: None,
        };
        for (key, value) in KEYS {
            settings.set(key, value);
        }
        settings
    }
}

impl Settings {
    /// Ask to be told about all of them.
    pub fn ask(page: &mut Page) {
        for (key, default) in KEYS {
            let props = [
                val("domain", DOMAIN),
                val("key", key),
                val("default", default),
            ];
            page.put("setting", &format!("set-{key}"), &props);
        }
    }

    /// `!change` of one of the objects above
    pub fn changed(&mut self, id: &str, props: &[Prop]) -> bool {
        let Some(key) = id.strip_prefix("set-") else {
            return false;
        };
        self.set(key, get(props, "value").unwrap_or_default());
        true
    }

    /// Nonsense changes nothing.
    pub fn set(&mut self, key: &str, value: &str) {
        let is_on = value == "true";
        match key {
            "save-to" => value.clone_into(&mut self.save_to),
            "timer" => self.timer = value.parse().unwrap_or(self.timer).min(60),
            "pointer" => self.has_pointer = is_on,
            "thumbnail" => self.has_thumbnail = is_on,
            "shadow" => self.has_shadow = is_on,
            "microphone" => value.clone_into(&mut self.microphone),
            "computer-sound" => self.has_computer = is_on,
            "pictures-per-second" => {
                self.rate = value.parse().unwrap_or(self.rate).clamp(1, 60);
            }
            "mode" => self.mode = Mode::from_name(value).unwrap_or(self.mode),
            "area" => self.area = Rect::read(value),
            _ => {}
        }
    }

    pub fn microphone(&self) -> Option<Choice> {
        match self.microphone.as_str() {
            "none" | "" => None,
            "default" => Some(Choice::Default),
            id => Some(Choice::Input(id.to_owned())),
        }
    }
}

/// Have the settings daemon write one of them.
pub fn store(key: &str, value: &str, page: &mut Page) {
    page.message("set", &format!("set-{key}"), &[val("value", value)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_nonsense() {
        let mut settings = Settings::default();
        assert_eq!(settings.save_to, "desktop");
        assert_eq!(settings.microphone(), None);
        for (key, value) in [("timer", "5"), ("mode", "window"), ("pointer", "true")] {
            assert!(settings.changed(&format!("set-{key}"), &[val("value", value)]));
        }
        assert_eq!((settings.timer, settings.mode), (5, Mode::Window));
        assert!(settings.has_pointer);
        settings.set("timer", "soon");
        settings.set("mode", "x");
        settings.set("pictures-per-second", "1000");
        assert_eq!((settings.timer, settings.mode), (5, Mode::Window));
        assert_eq!(settings.rate, 60);
        settings.set("microphone", "usb");
        assert_eq!(settings.microphone(), Some(Choice::Input("usb".into())));
        assert!(!settings.changed("other", &[]));
    }
}
