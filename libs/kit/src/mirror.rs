//! Events of something whose lines don't go from left to right. They say where something is on the screen: `x` counts from
//! the left, and ← is ←. Whoever computes with places from where lines begin, such as `start`, can turn them around here first,
//! and needn't know about it otherwise.
//!
//! - From the right, as in Arabic and Hebrew: the event has the flag `rtl`.
//! - From top to bottom, as in Mongolian (`writing=vertical-lr`), or in a book in Japanese (`vertical-rl`), which is about keys.
//! - If the layout is turned as well, as with `flow-vertical`, there is the flag `turned`. Then `x` is how far something is along
//!   the lines, and so from the top, and `y` how far from the first one, which is at the right with `vertical-rl`.

use std::borrow::Cow;
use std::cell::Cell;

use byo::Prop;

use crate::out::{flag, val};
use crate::props::{get, has, number};
use crate::tr_later;

/// What [`event`] has turned around says so.
const DONE: &str = "mirrored";

/// What people can choose for a text that is theirs to read or write, as the values of a setting and their names. `auto` is up to the app,
/// and the rest is for [`Writing::named`].
pub const CHOICES: [(&str, &str); 4] = [
    ("auto", tr_later!("Automatic")),
    ("horizontal", tr_later!("Horizontal")),
    ("vertical-rl", tr_later!("Vertical, Right to Left")),
    ("vertical-lr", tr_later!("Vertical, Left to Right")),
];

/// Where lines go, and where the next one is, as in CSS
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Writing {
    #[default]
    Horizontal,
    /// The next one is at the left: Japanese, Chinese
    VerticalRl,
    /// The next one is at the right: Mongolian
    VerticalLr,
}

impl Writing {
    /// From the name that CSS has for it
    pub fn named(name: &str) -> Self {
        match name {
            "vertical-rl" => Self::VerticalRl,
            "vertical-lr" => Self::VerticalLr,
            _ => Self::Horizontal,
        }
    }

    /// The name that CSS has for it
    pub fn name(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::VerticalRl => "vertical-rl",
            Self::VerticalLr => "vertical-lr",
        }
    }

    /// The only way in which a text is written, if most letters at its start are Mongolian. Those of all others can go in several.
    pub fn of_text(text: &str) -> Option<Self> {
        let letters = text.chars().filter(|c| c.is_alphabetic()).take(200);
        let (all, such) = letters.fold((0, 0), |(all, such), c| {
            (
                all + 1,
                such + i32::from(('\u{1820}'..='\u{18aa}').contains(&c)),
            )
        });
        (such * 2 > all).then_some(Self::VerticalLr)
    }

    /// Where the lines go of what an event is about
    pub fn of(event: &[Prop]) -> Self {
        get(event, "writing").map_or(Self::Horizontal, Self::named)
    }

    pub fn is_vertical(self) -> bool {
        self != Self::Horizontal
    }

    /// How interfaces are written, as `direction` and `writing` of the `appearance` or a `!configure` say, if these are all of its props
    pub fn said(props: &[Prop]) -> Self {
        match (get(props, "direction"), get(props, "writing")) {
            (Some("vertical"), Some("vertical-rl")) => Self::VerticalRl,
            (Some("vertical"), _) => Self::VerticalLr,
            _ => Self::Horizontal,
        }
    }

    /// The same after some of them have changed. `writing` can do that alone.
    pub fn changed(self, props: &[Prop]) -> Self {
        let is_about = |name: &str| props.iter().any(|p| p.key() == name);
        match (is_about("direction"), is_about("writing")) {
            (true, _) => Self::said(props),
            (false, true) if self.is_vertical() => match get(props, "writing") {
                Some("vertical-rl") => Self::VerticalRl,
                _ => Self::VerticalLr,
            },
            _ => self,
        }
    }

    /// The class for a view whose text is written like that, whatever the language of the interface is
    pub fn class(self) -> &'static str {
        match self {
            Self::Horizontal => "flow-horizontal",
            Self::VerticalRl => "writing-vertical-rl",
            Self::VerticalLr => "writing-vertical-lr",
        }
    }

    /// A width and a height as how long a line can be, and how much there is for lines next to each other. Or back
    pub fn exchanged<T>(self, (width, height): (T, T)) -> (T, T) {
        match self.is_vertical() {
            true => (height, width),
            false => (width, height),
        }
    }

    /// The key that does along the lines what this one does on the screen: ↓ goes to the next letter if lines go down, as → does
    /// otherwise.
    pub fn key(self, key: &str) -> &str {
        match (self, key) {
            (Self::Horizontal, key) => key,
            (_, "ArrowDown") => "ArrowRight",
            (_, "ArrowUp") => "ArrowLeft",
            (Self::VerticalLr, "ArrowRight") | (Self::VerticalRl, "ArrowLeft") => "ArrowDown",
            (Self::VerticalLr, "ArrowLeft") | (Self::VerticalRl, "ArrowRight") => "ArrowUp",
            (_, key) => key,
        }
    }
}

// All windows are drawn by one thread. Each test has its own.
thread_local! {
    static INTERFACE: Cell<Writing> = const { Cell::new(Writing::Horizontal) };
}

/// Whether text is in a script that is also written from top to bottom: Mongolian, and those of eastern Asia. Letters of all
/// others lie on their side then, which nobody wants to see of a font or of a single character.
pub fn goes_down(text: &str) -> bool {
    let is_such = |c: &char| {
        matches!(u32::from(*c),
            0x1100..=0x11ff      // Korean
            | 0x1800..=0x18af    // Mongolian
            | 0x2e80..=0xa4cf    // Chinese, Japanese and Yi
            | 0xa840..=0xa87f    // Phags-pa
            | 0xac00..=0xd7ff
            | 0xf900..=0xfaff
            | 0x11660..=0x1167f
            | 0x1aff0..=0x1b2ff
            | 0x20000..=0x3ffff)
    };
    let letters = text.chars().filter(|c| c.is_alphabetic());
    let (such, others): (Vec<char>, Vec<char>) = letters.partition(is_such);
    such.len() > others.len()
}

/// The class of a view that shows this text for how it looks, such as one of a font. It stays horizontal in an interface that
/// goes from top to bottom, unless the text [goes down](goes_down) as well.
pub fn flow_of(text: &str) -> &'static str {
    match goes_down(text) {
        true => "flow-auto",
        false => "flow-horizontal",
    }
}

/// The same for a `text` alone, such as a single character, whose place is as in the rest of the interface
pub fn writing_of(text: &str) -> &'static str {
    match goes_down(text) {
        true => "",
        false => "writing-horizontal",
    }
}

/// Whether interfaces are laid out for a script that goes from top to bottom, such as Mongolian. Most of it follows by itself, and
/// classes with `vertical-ui:` are for how things look. This is for what an app computes, or does in another way then. It is known
/// from the `!configure` of windows, see [`crate::device::configured`].
pub fn is_vertical() -> bool {
    INTERFACE.get().is_vertical()
}

/// The same, with where the next column is
pub fn interface() -> Writing {
    INTERFACE.get()
}

/// Returns whether it is something new.
pub(crate) fn configured(props: &[Prop]) -> bool {
    set_interface(Writing::said(props))
}

/// For those without windows, who know it from the `appearance`. Returns whether it is something new.
pub fn set_interface(writing: Writing) -> bool {
    INTERFACE.replace(writing) != writing
}

/// Whether the layout of what an event is about is turned, so that rows go down. See `system/compositor/VERTICAL.md`.
pub fn is_turned(event: &[Prop]) -> bool {
    has(event, "turned")
}

/// Whether what an event is about begins at the right
pub fn is_rtl(event: &[Prop]) -> bool {
    has(event, "rtl")
}

/// An event as if all of it went from left to right: `x` and `delta-x` count along the lines, and the keys with arrows are
/// those for that. `client-x` stays, as it is a place on the screen, see [`across`].
pub fn event(event: &[Prop]) -> Cow<'_, [Prop]> {
    if has(event, DONE) {
        return Cow::Borrowed(event);
    }
    if Writing::of(event).is_vertical() {
        return Cow::Owned(from_vertical(event));
    }
    if !is_rtl(event) {
        return Cow::Borrowed(event);
    }
    let width = number(event, "width");
    let turned = |prop: &Prop| match prop {
        Prop::Value { key, value } => {
            let value: &str = value;
            let new = match key.as_ref() {
                "key" | "code" => Some(match value {
                    "ArrowLeft" => "ArrowRight".to_owned(),
                    "ArrowRight" => "ArrowLeft".to_owned(),
                    _ => return prop.clone(),
                }),
                "x" => width.and_then(|width| Some(written(width - value.parse::<f64>().ok()?))),
                "delta-x" => value.parse::<f64>().ok().map(|by| written(-by)),
                _ => None,
            };
            new.map_or_else(|| prop.clone(), |new| val(key, new))
        }
        _ => prop.clone(),
    };
    let mut new: Vec<Prop> = event.iter().map(turned).collect();
    new.push(flag(DONE));
    Cow::Owned(new)
}

/// What is called `x` or `width` on the screen is `y` or `height` if it is turned, and the other way around.
fn from_vertical(event: &[Prop]) -> Vec<Prop> {
    const BOTH: [(&str, &str); 11] = [
        ("x", "y"),
        ("width", "height"),
        ("target-width", "target-height"),
        ("content-width", "content-height"),
        ("viewport-width", "viewport-height"),
        ("delta-x", "delta-y"),
        ("scroll-x", "scroll-y"),
        ("overflow-x", "overflow-y"),
        ("velocity-x", "velocity-y"),
        ("movement-x", "movement-y"),
        ("max-width", "max-height"),
    ];
    let writing = Writing::of(event);
    let is_turned = is_turned(event);
    // What is to the left is further on then.
    let is_back = is_turned && writing == Writing::VerticalRl;
    let width = number(event, "width").filter(|_| is_back);
    let other_way = |name: &str, value: &str| {
        let value: f64 = value.parse().ok().filter(|_| is_back)?;
        match name {
            "x" => Some(written(width? - value)),
            "delta-x" | "velocity-x" | "movement-x" => Some(written(-value)),
            _ => None,
        }
    };
    let other = |name: &str| {
        let found = BOTH.into_iter().find(|b| b.0 == name || b.1 == name);
        found.map(|(x, y)| if name == x { y } else { x })
    };
    let turned = |prop: &Prop| {
        let Prop::Value { key, value } = prop else {
            return prop.clone();
        };
        match key.as_ref() {
            "key" | "code" => val(key, writing.key(value).to_owned()),
            name if is_turned => {
                let value = other_way(name, value).unwrap_or_else(|| value.to_string());
                val(other(name).unwrap_or(name), value)
            }
            _ => prop.clone(),
        }
    };
    let mut new: Vec<Prop> = event.iter().map(turned).collect();
    new.push(flag(DONE));
    new
}

fn written(number: f64) -> String {
    // No -0
    format!("{}", (number * 1000.0).round() / 1000.0 + 0.0)
}

/// How far a pointer is in the direction of the lines. Only the distance between two of them means something.
pub fn across(event: &[Prop]) -> Option<f64> {
    if is_turned(event) {
        return number(event, "client-y");
    }
    let x = number(event, "client-x")?;
    Some(if is_rtl(event) { -x } else { x })
}

/// How far a pointer is from line to line: down, unless it is turned. Only the distance counts here, too.
pub fn down(event: &[Prop]) -> Option<f64> {
    if !is_turned(event) {
        return number(event, "client-y");
    }
    let x = number(event, "client-x")?;
    Some(match Writing::of(event) {
        Writing::VerticalRl => -x,
        _ => x,
    })
}

/// Whether what an event calls `x` is `y` on the screen
fn is_exchanged(event: &[Prop]) -> bool {
    has(event, DONE) && is_turned(event)
}

/// `x` as it is on the screen, also if [`event`] has turned it around
pub fn from_left(event: &[Prop]) -> Option<f64> {
    if is_exchanged(event) {
        let y = number(event, "y")?;
        return match Writing::of(event) {
            Writing::VerticalRl => Some(number(event, "height")? - y),
            _ => Some(y),
        };
    }
    let x = number(event, "x")?;
    match has(event, DONE) && is_rtl(event) {
        true => Some(number(event, "width")? - x),
        false => Some(x),
    }
}

/// `y` as it is on the screen
pub fn from_top(event: &[Prop]) -> Option<f64> {
    number(event, if is_exchanged(event) { "x" } else { "y" })
}

/// The width and height on the screen
pub fn size(event: &[Prop]) -> Option<(f64, f64)> {
    let size = (number(event, "width")?, number(event, "height")?);
    Some(if is_exchanged(event) {
        (size.1, size.0)
    } else {
        size
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::props::get;

    #[test]
    fn what_an_appearance_says() {
        let of = |all: &[(&'static str, &str)]| -> Vec<Prop> {
            all.iter().map(|(k, v)| val(*k, *v)).collect()
        };
        let japanese = of(&[("direction", "vertical"), ("writing", "vertical-rl")]);
        assert_eq!(Writing::said(&japanese), Writing::VerticalRl);
        let mongolian = of(&[("direction", "vertical")]);
        assert_eq!(Writing::said(&mongolian), Writing::VerticalLr);
        let other = Writing::VerticalRl.changed(&of(&[("writing", "vertical-lr")]));
        assert_eq!(other, Writing::VerticalLr);
        let gone = [Prop::remove("direction"), Prop::remove("writing")];
        assert_eq!(other.changed(&gone), Writing::Horizontal);
        assert_eq!(
            Writing::VerticalRl.changed(&of(&[("color-scheme", "dark")])),
            Writing::VerticalRl
        );
    }

    #[test]
    fn events_are_turned_around() {
        let own = [val("x", "30"), val("width", "100"), val("key", "ArrowLeft")];
        assert_eq!(&*event(&own), &own);
        let more = [val("client-x", "230"), val("delta-x", "-4"), flag("rtl")];
        let all: Vec<Prop> = own.iter().chain(&more).cloned().collect();
        let turned = event(&all);
        assert_eq!(number(&turned, "x"), Some(70.0));
        assert_eq!(number(&turned, "delta-x"), Some(4.0));
        assert_eq!(get(&turned, "key"), Some("ArrowRight"));
        assert_eq!(get(&turned, "client-x"), Some("230"));
        assert_eq!(from_left(&turned), Some(30.0));
        assert_eq!(across(&turned), Some(-230.0));
        // Only once
        assert_eq!(event(&turned), turned);
    }
    #[test]
    fn lines_go_down() {
        let of = |writing: &str, is_turned: bool| {
            let mut all = vec![
                val("x", "30"),
                val("y", "7"),
                val("width", "100"),
                val("height", "50"),
                val("delta-x", "4"),
                val("client-x", "230"),
                val("client-y", "207"),
                val("key", "ArrowRight"),
                val("writing", writing),
            ];
            all.extend(is_turned.then(|| flag("turned")));
            event(&all).into_owned()
        };
        let all =
            |event: &[Prop]| ["x", "y", "width", "height"].map(|name| number(event, name).unwrap());
        let japanese = of("vertical-rl", true);
        assert_eq!(all(&japanese), [7.0, 70.0, 50.0, 100.0]);
        assert_eq!(number(&japanese, "delta-y"), Some(-4.0));
        assert_eq!(get(&japanese, "key"), Some("ArrowUp"));
        assert_eq!(
            (from_left(&japanese), from_top(&japanese)),
            (Some(30.0), Some(7.0))
        );
        assert_eq!(
            (across(&japanese), down(&japanese)),
            (Some(207.0), Some(-230.0))
        );
        let (menu, page) = (of("vertical-lr", true), of("vertical-rl", false));
        assert_eq!(all(&menu), [7.0, 30.0, 50.0, 100.0]);
        assert_eq!(number(&menu, "delta-y"), Some(4.0));
        assert_eq!((across(&menu), down(&menu)), (Some(207.0), Some(230.0)));
        assert_eq!(get(&menu, "key"), Some("ArrowDown"));
        // Only keys are about the lines of a page. Everything else is where it is.
        assert_eq!(all(&page), [30.0, 7.0, 100.0, 50.0]);
        assert_eq!((across(&page), down(&page)), (Some(230.0), Some(207.0)));
        assert_eq!(get(&page, "key"), Some("ArrowUp"));
        for event in [&menu, &page] {
            assert_eq!((from_left(event), from_top(event)), (Some(30.0), Some(7.0)));
            assert_eq!(size(event), Some((100.0, 50.0)));
        }
    }

    #[test]
    fn directions_of_texts() {
        assert_eq!(Writing::of_text("ᠮᠣᠩᠭᠣᠯ (Mongol)"), None);
        assert_eq!(
            Writing::of_text("ᠮᠣᠩᠭᠣᠯ ᠪᠢᠴᠢᠭ 1 (a)"),
            Some(Writing::VerticalLr)
        );
        for text in ["", "1 2", "Mongolian", "日本語"] {
            assert_eq!(Writing::of_text(text), None, "{text}");
        }
        for (name, _) in &CHOICES[1..] {
            assert_eq!(Writing::named(name).name(), *name);
        }
    }

    #[test]
    fn scripts_that_go_down() {
        for text in ["ᠮᠣᠩᠭᠣᠯ", "猫", "ねこ", "고양이", "猫 cat 猫猫猫"] {
            assert_eq!(flow_of(text), "flow-auto", "{text}");
        }
        for text in ["Aa", "", "→ 1", "Жж", "عربي", "The 猫"] {
            assert_eq!(flow_of(text), "flow-horizontal", "{text}");
        }
    }
}
