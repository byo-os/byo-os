//! Lists in alphabetical order: which letter a name is below, and where each one begins, for `sections` of a `list-view`. See
//! “Letters at the side” in `services/controls/LISTS.md`.

use byo::Prop;

use crate::find::{composed, simplify};
use crate::out::val;

/// For all that don't begin with a letter
const OTHER: &str = "#";

/// The first consonants of Korean syllables, in the order of Unicode. Those that are written twice are below the single one.
const KOREAN: [&str; 19] = [
    "ㄱ", "ㄱ", "ㄴ", "ㄷ", "ㄷ", "ㄹ", "ㅁ", "ㅂ", "ㅂ", "ㅅ", "ㅅ", "ㅇ", "ㅈ", "ㅈ", "ㅊ", "ㅋ",
    "ㅌ", "ㅍ", "ㅎ",
];
/// How many syllables begin with each of them
const SYLLABLES: usize = 588;

/// The letter that a name is below, without accents unless the language counts it as another letter, or `#`
pub fn letter(name: &str) -> String {
    let small = name.trim().chars().take(1).collect::<String>();
    let own = composed(&small).into_iter().next();
    let first = match own {
        Some(letter) if crate::localized::alphabet().has(letter) => Some(letter),
        _ => simplify(name.trim()).chars().next(),
    };
    let Some(first) = first.filter(|c| c.is_alphabetic()) else {
        return OTHER.to_owned();
    };
    match first {
        '가'..='힣' => KOREAN[(first as usize - '가' as usize) / SYLLABLES].to_owned(),
        _ => first.to_uppercase().collect(),
    }
}

/// Where letters begin in a list
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sections(Vec<(usize, String)>);

impl Sections {
    /// The item `index` is below this letter. Only the first one of each counts, so it can be called for all of them.
    pub fn add(&mut self, index: usize, letter: &str) {
        // Most are below the same one as the one before.
        if !self.0.iter().rev().any(|(_, l)| l == letter) {
            self.0.push((index, letter.to_owned()));
        }
    }

    /// For a list of `count` items
    pub fn prop(&self, count: usize) -> Prop {
        let all = self.with_latin(count);
        let lines: Vec<String> = all.iter().map(|(at, l)| format!("{at} {l}")).collect();
        val("sections", lines.join("\n"))
    }

    /// If there is any from A to Z, also the others, which go to what comes after them.
    fn with_latin(&self, count: usize) -> Vec<(usize, String)> {
        let latin = |label: &str| match label.as_bytes() {
            [c @ b'A'..=b'Z'] => Some(*c),
            _ => None,
        };
        let known: Vec<u8> = self.0.iter().filter_map(|(_, l)| latin(l)).collect();
        if known.is_empty() || !known.is_sorted() {
            return self.0.clone();
        }
        let mut all = Vec::new();
        let mut next = b'A';
        let mut missing = known.len();
        let empty = |letters: std::ops::Range<u8>, at: usize| {
            letters.map(move |c| (at, char::from(c).to_string()))
        };
        for (i, (at, label)) in self.0.iter().enumerate() {
            if let Some(c) = latin(label) {
                all.extend(empty(next..c, *at));
                (next, missing) = (c + 1, missing - 1);
            }
            all.push((*at, label.clone()));
            if missing == 0 && next <= b'Z' {
                let after = self.0.get(i + 1).map_or(count, |(at, _)| *at);
                all.extend(empty(next..b'Z' + 1, after));
                next = b'Z' + 1;
            }
        }
        all
    }
}

/// The prop for a list of items with these names, in their order
pub fn sections<S: AsRef<str>>(names: impl IntoIterator<Item = S>) -> Prop {
    let mut all = Sections::default();
    let mut count = 0;
    for name in names {
        all.add(count, &letter(name.as_ref()));
        count += 1;
    }
    all.prop(count)
}

/// The prop for a list in another order, such as while someone searches
pub fn none() -> Prop {
    val("sections", "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(names: &[&str]) -> Vec<String> {
        match sections(names) {
            Prop::Value { value, .. } => value.lines().map(str::to_owned).collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn letters_of_names() {
        assert_eq!(letter(" émile"), "E");
        assert_eq!(letter("Zoë"), "Z");
        assert_eq!(letter("7zip"), "#");
        assert_eq!(letter(""), "#");
        assert_eq!(letter("юлия"), "Ю");
        assert_eq!(letter("カメラ"), "か");
        let in_language = |code: &str, name: &str| crate::localized::within(code, || letter(name));
        assert_eq!(in_language("sv", "Örebro"), "Ö");
        assert_eq!(in_language("de", "Österreich"), "O");
        assert_eq!(letter("김민준"), "ㄱ");
        assert_eq!(letter("쌍둥이"), "ㅅ");
        assert_eq!(letter("힣"), "ㅎ");
    }

    #[test]
    fn all_from_a_to_z() {
        let all = lines(&["1Password", "Ana", "Álvaro", "Cem", "Юлия"]);
        assert_eq!(all.len(), 28);
        assert_eq!(all[..5], ["0 #", "1 A", "3 B", "3 C", "4 D"]);
        // Those at the end go to what comes after them.
        assert_eq!(all[26..], ["4 Z", "4 Ю"]);
        assert_eq!(lines(&["Zoe"]).last().unwrap(), "0 Z");
        assert_eq!(lines(&["Ana"]).last().unwrap(), "1 Z");
    }

    #[test]
    fn other_scripts_have_their_own() {
        assert_eq!(lines(&["Анна", "Борис", "Белла"]), ["0 А", "1 Б"]);
        // One that comes again further down is only there once.
        assert_eq!(lines(&["б", "а", "б"]), ["0 Б", "1 А"]);
        assert!(lines(&[]).is_empty());
    }
}
