//! Finding characters: by their names and what else people call them, their codes, or themselves.

use std::ops::Range;
use std::sync::LazyLock;

use crate::data::{DATA, Item, LAST};

/// More than anyone looks through
const MOST: usize = 800;

/// Something that can be found by words, which are in `Index::text`
struct Entry {
    item: Item,
    name: Range<usize>,
    /// Those that aren't in its name
    more: Range<usize>,
    /// People rarely mean those that have more.
    rarity: u32,
}

/// Everything in capitals, as that is how Unicode writes names
struct Index {
    text: String,
    entries: Vec<Entry>,
}

static INDEX: LazyLock<Index> = LazyLock::new(Index::new);

impl Index {
    fn new() -> Self {
        let mut index = Self {
            text: String::new(),
            entries: Vec::new(),
        };
        for (number, emoji) in DATA.emoji.iter().enumerate() {
            index.add(Item::Emoji(number as u16), emoji.name, &[emoji.words], 0);
        }
        for (code, name) in DATA.named() {
            // Those that are emoji by themselves are there already.
            let text = DATA.text(Item::Char(code), 0);
            if matches!(DATA.item(&text), Some((Item::Emoji(_), _))) {
                continue;
            }
            let note = DATA.note(code);
            let more = note.map_or([""; 4], |n| [n.short, n.entity, n.names, n.words]);
            index.add(Item::Char(code), name, &more, rarity(code));
        }
        index
    }

    fn add(&mut self, item: Item, name: &str, more: &[&str], rarity: u32) {
        let start = self.text.len();
        self.text.push_str(&name.to_uppercase());
        let middle = self.text.len();
        for words in more.iter().filter(|w| !w.is_empty()) {
            self.text.push('|');
            self.text.push_str(&words.to_uppercase());
        }
        self.entries.push(Entry {
            item,
            name: start..middle,
            more: middle..self.text.len(),
            rarity,
        });
    }

    /// How well something fits. Less is better.
    fn rank(&self, entry: &Entry, query: &str, words: &[&str]) -> Option<u32> {
        let all = &self.text[entry.name.start..entry.more.end];
        if !words.iter().all(|w| all.contains(w)) {
            return None;
        }
        let name = &self.text[entry.name.clone()];
        let more = &self.text[entry.more.clone()];
        let count = tokens(name).count() as u32;
        if name == query {
            return Some(entry.rarity);
        }
        if more.split('|').any(|m| m == query) {
            // Symbols have few of these, and emoji all kinds of them.
            return Some(match entry.rarity {
                0 => 12 + count,
                rarity => 4 + rarity,
            });
        }
        let mut sum = 0;
        for word in words {
            let is = |t: &str| t == *word;
            let begins = |t: &str| t.starts_with(word);
            sum += match () {
                () if tokens(name).any(is) => 0,
                () if tokens(name).any(begins) => 2,
                () if tokens(more).any(is) => 3,
                () if tokens(more).any(begins) => 6,
                () => return None,
            };
        }
        Some(10 + sum * 4 + entry.rarity + count)
    }
}

fn is_between(c: char) -> bool {
    c.is_whitespace() || matches!(c, '-' | '|' | '(' | ')' | ',' | ':' | '“' | '”' | '"' | '/')
}

fn tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_between).filter(|t| !t.is_empty())
}

fn rarity(code: u32) -> u32 {
    let is_symbol = DATA.category(code).starts_with(['S', 'P']);
    let rarity = match DATA.script(code) {
        _ if code >= 0x1_0000 && !is_symbol => 24,
        Some("Common") if is_symbol => 4,
        Some("Latin" | "Greek" | "Common" | "Inherited") => 8,
        Some("Cyrillic" | "Hebrew" | "Arabic") => 12,
        _ => 20,
    };
    // Small letters are what most people type.
    rarity + u32::from(DATA.category(code) == "Lu")
}

/// Something such as `U+2192`, `0x2192`, `\u{2192}`, `&#8594;`, `&rarr;` or `2192`
fn code(text: &str) -> Option<u32> {
    let hex = |digits: &str| {
        let is_hex =
            (1..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
        u32::from_str_radix(digits, 16).ok().filter(|_| is_hex)
    };
    let lower = text.to_ascii_lowercase();
    let found = if let Some(rest) = lower.strip_prefix("&#x") {
        hex(rest.trim_end_matches(';'))
    } else if let Some(rest) = lower.strip_prefix("&#") {
        rest.trim_end_matches(';').parse().ok()
    } else if let Some(rest) = text.strip_prefix('&') {
        DATA.entity(rest.trim_end_matches(';'))
    } else if let Some(rest) = lower.strip_prefix("\\u") {
        hex(rest.trim_start_matches('{').trim_end_matches('}'))
    } else if let Some(rest) = lower.strip_prefix("u+").or(lower.strip_prefix("0x")) {
        hex(rest)
    } else if lower.len() >= 4 && lower.bytes().any(|b| b.is_ascii_digit()) {
        // Without a digit, it is rather a word, such as “face”.
        hex(&lower)
    } else {
        None
    };
    found.filter(|c| *c <= LAST)
}

/// The characters that a text is made of, each of them once
fn characters(mut text: &str) -> Vec<Item> {
    let mut found = Vec::new();
    while let Some(c) = text.chars().next() {
        let (item, length) = DATA
            .emoji_at(text)
            .unwrap_or((Item::Char(c.into()), c.len_utf8()));
        text = &text[length..];
        if !c.is_whitespace() && !found.contains(&item) && found.len() < MOST {
            found.push(item);
        }
    }
    found
}

/// Those that fit best come first.
pub fn search(text: &str) -> Vec<Item> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    if !text.is_ascii() {
        // Nothing here has names in other languages, so it is what someone wants to know about.
        return characters(text);
    }
    let mut found: Vec<Item> = code(text).map(Item::Char).into_iter().collect();
    if let [byte] = text.as_bytes() {
        found.push(Item::Char((*byte).into()));
    }
    let query = text.to_uppercase();
    let words: Vec<&str> = tokens(&query).collect();
    if !query.contains(char::is_alphanumeric) {
        // Only signs
        found.extend(characters(text));
    } else {
        let entries = INDEX.entries.iter().enumerate();
        let ranked = entries.filter_map(|(i, e)| Some((INDEX.rank(e, &query, &words)?, i)));
        let mut ranked: Vec<_> = ranked.collect();
        ranked.sort_unstable();
        found.extend(ranked.iter().map(|(_, i)| INDEX.entries[*i].item));
    }
    let mut seen = std::collections::HashSet::new();
    found.retain(|item| seen.insert(*item));
    found.truncate(MOST);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(query: &str, count: usize) -> Vec<String> {
        let found = search(query).into_iter().take(count);
        found.map(|i| DATA.text(i, 0)).collect()
    }

    #[test]
    fn by_code() {
        for query in [
            "U+2192",
            "u+2192",
            "2192",
            "0x2192",
            "\\u2192",
            "\\u{2192}",
            "&#x2192;",
            "&#8594;",
            "&rarr;",
            "→",
            " → ",
        ] {
            assert_eq!(texts(query, 1), ["→"], "{query}");
        }
        assert_eq!(texts("U+1F600", 1), ["\u{1f600}"]);
        // It isn't a character, but one can look at where it would be.
        assert_eq!(search("U+D800")[0], Item::Char(0xd800));
        assert!(search("U+110000").is_empty());
        assert_ne!(search("face")[0], Item::Char(0xface));
    }

    #[test]
    fn by_themselves() {
        assert_eq!(texts("é", 9), ["é"]);
        assert_eq!(texts("👩‍🚒é👩‍🚒 ß", 9), ["👩‍🚒", "é", "ß"]);
        assert_eq!(texts("👋🏽", 9), ["👋"]);
        assert_eq!(texts("a", 1), ["a"]);
        assert_eq!(texts("%", 1), ["%"]);
        assert_eq!(texts("->", 2), ["-", ">"]);
    }

    #[test]
    fn by_name() {
        let has = |query: &str, count: usize, wanted: &str| {
            let found = texts(query, count);
            assert!(found.iter().any(|t| t == wanted), "{query}: {found:?}");
        };
        has("rightwards arrow", 1, "→");
        has("arrow", 5, "→");
        has("euro", 1, "€");
        has("pi", 1, "π");
        has("e acute", 3, "é");
        has("LATIN SMALL LETTER E WITH ACUTE", 1, "é");
        has("em dash", 1, "—");
        has("infinity", 3, "∞");
        has("nbsp", 1, "\u{a0}");
        has("not equal", 1, "≠");
        // Half a word is enough.
        has("grinn", 5, "😀");
        has("lol", 12, "🤣");
        has("germany", 1, "🇩🇪");
        has("firefighter woman", 1, "👩‍🚒");
        assert!(search("nothing is called so").is_empty());
        assert!(search("  ").is_empty());
        assert!(search("a e").len() <= MOST);
    }

    #[test]
    fn each_only_once() {
        let all = search("arrow");
        let different: std::collections::HashSet<_> = all.iter().collect();
        assert_eq!(different.len(), all.len());
        assert!(all.len() > 200);
    }
}
