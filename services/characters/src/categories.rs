//! What characters are sorted into: groups of emoji, kinds of symbols, scripts and blocks.

use crate::data::{DATA, Item};
use crate::used::Used;
use byo_kit::{tr, tr_later, tr_now};

pub const RECENT: &str = "recent";
pub const FAVORITES: &str = "favorites";
pub const SYMBOLS: &str = "symbols";
/// The first group of emoji
pub const SMILEYS: &str = "emoji-smileys";

#[derive(Debug, Clone, PartialEq)]
pub struct Category {
    pub id: String,
    pub label: String,
    /// The heading that it is below, in English, as it is also a key
    pub group: &'static str,
    /// A character that stands for it, or nothing
    pub glyph: String,
}

/// The groups of emoji in the order of the table, with what they are called here
static EMOJI: [(&str, &str, &str); 9] = [
    ("smileys", tr_later!("Smileys and Emotion"), "😀"),
    ("people", tr_later!("People and Body"), "👋"),
    ("nature", tr_later!("Animals and Nature"), "🐻"),
    ("food", tr_later!("Food and Drink"), "🍔"),
    ("travel", tr_later!("Travel and Places"), "🚗"),
    // Translators: A group of emoji, such as sports and games
    ("activities", tr_later!("Activities"), "⚽"),
    ("objects", tr_later!("Objects"), "💡"),
    ("signs", tr_later!("Symbols and Signs"), "🔣"),
    // Translators: A group of emoji: flags of countries
    ("flags", tr_later!("Flags"), "🏁"),
];

/// What most people look for, in this order
const COMMON: &str = "←→↑↓↔↕⇐⇒⇔↩↪⟲⟳✓✗★☆♥♡•·…–—‘’“”‚„«»‹›¿¡§¶†‡©®™°′″‰№\
                      ±×÷−≈≠≡≤≥<>∞√∑∏∫∂∆∇∈∉∩∪⊂⊃∀∃∅¬∧∨πµΩαβγδλσφω\
                      €£¥¢₿₹¤½⅓⅔¼¾⅛¹²³⁴⁰ⁿ₁₂₃ªº\
                      ■□▪▲△▶▷▼▽◀◁◆◇●○◉♠♣♦♪♫☀☁☂☎☐☑☒⚠⌘⌥⇧⌃⌫⌦⎋⏎⇥␣";

/// How to find those of a kind: a range, and what they have to be
type Rule = (u32, u32, fn(u32) -> bool);

fn any(_: u32) -> bool {
    true
}

fn is_arrow(code: u32) -> bool {
    DATA.name(code).is_some_and(|n| n.contains("ARROW"))
}

fn is_math(code: u32) -> bool {
    let is_wide = (0xfb00..=0xffff).contains(&code);
    DATA.category(code) == "Sm" && !is_wide && !is_arrow(code)
}

fn is_currency(code: u32) -> bool {
    DATA.category(code) == "Sc"
}

/// Those that aren't for one script only
fn is_punctuation(code: u32) -> bool {
    DATA.category(code).starts_with('P') && DATA.script(code) == Some("Common")
}

fn is_accent(code: u32) -> bool {
    let is_selector = matches!(code, 0xfe00..=0xfe0f | 0xe0100..=0xe01ef);
    matches!(DATA.category(code), "Mn" | "Me")
        && DATA.script(code) == Some("Inherited")
        && !is_selector
}

fn is_space(code: u32) -> bool {
    let is_tag = (0xe0000..=0xe007f).contains(&code);
    matches!(DATA.category(code), "Zs" | "Zl" | "Zp" | "Cf") && !is_tag
}

/// An ID, a label, a character for it, and which there are
type Kind = (&'static str, &'static str, &'static str, &'static [Rule]);

static KINDS: [Kind; 16] = [
    (
        "arrows",
        tr_later!("Arrows"),
        "→",
        &[
            (0x2190, 0x21ff, any),
            (0x27f0, 0x27ff, any),
            (0x2900, 0x297f, any),
            (0x2b00, 0x2bff, is_arrow),
            (0x1f800, 0x1f8ff, any),
        ],
    ),
    ("math", tr_later!("Math"), "∑", &[(0, 0x1cfff, is_math)]),
    (
        "currency",
        tr_later!("characters", "Currency"),
        "€",
        &[(0, 0x1ffff, is_currency)],
    ),
    (
        "punctuation",
        tr_later!("Punctuation"),
        "§",
        &[(0, 0x1ffff, is_punctuation)],
    ),
    (
        "numbers",
        tr_later!("Numbers"),
        "½",
        &[
            (0xb2, 0xb3, any),
            (0xb9, 0xb9, any),
            (0xbc, 0xbe, any),
            (0x2070, 0x209f, any),
            (0x2150, 0x218f, any),
            (0x2460, 0x24ff, any),
            (0x2776, 0x2793, any),
            (0x1f100, 0x1f10c, any),
        ],
    ),
    (
        "letterlike",
        tr_later!("Letterlike Symbols"),
        "ℝ",
        &[
            (0x2100, 0x214f, any),
            (0x1d400, 0x1d7ff, any),
            (0x1f110, 0x1f1a5, any),
        ],
    ),
    (
        "shapes",
        tr_later!("Shapes"),
        "▲",
        &[
            (0x25a0, 0x25ff, any),
            (0x2b12, 0x2b2f, any),
            (0x2b50, 0x2b59, any),
            (0x1f780, 0x1f7ff, any),
        ],
    ),
    (
        "stars",
        tr_later!("Stars and Ornaments"),
        "✶",
        &[
            (0x2600, 0x2653, any),
            (0x2660, 0x2668, any),
            (0x2670, 0x267f, any),
            (0x2686, 0x26ff, any),
            (0x2700, 0x2775, any),
            (0x1f650, 0x1f67f, any),
        ],
    ),
    (
        "technical",
        // Translators: A category of characters, such as ⌘
        tr_later!("Technical"),
        "⌘",
        &[(0x2300, 0x23ff, any), (0x2400, 0x245f, any)],
    ),
    (
        "lines",
        tr_later!("Lines and Blocks"),
        "┼",
        &[
            (0x2500, 0x259f, any),
            (0x1fb00, 0x1fbff, any),
            (0x1cc00, 0x1ceaf, any),
        ],
    ),
    (
        "music",
        tr_later!("Music"),
        "♫",
        &[(0x2669, 0x266f, any), (0x1d100, 0x1d1ff, any)],
    ),
    (
        "games",
        tr_later!("Games"),
        "♞",
        &[
            (0x2654, 0x265f, any),
            (0x2680, 0x2685, any),
            (0x1fa00, 0x1fa6f, any),
            (0x1f000, 0x1f0ff, any),
        ],
    ),
    (
        "braille",
        tr_later!("Braille"),
        "⠿",
        &[(0x2800, 0x28ff, any)],
    ),
    (
        "phonetics",
        tr_later!("Phonetics"),
        "ə",
        &[
            (0x250, 0x2ff, any),
            (0x1d00, 0x1dbf, any),
            (0x10780, 0x107bf, any),
            (0x1df00, 0x1dfff, any),
        ],
    ),
    (
        "accents",
        tr_later!("Combining Accents"),
        "ö",
        &[(0x300, 0x1ffff, is_accent)],
    ),
    (
        "spaces",
        tr_later!("Spaces and Invisible Characters"),
        "␣",
        &[(0, 0xe0fff, is_space)],
    ),
];

fn block_id(first: u32) -> String {
    format!("block-{first:04X}")
}

fn script_id(name: &str) -> String {
    format!("script-{}", name.to_lowercase().replace(' ', "-"))
}

/// The block of a character
pub fn block_of(code: u32) -> Option<String> {
    DATA.block(code).map(|b| block_id(b.first))
}

/// The group of an emoji
pub fn group_of(item: Item) -> Option<String> {
    let Item::Emoji(number) = item else {
        return None;
    };
    let mut groups = DATA.groups.iter().zip(EMOJI);
    let (_, (id, ..)) = groups.find(|((_, range), _)| range.contains(&number))?;
    Some(format!("emoji-{id}"))
}

/// All that there are, in the order that they are shown in
pub fn all() -> Vec<Category> {
    let one = |id: &str, label: &str, group, glyph: &str| Category {
        id: id.to_owned(),
        label: label.to_owned(),
        group,
        glyph: glyph.to_owned(),
    };
    let mut all = vec![
        one(RECENT, tr!("Recently Used"), "", "🕘"),
        one(FAVORITES, tr!("Favorites"), "", "⭐"),
    ];
    all.extend(
        EMOJI.map(|(id, label, glyph)| one(&format!("emoji-{id}"), tr_now!(label), "Emoji", glyph)),
    );
    all.push(one(SYMBOLS, tr!("Common Symbols"), "Symbols", "★"));
    let kinds = KINDS.iter();
    all.extend(kinds.map(|(id, label, glyph, _)| one(id, tr_now!(label), "Symbols", glyph)));
    let scripts = DATA.scripts.iter();
    let scripts = scripts.filter(|s| !matches!(s.name, "Common" | "Inherited"));
    all.extend(scripts.map(|script| {
        let mut codes = script.spans.iter().flat_map(|(first, last)| *first..=*last);
        let letter = codes.find(|c| DATA.category(*c).starts_with('L'));
        let glyph = letter.and_then(char::from_u32).map(String::from);
        one(
            &script_id(script.name),
            script.name,
            "Scripts",
            &glyph.unwrap_or_default(),
        )
    }));
    let blocks = DATA.blocks.iter();
    all.extend(blocks.map(|b| one(&block_id(b.first), b.name, "Blocks", "")));
    all
}

pub fn find(id: &str) -> Option<Category> {
    all().into_iter().find(|c| c.id == id)
}

fn is_assigned(code: &u32) -> bool {
    DATA.category(*code) != "Cn"
}

/// What is in one. There is nothing in those that don't exist.
pub fn items(id: &str, used: &Used) -> Vec<Item> {
    let of_texts = |texts: &[String]| {
        let items = texts.iter().filter_map(|t| DATA.item(t));
        items.map(|(item, _)| item).collect()
    };
    match id {
        RECENT => return of_texts(&used.recent),
        FAVORITES => return of_texts(&used.favorites),
        SYMBOLS => return COMMON.chars().map(|c| Item::Char(c.into())).collect(),
        _ => {}
    }
    if let Some(name) = id.strip_prefix("emoji-") {
        let mut groups = DATA.groups.iter().zip(EMOJI);
        let group = groups.find(|(_, (id, ..))| *id == name);
        let range = group.map_or(0..0, |((_, range), _)| range.clone());
        return range.map(Item::Emoji).collect();
    }
    if let Some(first) = id.strip_prefix("block-") {
        let first = u32::from_str_radix(first, 16).ok();
        let block = DATA.blocks.iter().find(|b| Some(b.first) == first);
        // Those that are missing are shown, too, as the order in it means something.
        return block.map_or(Vec::new(), |b| (b.first..=b.last).map(Item::Char).collect());
    }
    if id.starts_with("script-") {
        let script = DATA.scripts.iter().find(|s| script_id(s.name) == id);
        let spans = script.map(|s| s.spans.as_slice()).unwrap_or_default();
        let codes = spans.iter().flat_map(|(first, last)| *first..=*last);
        return codes.filter(is_assigned).map(Item::Char).collect();
    }
    let kind = KINDS.iter().find(|(name, ..)| *name == id);
    let rules = kind.map(|(.., rules)| *rules).unwrap_or_default();
    let codes = rules.iter().flat_map(|(first, last, is_one)| {
        let codes = (*first..=*last).filter(is_assigned);
        codes.filter(move |c| is_one(*c))
    });
    codes.map(Item::Char).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn there_is_something_in_each() {
        let all = all();
        let ids: HashSet<_> = all.iter().map(|c| &c.id).collect();
        assert_eq!(ids.len(), all.len(), "they are all different");
        for category in all.iter().skip(2) {
            let items = items(&category.id, &Used::default());
            assert!(!items.is_empty(), "{category:?}");
        }
        assert!(items("what-ever", &Used::default()).is_empty());
        assert!(items("block-xyz", &Used::default()).is_empty());
        let names = DATA.groups.iter().map(|(name, _)| *name);
        assert_eq!(names.last(), Some("Flags"), "as many as in EMOJI");
        assert_eq!(DATA.groups.len(), EMOJI.len());
    }

    #[test]
    fn the_right_ones() {
        let has = |id: &str, c: char| items(id, &Used::default()).contains(&Item::Char(c.into()));
        for (id, c) in [
            ("arrows", '→'),
            ("math", '∑'),
            ("math", '+'),
            ("currency", '$'),
            ("currency", '€'),
            ("punctuation", '…'),
            ("numbers", '½'),
            ("accents", '\u{301}'),
            ("spaces", '\u{a0}'),
            ("script-greek", 'λ'),
            ("block-0000", 'a'),
            ("block-0370", '\u{378}'),
        ] {
            assert!(has(id, c), "{c:?} in {id}");
        }
        assert!(!has("math", '→') && !has("script-greek", 'a'));
        assert_eq!(block_of('→' as u32).as_deref(), Some("block-2190"));
        let (wave, _) = DATA.item("👋").unwrap();
        assert_eq!(group_of(wave).as_deref(), Some("emoji-people"));
        assert_eq!(
            items(SMILEYS, &Used::default())[0],
            DATA.item("😀").unwrap().0
        );
    }

    #[test]
    fn common_symbols_are_there_once() {
        let items = items(SYMBOLS, &Used::default());
        let different: HashSet<_> = items.iter().collect();
        assert_eq!(different.len(), items.len());
        assert!(
            items
                .iter()
                .all(|i| matches!(i, Item::Char(c) if DATA.name(*c).is_some()))
        );
    }

    #[test]
    fn used_ones_come_in_their_order() {
        let mut used = Used::default();
        used.note("→");
        used.note("👋🏽");
        let wave = DATA.item("👋").unwrap().0;
        assert_eq!(items(RECENT, &used), [wave, Item::Char(0x2192)]);
    }
}
