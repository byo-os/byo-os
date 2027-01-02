//! What people can change about a saver, such as how many stars there are.

use std::collections::BTreeMap;

use crate::draw::{Color, hsv, mix};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Range {
        from: f32,
        to: f32,
        step: f32,
        usual: f32,
    },
    /// The first one is what it is without a choice. Each has an ID and a label.
    Choice(&'static [(&'static str, &'static str)]),
    Switch(bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setting {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: Kind,
}

impl Setting {
    /// What it is if nobody has changed it
    pub fn usual(&self) -> String {
        match self.kind {
            Kind::Range { usual, .. } => usual.to_string(),
            Kind::Choice(all) => all[0].0.to_owned(),
            Kind::Switch(is_on) => is_on.to_string(),
        }
    }

    /// A value that it can have, whatever is in the file
    pub fn valid(&self, value: &str) -> Option<String> {
        match self.kind {
            Kind::Range { from, to, .. } => {
                let number = value.parse::<f32>().ok().filter(|n| n.is_finite())?;
                Some(number.clamp(from, to).to_string())
            }
            Kind::Choice(all) => all
                .iter()
                .find(|(id, _)| *id == value)
                .map(|c| c.0.to_owned()),
            Kind::Switch(_) => matches!(value, "true" | "false").then(|| value.to_owned()),
        }
    }
}

const fn range(
    id: &'static str,
    label: &'static str,
    (from, to, step): (f32, f32, f32),
    usual: f32,
) -> Setting {
    let kind = Kind::Range {
        from,
        to,
        step,
        usual,
    };
    Setting { id, label, kind }
}

/// How much there is of something, as a part of what is usual
pub(super) const fn much(id: &'static str, label: &'static str) -> Setting {
    range(id, label, (0.25, 3.0, 0.05), 1.0)
}

/// A whole number
pub(super) const fn count(
    id: &'static str,
    label: &'static str,
    (from, to): (f32, f32),
    usual: f32,
) -> Setting {
    range(id, label, (from, to, 1.0), usual)
}

/// From nothing to all of it
pub(super) const fn percent(id: &'static str, label: &'static str, usual: f32) -> Setting {
    range(id, label, (0.0, 1.0, 0.05), usual)
}

pub(super) const fn switch(id: &'static str, label: &'static str, is_on: bool) -> Setting {
    let kind = Kind::Switch(is_on);
    Setting { id, label, kind }
}

pub(super) const fn choice(
    id: &'static str,
    label: &'static str,
    all: &'static [(&'static str, &'static str)],
) -> Setting {
    let kind = Kind::Choice(all);
    Setting { id, label, kind }
}

pub(super) const SPEED: Setting = much("speed", tr_later!("Speed"));
pub(super) const SIZE: Setting = range("size", tr_later!("Size"), (0.5, 2.0, 0.05), 1.0);

pub(super) const AMOUNT: Setting = much("amount", tr_later!("Amount"));
/// What our letters are made of
pub(super) const MATERIAL: Setting = choice(
    "material",
    tr_later!("Material"),
    &[
        ("enamel", tr_later!("material", "Enamel")),
        ("chrome", tr_later!("material", "Chrome")),
        ("gold", tr_later!("material", "Gold")),
    ],
);

const CHANGING: (&str, &str) = ("changing", tr_later!("color", "Changing"));
const REST: [(&str, &str); 8] = [
    ("red", tr_later!("Red")),
    ("orange", tr_later!("Orange")),
    ("yellow", tr_later!("Yellow")),
    ("green", tr_later!("Green")),
    ("blue", tr_later!("Blue")),
    ("violet", tr_later!("Violet")),
    ("pink", tr_later!("Pink")),
    ("gray", tr_later!("Gray")),
];
/// `first` is what it is without a choice.
macro_rules! colors {
    ($first:expr) => {
        &[
            $first, REST[0], REST[1], REST[2], REST[3], REST[4], REST[5], REST[6], REST[7],
        ]
    };
}

const COLOR_LABEL: &str = tr_later!("Color");
/// For those that come in all colors
pub(super) const COLOR: Setting = choice("color", COLOR_LABEL, colors!(CHANGING));
/// Like the real thing at first
pub(super) const NATURAL_COLOR: Setting = choice(
    "color",
    COLOR_LABEL,
    colors!(("natural", tr_later!("color", "Natural"))),
);
pub(super) const GREEN_COLOR: Setting = choice(
    "color",
    COLOR_LABEL,
    &[
        REST[3], CHANGING, REST[0], REST[1], REST[2], REST[4], REST[5], REST[6], REST[7],
    ],
);
pub(super) const RED_COLOR: Setting = choice(
    "color",
    COLOR_LABEL,
    &[
        REST[0], CHANGING, REST[1], REST[2], REST[3], REST[4], REST[5], REST[6], REST[7],
    ],
);

/// Colors that someone has chosen, instead of all of them
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Tint {
    All,
    Gray,
    /// Around this one
    Near(f32),
}

impl Tint {
    /// Like the function of this name, but with the chosen colors. Different ones stay a bit different.
    pub fn hsv(self, hue: f32, saturation: f32, value: f32) -> Color {
        // From -1 to 1 and back, so that nothing jumps when the hue begins again at 0
        let wave = || (hue.rem_euclid(1.0) * 2.0 - 1.0).abs() * 2.0 - 1.0;
        match self {
            Self::All => hsv(hue, saturation, value),
            Self::Gray => {
                let color = hsv(0.6, 0.06 * saturation, value);
                mix(color, [0.0; 3], 0.22 * (wave() * 0.5 + 0.5))
            }
            Self::Near(own) => hsv(own + wave() * 0.055, saturation, value),
        }
    }
}

/// What someone has chosen for one saver, by the IDs of the settings
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Values(BTreeMap<String, String>);

impl Values {
    /// From lines such as `speed=1.5`
    pub fn parse(text: &str) -> Self {
        let lines = text.lines().filter_map(|l| l.split_once('='));
        let all = lines.map(|(id, value)| (id.trim().to_owned(), value.trim().to_owned()));
        Self(all.collect())
    }

    pub fn get(&self, setting: &Setting) -> String {
        let own = self.0.get(setting.id).and_then(|v| setting.valid(v));
        own.unwrap_or_else(|| setting.usual())
    }
}

/// The lines about one saver, from those about all, such as `pipes.speed=1.5`
pub fn of_saver(all: &str, saver: &str) -> String {
    let own = |line: &str| {
        line.trim()
            .strip_prefix(saver)?
            .strip_prefix('.')
            .map(str::to_owned)
    };
    let lines: Vec<_> = all.lines().filter_map(own).collect();
    lines.join("\n")
}

/// The lines about all savers once one setting has another value. What is as usual has none.
pub fn with(all: &str, saver: &str, setting: &Setting, value: &str) -> Vec<String> {
    let name = format!("{saver}.{}", setting.id);
    let is_other = |line: &&str| line.split('=').next().map(str::trim) != Some(&*name);
    let lines = all.lines().map(str::trim).filter(|l| !l.is_empty());
    let mut lines: Vec<_> = lines.filter(is_other).map(str::to_owned).collect();
    let value = setting.valid(value).filter(|v| *v != setting.usual());
    lines.extend(value.map(|value| format!("{name}={value}")));
    lines
}

/// The lines about all savers once one is as usual again
pub fn without(all: &str, saver: &str) -> Vec<String> {
    let of_it = format!("{saver}.");
    let lines = all.lines().map(str::trim).filter(|l| !l.is_empty());
    lines
        .filter(|l| !l.starts_with(&of_it))
        .map(str::to_owned)
        .collect()
}

/// All settings of a saver, and what they are
#[derive(Clone, Default)]
pub(super) struct Chosen {
    pub settings: &'static [Setting],
    pub values: Values,
}

impl Chosen {
    fn of(&self, id: &str) -> String {
        let found = self.settings.iter().find(|s| s.id == id);
        found.map_or_else(String::new, |s| self.values.get(s))
    }

    pub fn number(&self, id: &str) -> f32 {
        self.of(id).parse().unwrap_or(1.0)
    }

    pub fn is(&self, id: &str) -> bool {
        self.of(id) == "true"
    }

    pub fn choice(&self, id: &str) -> String {
        self.of(id)
    }

    pub fn tint(&self) -> Tint {
        match self.of("color").as_str() {
            "red" => Tint::Near(0.99),
            "orange" => Tint::Near(0.07),
            "yellow" => Tint::Near(0.14),
            "green" => Tint::Near(0.37),
            "blue" => Tint::Near(0.59),
            "violet" => Tint::Near(0.74),
            "pink" => Tint::Near(0.90),
            "gray" => Tint::Gray,
            _ => Tint::All,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_about_all_savers() {
        let all = "pipes.speed=2\nmaze.speed=0.5";
        assert_eq!(of_saver(all, "pipes"), "speed=2");
        assert_eq!(of_saver(all, "pipe"), "");
        let more = with(all, "pipes", &COLOR, "blue").join("\n");
        assert_eq!(more, format!("{all}\npipes.color=blue"));
        assert_eq!(of_saver(&more, "pipes"), "speed=2\ncolor=blue");
        // What is usual, or makes no sense, isn't there.
        for value in ["1", "what"] {
            assert_eq!(with(all, "pipes", &SPEED, value), ["maze.speed=0.5"]);
        }
        assert_eq!(without(&more, "pipes"), ["maze.speed=0.5"]);
        assert_eq!(with("", "pipes", &SPEED, "9"), ["pipes.speed=3"]);
    }

    #[test]
    fn values() {
        const ALL: &[Setting] = &[SPEED, COLOR, switch("stars", "Stars", true)];
        let of = |text: &str| Chosen {
            settings: ALL,
            values: Values::parse(text),
        };
        let none = of("");
        assert_eq!((none.number("speed"), none.is("stars")), (1.0, true));
        assert_eq!(none.tint(), Tint::All);
        let some = of("speed=1.5\nstars=false\ncolor=blue");
        assert_eq!((some.number("speed"), some.is("stars")), (1.5, false));
        assert_eq!(some.tint(), Tint::Near(0.59));
        // Nothing in a file can break it.
        let odd = of("speed=1e9\nstars=perhaps\ncolor=\n=\nwhat");
        assert_eq!((odd.number("speed"), odd.is("stars")), (3.0, true));
        assert_eq!(of("speed=NaN").number("speed"), 1.0);
        assert_eq!(odd.tint(), Tint::All);
        for hue in [-3.2, 0.0, 0.5, 0.999] {
            for tint in [Tint::All, Tint::Gray, Tint::Near(0.1)] {
                let color = tint.hsv(hue, 0.8, 1.0);
                assert!(color.iter().all(|c| (0.0..=1.0).contains(c)), "{color:?}");
            }
        }
    }
}
