//! Zhuyin (bopomofo), the phonetic letters of Taiwan: from the keys of the standard (Dachen) keyboard, and to pinyin.
//!
//! `Chinese` also takes these letters themselves.

const INITIALS: &str = "ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙ";
const LATIN_INITIALS: [&str; 21] = [
    "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "h", "j", "q", "x", "zh", "ch", "sh", "r",
    "z", "c", "s",
];
const MEDIALS: &str = "ㄧㄨㄩ";
const FINALS: &str = "ㄚㄛㄜㄝㄞㄟㄠㄡㄢㄣㄤㄥㄦ";
/// First to fifth. The first is usually not written, but it has a key.
const TONES: &str = "ˉˊˇˋ˙";

/// What a key means on the standard keyboard. The space bar is the first tone.
pub fn bopomofo(key: char) -> Option<char> {
    const KEYS: &str = "1qaz2wsxedcrfv5tgbyhnujm8ik,9ol.0p;/- 6347";
    const LETTERS: &str =
        "ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙㄧㄨㄩㄚㄛㄜㄝㄞㄟㄠㄡㄢㄣㄤㄥㄦˉˊˇˋ˙";
    let index = KEYS
        .chars()
        .position(|other| other == key.to_ascii_lowercase())?;
    LETTERS.chars().nth(index)
}

/// Where in a syllable a letter goes: initial, medial, final and tone.
pub fn place(letter: char) -> Option<usize> {
    [INITIALS, MEDIALS, FINALS, TONES]
        .iter()
        .position(|letters| letters.contains(letter))
}

/// The letters of pinyin for the first one of a syllable, if it isn't a vowel.
pub(crate) fn initial(letter: char) -> Option<&'static str> {
    let index = INITIALS.chars().position(|other| other == letter)?;
    LATIN_INITIALS.get(index).copied()
}

/// One syllable as pinyin, with the number of its tone if there is one: `ㄋㄧˇ` is `ni3`. `None` if it isn't a syllable, or
/// not a whole one. ü is `v`, as on keyboards, but `u` after j, q, x and y.
pub fn to_pinyin(syllable: &str) -> Option<String> {
    let mut parts = [None; 4];
    let mut last = None;
    for letter in syllable.chars() {
        let place = place(letter)?;
        if last >= Some(place) {
            return None;
        }
        last = Some(place);
        parts[place] = Some(letter);
    }
    let [initial, medial, rest, tone] = parts;
    let initial = initial.and_then(self::initial).unwrap_or("");
    let sound = match (medial, rest) {
        (None, None) if matches!(initial, "zh" | "ch" | "sh" | "r" | "z" | "c" | "s") => "i",
        (None, Some(rest)) => match rest {
            'ㄚ' => "a",
            'ㄛ' => "o",
            'ㄜ' => "e",
            'ㄝ' if initial.is_empty() => "e",
            'ㄞ' => "ai",
            'ㄟ' => "ei",
            'ㄠ' => "ao",
            'ㄡ' => "ou",
            'ㄢ' => "an",
            'ㄣ' => "en",
            'ㄤ' => "ang",
            'ㄥ' => "eng",
            'ㄦ' if initial.is_empty() => "er",
            _ => return None,
        },
        (Some('ㄧ'), rest) => match rest {
            None => "i",
            Some('ㄚ') => "ia",
            Some('ㄛ') => "io",
            Some('ㄝ') => "ie",
            Some('ㄞ') => "iai",
            Some('ㄠ') => "iao",
            Some('ㄡ') => "iu",
            Some('ㄢ') => "ian",
            Some('ㄣ') => "in",
            Some('ㄤ') => "iang",
            Some('ㄥ') => "ing",
            _ => return None,
        },
        (Some('ㄨ'), rest) => match rest {
            None => "u",
            Some('ㄚ') => "ua",
            Some('ㄛ') => "uo",
            Some('ㄞ') => "uai",
            Some('ㄟ') => "ui",
            Some('ㄢ') => "uan",
            Some('ㄣ') => "un",
            Some('ㄤ') => "uang",
            Some('ㄥ') if initial.is_empty() => "ueng",
            Some('ㄥ') => "ong",
            _ => return None,
        },
        (Some('ㄩ'), rest) => match rest {
            None => "v",
            Some('ㄝ') => "ve",
            Some('ㄢ') => "van",
            Some('ㄣ') => "vn",
            Some('ㄥ') => "iong",
            _ => return None,
        },
        _ => return None,
    };
    let mut out = match (initial, sound) {
        ("", "i") => "yi".into(),
        ("", "in") => "yin".into(),
        ("", "ing") => "ying".into(),
        ("", "iu") => "you".into(),
        ("", "u") => "wu".into(),
        ("", "ui") => "wei".into(),
        ("", "un") => "wen".into(),
        ("", "v") => "yu".into(),
        ("", "ve") => "yue".into(),
        ("", "van") => "yuan".into(),
        ("", "vn") => "yun".into(),
        ("", _) if sound.starts_with('i') => format!("y{}", &sound[1..]),
        ("", _) if sound.starts_with('u') => format!("w{}", &sound[1..]),
        ("j" | "q" | "x", _) => format!("{initial}{}", sound.replace('v', "u")),
        _ => format!("{initial}{sound}"),
    };
    if let Some(tone) = tone {
        out.push_str(&(TONES.chars().position(|other| other == tone)? + 1).to_string());
    }
    Some(out)
}

/// What is typed with the standard keyboard. As usual, the parts of a syllable can come in any order, and one that is typed
/// again replaces what was there. A tone ends the syllable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zhuyin {
    text: String,
}

impl Zhuyin {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns whether the key means anything here. A tone without a syllable before it doesn't.
    pub fn feed(&mut self, key: char) -> bool {
        let Some(letter) = bopomofo(key) else {
            return false;
        };
        let Some(new) = place(letter) else {
            return false;
        };
        let start = self.last_start();
        let syllable = &self.text[start..];
        if syllable.is_empty() && new == 3 {
            return false;
        }
        let mut letters: Vec<char> = syllable
            .chars()
            .filter(|&other| place(other) != Some(new))
            .collect();
        letters.push(letter);
        letters.sort_by_key(|&letter| place(letter));
        self.text.truncate(start);
        self.text.extend(letters);
        true
    }

    /// Where the syllable begins that isn't finished.
    fn last_start(&self) -> usize {
        self.text
            .char_indices()
            .rfind(|(_, letter)| place(*letter) == Some(3))
            .map_or(0, |(index, tone)| index + tone.len_utf8())
    }

    pub fn backspace(&mut self) {
        self.text.pop();
    }

    /// The letters, as `Chinese` takes them
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn clear(&mut self) {
        self.text.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard() {
        let mut zhuyin = Zhuyin::new();
        for key in "su3cl3".chars() {
            assert!(zhuyin.feed(key));
        }
        assert_eq!(zhuyin.text(), "ㄋㄧˇㄏㄠˇ");
        assert!(!zhuyin.feed('3'));
        assert!(!zhuyin.feed('='));
        // In another order, and with a mistake that is corrected
        zhuyin.clear();
        for key in "lac4".chars() {
            zhuyin.feed(key);
        }
        assert_eq!(zhuyin.text(), "ㄏㄠˋ");
        zhuyin.backspace();
        zhuyin.feed(' ');
        assert_eq!(zhuyin.text(), "ㄏㄠˉ");
    }

    #[test]
    fn every_key_is_a_letter() {
        let mut letters: Vec<char> = (' '..='~')
            .filter(|key| !key.is_ascii_uppercase())
            .filter_map(bopomofo)
            .collect();
        assert_eq!(letters.len(), 42);
        assert!(letters.iter().all(|&letter| place(letter).is_some()));
        letters.sort_unstable();
        letters.dedup();
        assert_eq!(letters.len(), 42);
    }

    #[test]
    fn pinyin() {
        for (bopomofo, pinyin) in [
            ("ㄋㄧˇ", Some("ni3")),
            ("ㄏㄠˇ", Some("hao3")),
            ("ㄓˉ", Some("zhi1")),
            ("ㄕ", Some("shi")),
            ("ㄩㄥˋ", Some("yong4")),
            ("ㄒㄩㄥˊ", Some("xiong2")),
            ("ㄓㄨㄥ", Some("zhong")),
            ("ㄨㄥ", Some("weng")),
            ("ㄌㄩˋ", Some("lv4")),
            ("ㄌㄩㄝˋ", Some("lve4")),
            ("ㄑㄩˋ", Some("qu4")),
            ("ㄐㄩㄣ", Some("jun")),
            ("ㄧㄡˇ", Some("you3")),
            ("ㄌㄧㄡˋ", Some("liu4")),
            ("ㄨㄟˋ", Some("wei4")),
            ("ㄉㄨㄟˋ", Some("dui4")),
            ("ㄅㄛ", Some("bo")),
            ("ㄦˋ", Some("er4")),
            ("ㄇㄜ˙", Some("me5")),
            ("ㄧㄝˇ", Some("ye3")),
            ("ㄋ", None),
            ("ㄧㄋ", None),
            ("a", None),
        ] {
            assert_eq!(to_pinyin(bopomofo).as_deref(), pinyin, "{bopomofo}");
        }
    }
}
