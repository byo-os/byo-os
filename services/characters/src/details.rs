//! What there is to say about one character, and how to show it.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::{tr, trc};

use crate::categories;
use crate::data::{DATA, Item, LAST, codes};
use crate::used::Used;

/// How many related ones are shown at most
const RELATED: usize = 24;

/// What is in a cell
#[derive(Debug, Clone, PartialEq)]
pub enum Look {
    Text(String),
    /// It can't be seen itself, so this stands for it.
    Label(String),
}

impl Look {
    pub fn text(&self) -> &str {
        match self {
            Self::Text(text) | Self::Label(text) => text,
        }
    }
}

/// Letters and accents that look like nothing
fn is_blank(code: u32) -> bool {
    matches!(
        code,
        0x34f | 0x115f | 0x1160 | 0x17b4 | 0x17b5 | 0x180b..=0x180f | 0x2800 | 0x3164 | 0xffa0
            | 0xfe00..=0xfe0f | 0xfffc | 0xe0100..=0xe01ef
    )
}

/// Marks of Arabic and so on that belong to a number, and can be seen
fn is_sign(code: u32) -> bool {
    matches!(
        code,
        0x600..=0x605 | 0x6dd | 0x70f | 0x890 | 0x891 | 0x8e2 | 0x110bd | 0x110cd
    )
}

pub fn look(item: Item, tone: usize) -> Look {
    let text = DATA.text(item, tone);
    let Item::Char(code) = item else {
        return Look::Text(text);
    };
    let category = DATA.category(code);
    let is_hidden = matches!(category, "Cc" | "Cs" | "Co" | "Cn" | "Zs" | "Zl" | "Zp")
        || category == "Cf" && !is_sign(code)
        || is_blank(code);
    if is_hidden {
        let short = DATA.note(code).map_or("", |n| n.short);
        return Look::Label(match short {
            "" => format!("{code:04X}"),
            short => short.to_owned(),
        });
    }
    match category {
        // They need something to be on.
        "Mn" | "Mc" | "Me" => Look::Text(format!("\u{25cc}{text}")),
        _ => Look::Text(text),
    }
}

/// Unicode has names only in capitals, which are hard to read.
fn in_words(name: &str) -> String {
    let has_capital = name.contains("CAPITAL");
    let word = |(i, word): (usize, &str)| {
        let has_digit = |text: &str| text.contains(|c: char| c.is_ascii_digit());
        // Such as IDEOGRAPH-4E00
        if let Some((word, code)) = word.split_once('-').filter(|(_, code)| has_digit(code)) {
            return format!("{}-{code}", word.to_lowercase());
        }
        let is_letter = word.len() == 1 && has_capital;
        if has_digit(word) || is_letter || matches!(word, "CJK" | "IPA" | "TV" | "SOS" | "OCR") {
            return word.to_owned();
        }
        let small = word.to_lowercase();
        match i {
            0 => capitalized(&small),
            _ => small,
        }
    };
    let words: Vec<_> = name.split(' ').enumerate().map(word).collect();
    words.join(" ")
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

/// What to call it
pub fn title(item: Item) -> String {
    let code = match item {
        Item::Emoji(number) => return capitalized(DATA.emoji[number as usize].name),
        Item::Char(code) => code,
    };
    if let Some(name) = DATA.name(code) {
        return in_words(&name);
    }
    if let Some(name) = DATA.note(code).and_then(|n| n.names.split('|').next())
        && !name.is_empty()
    {
        return in_words(name);
    }
    match DATA.category(code) {
        "Cc" => tr!("Control character"),
        "Co" => tr!("Private use"),
        "Cs" => tr!("Surrogate (UTF-16)"),
        _ if code & 0xfffe == 0xfffe || (0xfdd0..=0xfdef).contains(&code) => tr!("Noncharacter"),
        // Translators: There is no character with this number in Unicode
        _ => tr!("Unassigned"),
    }
    .to_owned()
}

fn kind(category: &str) -> &'static str {
    match category {
        "Lu" => tr!("Uppercase letter"),
        "Ll" => tr!("Lowercase letter"),
        "Lt" => tr!("Titlecase letter"),
        "Lm" => tr!("Modifier letter"),
        // Translators: A kind of character, such as in an alphabet
        "Lo" => tr!("Letter"),
        "Mn" => tr!("Nonspacing mark"),
        "Mc" => tr!("Spacing mark"),
        "Me" => tr!("Enclosing mark"),
        "Nd" => tr!("Digit"),
        "Nl" => tr!("Letter number"),
        "No" => tr!("Other number"),
        "Pc" => tr!("Connector punctuation"),
        // Translators: A kind of character, such as –
        "Pd" => tr!("Dash"),
        "Ps" => tr!("Opening bracket"),
        "Pe" => tr!("Closing bracket"),
        "Pi" => tr!("Opening quote"),
        "Pf" => tr!("Closing quote"),
        "Po" => tr!("Punctuation"),
        "Sm" => tr!("Math symbol"),
        "Sc" => trc!("characters", "Currency"),
        "Sk" => tr!("Modifier symbol"),
        "So" => tr!("Symbol"),
        // Translators: The category of characters such as the space between words
        "Zs" => trc!("characters", "Space"),
        "Zl" => tr!("Line separator"),
        "Zp" => tr!("Paragraph separator"),
        "Cc" => tr!("Control character"),
        "Cf" => tr!("Format character"),
        "Cs" => tr!("Surrogate (UTF-16)"),
        "Co" => tr!("Private use"),
        _ => tr!("Unassigned"),
    }
}

fn joined(parts: impl Iterator<Item = String>) -> String {
    parts.collect::<Vec<_>>().join(" ")
}

/// Those that someone may have meant instead
fn related(item: Item) -> Vec<Item> {
    let Item::Char(code) = item else {
        return Vec::new();
    };
    let mut codes = DATA
        .note(code)
        .map(|n| n.related.clone())
        .unwrap_or_default();
    if let Some(c) = char::from_u32(code) {
        let other = c.to_uppercase().chain(c.to_lowercase());
        // Some become several, such as ß.
        let is_one = c.to_uppercase().count() == 1 && c.to_lowercase().count() == 1;
        codes.extend(other.filter(|_| is_one).map(u32::from));
    }
    if let Some(name) = DATA.name(code) {
        // The same with other accents, or without any
        let base = name.split(" WITH ").next().unwrap_or(&name);
        let is_same = |other: &str| {
            let rest = other.strip_prefix(base);
            rest.is_some_and(|r| r.is_empty() || r.starts_with(" WITH "))
        };
        codes.extend(DATA.named().filter(|(_, n)| is_same(n)).map(|(c, _)| c));
    }
    let mut found: Vec<Item> = Vec::new();
    for item in codes.into_iter().filter(|c| *c != code).map(Item::Char) {
        if found.len() < RELATED && !found.contains(&item) {
            found.push(item);
        }
    }
    found
}

/// The answer to `?character`. Lists have a line for each, and characters in them are codes.
pub fn details(text: &str, code: Option<u32>, used: &Used) -> Option<Vec<Prop>> {
    let (item, tone) = match code {
        Some(code) if code <= LAST => (Item::Char(code), 0),
        Some(_) => return None,
        None => DATA.item(text)?,
    };
    let text = DATA.text(item, tone);
    let look = look(item, tone);
    // Halves of pairs aren't text.
    let points: Vec<u32> = match item {
        Item::Char(code) => vec![code],
        Item::Emoji(_) => text.chars().map(u32::from).collect(),
    };
    let first = points.first().copied()?;
    let category = DATA.category(first);
    let is_text = !text.is_empty() && category != "Cn";
    let mut props = vec![
        val(
            "code",
            joined(points.iter().map(|c| format!("{c:X}"))).replace(' ', "-"),
        ),
        val("text", &*text),
        val("shown", look.text()),
        val("name", title(item)),
        val(
            "points",
            joined(points.iter().map(|c| format!("U+{c:04X}"))),
        ),
        val("decimal", joined(points.iter().map(u32::to_string))),
    ];
    props.extend(matches!(look, Look::Label(_)).then(|| flag("invisible")));
    if is_text {
        let entity = match item {
            Item::Char(code) => DATA.note(code).map_or("", |n| n.entity),
            Item::Emoji(_) => "",
        };
        let html = match entity {
            "" => points.iter().map(|c| format!("&#x{c:X};")).collect(),
            entity => format!("&{entity};"),
        };
        let escapes: String = points.iter().map(|c| format!("\\u{{{c:X}}}")).collect();
        props.extend([
            val("utf-8", joined(text.bytes().map(|b| format!("{b:02X}")))),
            val(
                "utf-16",
                joined(text.encode_utf16().map(|u| format!("{u:04X}"))),
            ),
            val("html", html),
            val("escape", escapes),
        ]);
    }
    if let Some(block) = DATA.block(first) {
        let id = categories::block_of(first).unwrap_or_default();
        props.extend([val("block", block.name), val("block-category", id)]);
    }
    let script = DATA
        .script(first)
        .filter(|s| !matches!(*s, "Common" | "Inherited"));
    props.extend(script.map(|s| val("script", s)));
    match item {
        Item::Char(code) => {
            props.push(val("category", format!("{} ({category})", kind(category))));
            if let Some(note) = DATA.note(code) {
                let names = note.names.split('|').filter(|n| !n.is_empty());
                let names = names.map(|n| match n.chars().any(char::is_lowercase) {
                    true => n.to_owned(),
                    false => in_words(n),
                });
                props.push(val("names", names.collect::<Vec<_>>().join("\n")));
                props.push(val("words", note.words.replace('|', "\n")));
            }
        }
        Item::Emoji(number) => {
            let emoji = &DATA.emoji[number as usize];
            let id = categories::group_of(item).unwrap_or_default();
            let mut group = categories::find(&id).map(|c| c.label).unwrap_or_default();
            // Other languages have capital letters in the middle of sentences, too.
            if byo_kit::language::main_part(&byo_kit::localized::code()) == "en" {
                group = group.to_lowercase();
            }
            props.extend([
                val("category", tr!("Emoji: {group}", group)),
                val("group-category", id),
                val("version", emoji.version),
                val("words", emoji.words.replace('|', "\n")),
            ]);
        }
    }
    if DATA.has_tones(item) {
        let tones: Vec<_> = (0..=5).map(|tone| codes(&DATA.text(item, tone))).collect();
        props.push(val("tones", tones.join("\n")));
    }
    let related = related(item);
    let lines = |of: &dyn Fn(Item) -> String| {
        let lines: Vec<_> = related.iter().map(|i| of(*i)).collect();
        lines.join("\n")
    };
    props.push(val("related", lines(&|i| codes(&DATA.text(i, 0)))));
    let shown = lines(&|i| self::look(i, 0).text().to_owned());
    props.push(val("related-shown", shown));
    props.extend(used.is_favorite(&text).then(|| flag("favorite")));
    Some(props)
}

#[cfg(test)]
mod tests {
    use byo_kit::props::{get, has};

    use super::*;

    fn of(text: &str) -> Vec<Prop> {
        details(text, None, &Used::default()).unwrap()
    }

    #[test]
    fn what_there_is_to_say() {
        let arrow = of("→");
        for (name, value) in [
            ("code", "2192"),
            ("name", "Rightwards arrow"),
            ("points", "U+2192"),
            ("decimal", "8594"),
            ("utf-8", "E2 86 92"),
            ("utf-16", "2192"),
            ("html", "&rarr;"),
            ("escape", "\\u{2192}"),
            ("block", "Arrows"),
            ("block-category", "block-2190"),
            ("category", "Math symbol (Sm)"),
        ] {
            assert_eq!(get(&arrow, name), Some(value), "{name}");
        }
        assert!(!has(&arrow, "script") && !has(&arrow, "tones") && !has(&arrow, "invisible"));
        let letter = of("É");
        assert_eq!(
            get(&letter, "name"),
            Some("Latin capital letter E with acute")
        );
        assert_eq!(get(&letter, "script"), Some("Latin"));
        let related: Vec<_> = get(&letter, "related").unwrap().lines().collect();
        assert_eq!(related[0], "E9");
        assert!(
            related.contains(&"45") && related.contains(&"CA"),
            "{related:?}"
        );
        let shown = get(&letter, "related-shown").unwrap();
        assert_eq!(shown.lines().count(), related.len());
        assert!(related.len() <= RELATED && !related.contains(&"C9"));
        assert_eq!(get(&of("ß"), "html"), Some("&szlig;"));
    }

    #[test]
    fn emoji() {
        let wave = of("👋🏽");
        assert_eq!(get(&wave, "name"), Some("Waving hand"));
        assert_eq!(get(&wave, "code"), Some("1F44B-1F3FD"));
        assert_eq!(get(&wave, "html"), Some("&#x1F44B;&#x1F3FD;"));
        assert_eq!(get(&wave, "utf-16"), Some("D83D DC4B D83C DFFD"));
        assert_eq!(get(&wave, "group-category"), Some("emoji-people"));
        assert_eq!(get(&wave, "tones").unwrap().lines().count(), 6);
        assert!(get(&wave, "words").unwrap().lines().any(|w| w == "hello"));
    }

    #[test]
    fn those_that_cannot_be_seen() {
        let look = |code: u32| look(Item::Char(code), 0);
        let label = |text: &str| Look::Label(text.to_owned());
        assert_eq!(look(0x1b), label("ESC"));
        assert_eq!(look(0xa0), label("NBSP"));
        assert_eq!(look(0x200d), label("ZWJ"));
        assert_eq!(look(0x20), label("SP"));
        assert_eq!(look(0x378), label("0378"));
        assert_eq!(look(0xd800), label("D800"));
        assert_eq!(look(0xe000), label("E000"));
        assert_eq!(look(0xfe0f), label("VS16"));
        assert_eq!(look(0x301), Look::Text("◌\u{301}".to_owned()));
        assert_eq!(look(0x41), Look::Text("A".to_owned()));
        assert_eq!(title(Item::Char(0xa)), "Line feed");
        assert_eq!(title(Item::Char(0x378)), "Unassigned");
        assert_eq!(title(Item::Char(0xffff)), "Noncharacter");
        assert_eq!(title(Item::Char(0xe000)), "Private use");
        assert_eq!(title(Item::Char(0x4e00)), "CJK unified ideograph-4E00");

        let used = Used::default();
        let half = details("", Some(0xd800), &used).unwrap();
        assert_eq!(get(&half, "points"), Some("U+D800"));
        assert!(!has(&half, "utf-8") && has(&half, "invisible"));
        assert!(details("", Some(0x110000), &used).is_none());
        assert!(details("ab", None, &used).is_none());
        assert_eq!(
            get(&of("\n"), "names").unwrap().lines().next(),
            Some("Line feed")
        );
    }

    #[test]
    fn favorites_say_so() {
        let mut used = Used::default();
        used.favor("→", true);
        assert!(has(&details("→", None, &used).unwrap(), "favorite"));
    }
}
