//! Which backs of cards there are to choose from.

use byo_kit::{tr, tr_later, trc};
/// Skin tones that a picture can have, as in Unicode. Without one, it is yellow.
pub const TONES: [(&str, &str); 6] = [
    ("", tr_later!("Yellow")),
    ("light", tr_later!("skin tone", "Light")),
    // Translators: A skin tone
    ("medium-light", tr_later!("Medium-light")),
    ("medium", tr_later!("skin tone", "Medium")),
    // Translators: A skin tone
    ("medium-dark", tr_later!("Medium-dark")),
    ("dark", tr_later!("skin tone", "Dark")),
];

const START: &str = "back-";

/// What the second picture of one that moves ends with
const SECOND: &str = "-2";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Back {
    /// Without what all of them start with, such as `robot`
    pub name: String,
    /// It moves now and then.
    pub moves: bool,
    /// It comes in several.
    pub has_tones: bool,
}

/// From the names of all pictures, which can have others among them
pub fn all<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<Back> {
    let backs = names.into_iter().filter_map(|n| n.strip_prefix(START));
    let names: Vec<&str> = backs.collect();
    let is_there = |name: &str| names.contains(&name);
    let firsts = names.iter().filter(|name| {
        let is_second = name.strip_suffix(SECOND).is_some_and(is_there);
        !is_second && split(name, is_there).1.is_empty()
    });
    let backs = firsts.map(|name| Back {
        name: (*name).to_owned(),
        moves: is_there(&format!("{name}{SECOND}")),
        has_tones: TONES[1..]
            .iter()
            .any(|(t, _)| is_there(&format!("{name}-{t}"))),
    });
    backs.collect()
}

/// A name without its tone, and the tone, if `is_there` knows the first of these
pub fn split(name: &str, is_there: impl Fn(&str) -> bool) -> (&str, &str) {
    let tones = TONES[1..].iter();
    let found = tones.filter_map(|(tone, _)| {
        let start = name.strip_suffix(tone)?.strip_suffix('-')?;
        is_there(start).then_some((start, *tone))
    });
    // `medium-dark` ends with `dark`, too.
    let found = found.max_by_key(|(_, tone)| tone.len());
    found.unwrap_or((name, ""))
}

pub fn with_tone(name: &str, tone: &str) -> String {
    match tone.is_empty() {
        true => name.to_owned(),
        false => format!("{name}-{tone}"),
    }
}

/// What the picture is called
pub fn picture(name: &str, is_second: bool) -> String {
    let end = if is_second { SECOND } else { "" };
    format!("{START}{name}{end}")
}

/// How to say it
pub fn label(name: &str) -> String {
    let known = match name {
        "castle" => trc!("picture", "Castle"),
        // Translators: A pattern on the back of playing cards, not the suit
        "diamonds" => tr!("Diamonds"),
        "fish" => tr!("Fish"),
        "leaves" => tr!("Leaves"),
        "night" => tr!("Night"),
        "robot" => tr!("Robot"),
        "waves" => tr!("Waves"),
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    // Others can be from anywhere.
    let name = name.replace(['-', '_'], " ");
    let mut letters = name.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// For how many tenths of a second one is at rest, and then shows its second picture. Machines never stop, and
/// all others surprise those who had stopped looking.
pub fn rhythm(name: &str) -> (u64, u64) {
    match name {
        "robot" => (10, 10),
        "castle" => (8, 4),
        _ => (120, 8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families() {
        let names = [
            "back-castle",
            "back-castle-2",
            "back-route-2",
            "back-sleeve",
            "back-sleeve-2",
            "back-sleeve-dark",
            "back-sleeve-dark-2",
            "back-sleeve-medium-dark",
            "back-sleeve-medium-dark-2",
            "back-very-dark",
            "spades-a",
        ];
        let found = all(names);
        let found: Vec<_> = found
            .iter()
            .map(|b| (&*b.name, b.moves, b.has_tones))
            .collect();
        let wanted = [
            ("castle", true, false),
            ("route-2", false, false),
            ("sleeve", true, true),
            ("very-dark", false, false),
        ];
        assert_eq!(found, wanted);
    }

    #[test]
    fn tones() {
        let is_there = |name: &str| name == "sleeve";
        assert_eq!(split("sleeve", is_there), ("sleeve", ""));
        assert_eq!(split("sleeve-dark", is_there), ("sleeve", "dark"));
        assert_eq!(
            split("sleeve-medium-dark", is_there),
            ("sleeve", "medium-dark")
        );
        assert_eq!(split("very-dark", is_there), ("very-dark", ""));
        assert_eq!(with_tone("sleeve", "dark"), "sleeve-dark");
        assert_eq!(with_tone("sleeve", ""), "sleeve");
        assert_eq!(picture("sleeve-dark", true), "back-sleeve-dark-2");
        assert_eq!(label("palm-beach"), "Palm beach");
    }
}
