//! Keys for accents, which wait for the letter that they belong to.
//!
//! On Linux, all of this has happened before we get to know about a key. macOS leaves it to us, unless it draws what is
//! being typed itself. What an accent makes of a letter is a matter of the layout that someone has chosen in the system,
//! so that is what we ask.

use std::sync::Arc;

use bevy::prelude::*;

/// A key that is pressed, and what is held with it
#[derive(Debug, Clone, Copy)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Press<'a> {
    /// Which key it is, as in the W3C's `code`
    pub code: &'a str,
    /// What the system says that it means
    pub key: &'a str,
    pub shift: bool,
    pub alt: bool,
    pub caps: bool,
}

/// What a layout makes of a key
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Typed {
    pub text: String,
    /// The accent that waits for the next key now, or 0. Only the layout knows what the numbers mean.
    pub waiting: u32,
}

/// The layout of the keyboard
pub trait Layout: Send + Sync {
    /// None if it isn't a key for text. `waiting` is what the last one has returned.
    fn press(&self, press: &Press, waiting: u32) -> Option<Typed>;
}

/// The layout, if accents are our business
#[derive(Resource, Default, Clone)]
pub struct KeyboardLayout(pub Option<Arc<dyn Layout>>);

/// How an accent looks without a letter
pub fn alone(layout: &dyn Layout, waiting: u32) -> String {
    let space = Press {
        code: "Space",
        key: " ",
        shift: false,
        alt: false,
        caps: false,
    };
    let typed = layout.press(&space, waiting);
    typed.map(|t| t.text).unwrap_or_default()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// `Quote` and `Backquote` are accents that go with `a` and `e`.
    pub struct Accents;

    impl Layout for Accents {
        fn press(&self, press: &Press, waiting: u32) -> Option<Typed> {
            let plain = match press.code {
                "Quote" if waiting == 0 => return Some(only(1)),
                "Backquote" if waiting == 0 => return Some(only(2)),
                "Quote" => "'".to_owned(),
                "Backquote" => "`".to_owned(),
                "Space" => " ".to_owned(),
                code => code.strip_prefix("Key")?.to_lowercase(),
            };
            let plain = match press.shift || press.caps {
                true => plain.to_uppercase(),
                false => plain,
            };
            let accent = ["", "´", "`"][waiting as usize];
            let text = match (waiting, plain.as_str()) {
                (_, " ") if waiting > 0 => accent.to_owned(),
                (1, "a") => "á".into(),
                (1, "e") => "é".into(),
                (1, "E") => "É".into(),
                (2, "a") => "à".into(),
                _ => format!("{accent}{plain}"),
            };
            Some(Typed { text, waiting: 0 })
        }
    }

    fn only(waiting: u32) -> Typed {
        Typed {
            text: String::new(),
            waiting,
        }
    }

    #[test]
    fn accents_without_a_letter() {
        assert_eq!(alone(&Accents, 1), "´");
        assert_eq!(alone(&Accents, 2), "`");
    }
}
