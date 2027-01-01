//! A few large keys with several letters each, as on phones without a touchscreen, and as many people in Japan, Korea and
//! China still have them: by pressing one more often, by sliding from it, or by leaving it to the dictionary.

use crate::board::{Act, Page, Sign};
use crate::layouts::Layout;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pad {
    /// Letters of an alphabet. Each press is the next one, or the dictionary finds out which one is meant.
    Several(&'static str),
    /// The same for signs and consonants, which no dictionary knows
    Turns(&'static str),
    /// Kana: the one in the middle, and those to the left, above, to the right and below
    Flick([&'static str; 5]),
    /// The last one as a small one, or with the marks that change how it is said
    Change,
    /// The letter is finished, so that the same key can begin another one. With a dictionary, it is the next word.
    Next,
}

type Cells = Vec<(f64, &'static str, Act)>;

const LATIN: [&str; 8] = ["abc", "def", "ghi", "jkl", "mno", "pqrs", "tuv", "wxyz"];
const RUSSIAN: [&str; 8] = [
    "абвг", "дежз", "ийкл", "мноп", "рсту", "фхцч", "шщъы", "ьэюя",
];
const UKRAINIAN: [&str; 8] = [
    "абвгґ",
    "дежзє",
    "ийклії",
    "мноп",
    "рсту",
    "фхцч",
    "шщ",
    "ьюя",
];
const BULGARIAN: [&str; 8] = ["абвг", "дежз", "ийкл", "мноп", "рсту", "фхцч", "шщъ", "ьюя"];
const GREEK: [&str; 8] = ["αβγ", "δεζ", "ηθι", "κλμ", "νξο", "πρσς", "τυφ", "χψω"];
const HEBREW: [&str; 8] = ["דהו", "אבג", "מםנן", "יכךל", "זחט", "רשת", "צץק", "סעפף"];

#[rustfmt::skip]
const KANA: [[&str; 5]; 10] = [
    ["あ", "い", "う", "え", "お"], ["か", "き", "く", "け", "こ"], ["さ", "し", "す", "せ", "そ"],
    ["た", "ち", "つ", "て", "と"], ["な", "に", "ぬ", "ね", "の"], ["は", "ひ", "ふ", "へ", "ほ"],
    ["ま", "み", "む", "め", "も"], ["や", "「", "ゆ", "」", "よ"], ["ら", "り", "る", "れ", "ろ"],
    ["わ", "を", "ん", "ー", "〜"],
];
const KANA_SIGNS: [&str; 5] = ["、", "。", "？", "！", "…"];

/// What the key for changes makes of a kana, one after the other
#[rustfmt::skip]
const CHANGES: [&str; 29] = [
    "あぁ", "いぃ", "うぅゔ", "えぇ", "おぉ", "かが", "きぎ", "くぐ", "けげ", "こご", "さざ", "しじ", "すず", "せぜ", "そぞ",
    "ただ", "ちぢ", "つっづ", "てで", "とど", "はばぱ", "ひびぴ", "ふぶぷ", "へべぺ", "ほぼぽ", "やゃ", "ゆゅ", "よょ", "わゎ",
];

/// What comes after a kana if it is changed
pub fn changed(kana: char) -> Option<char> {
    let all = CHANGES.iter().find(|all| all.contains(kana))?;
    let mut rest = all.chars().skip_while(|c| *c != kana).skip(1);
    rest.next().or(all.chars().next())
}

/// The letters on the keys from 2 to 9
fn letters(layout: &Layout) -> Option<[&'static str; 8]> {
    let language = layout.id.split('+').next().unwrap_or_default();
    Some(match language {
        _ if layout.has_latin() => LATIN,
        "ru" => RUSSIAN,
        "uk" => UKRAINIAN,
        "bg" | "bg-phonetic" => BULGARIAN,
        "el" => GREEK,
        "he" => HEBREW,
        _ => return None,
    })
}

/// Whether there are a few keys for it, too
pub fn has(layout: &Layout) -> bool {
    let sources = ["japanese", "korean", "pinyin", "pinyin-traditional"];
    sources.contains(&layout.id) || letters(layout).is_some()
}

fn key(pad: Pad) -> (f64, &'static str, Act) {
    (1.4, "", Act::Pad(pad))
}

fn typed(wide: f64, label: &str, text: &str) -> (f64, &'static str, Act) {
    let sign = Sign {
        label: label.to_owned(),
        text: text.to_owned(),
        ..Sign::default()
    };
    (wide, "", Act::Type(sign))
}

/// The rows, each with how wide it is together. Keys at the sides are narrower than the others.
pub fn rows(layout: &Layout, has_globe: bool) -> Vec<(f64, Cells)> {
    let globe = || match has_globe {
        true => (1.0, "globe", Act::Globe),
        false => (1.0, "", Act::Pad(Pad::Turns("@/-_:"))),
    };
    let other = || (1.0, "other", Act::Page(Page::Numbers));
    let backspace = || (1.0, "backspace", Act::Backspace);
    let space = |wide| (wide, "space", Act::Space);
    let enter = |wide| (wide, "return", Act::Return);
    let wide = 2.0 + 3.0 * 1.4;
    let rows: Vec<Cells> = match layout.id {
        "japanese" => {
            let kana = |i: usize| key(Pad::Flick(KANA[i]));
            vec![
                vec![other(), kana(0), kana(1), kana(2), backspace()],
                vec![
                    typed(1.0, "ー", "ー"),
                    kana(3),
                    kana(4),
                    kana(5),
                    space(1.0),
                ],
                vec![
                    globe(),
                    kana(6),
                    kana(7),
                    kana(8),
                    (1.0, "next", Act::Pad(Pad::Next)),
                ],
                vec![
                    (1.0, "", Act::Pad(Pad::Turns("（）・〜"))),
                    (1.4, "change", Act::Pad(Pad::Change)),
                    kana(9),
                    key(Pad::Flick(KANA_SIGNS)),
                    enter(1.0),
                ],
            ]
        }
        "korean" => {
            let turns = |all| key(Pad::Turns(all));
            let stroke = |one| typed(1.4, one, one);
            vec![
                vec![
                    other(),
                    stroke("ㅣ"),
                    stroke("ㆍ"),
                    stroke("ㅡ"),
                    backspace(),
                ],
                vec![
                    (1.0, "", Act::Pad(Pad::Turns(".,?!"))),
                    turns("ㄱㅋㄲ"),
                    turns("ㄴㄹ"),
                    turns("ㄷㅌㄸ"),
                    (1.0, "next", Act::Pad(Pad::Next)),
                ],
                vec![
                    globe(),
                    turns("ㅂㅍㅃ"),
                    turns("ㅅㅎㅆ"),
                    turns("ㅈㅊㅉ"),
                    typed(1.0, "~", "~"),
                ],
                vec![
                    (1.0, "", Act::Pad(Pad::Turns("-:;/"))),
                    turns("ㅇㅁ"),
                    space(2.8),
                    enter(1.0),
                ],
            ]
        }
        "pinyin" | "pinyin-traditional" => {
            // `byo-input` knows what these keys can stand for.
            let nine = |i: usize| {
                let sign = ["②", "③", "④", "⑤", "⑥", "⑦", "⑧", "⑨"][i];
                typed(1.4, &LATIN[i].to_uppercase(), sign)
            };
            vec![
                vec![
                    other(),
                    (1.4, "", Act::Pad(Pad::Turns("，。？！"))),
                    nine(0),
                    nine(1),
                    backspace(),
                ],
                vec![
                    (1.0, "", Act::Pad(Pad::Turns("、；：“”"))),
                    nine(2),
                    nine(3),
                    nine(4),
                    typed(1.0, "分词", "'"),
                ],
                vec![globe(), nine(5), nine(6), nine(7), typed(1.0, "…", "…")],
                vec![
                    (1.0, "", Act::Pad(Pad::Turns("（）《》"))),
                    space(3.0 * 1.4),
                    enter(1.0),
                ],
            ]
        }
        _ => {
            let all = letters(layout).unwrap_or(LATIN);
            let several = |i: usize| key(Pad::Several(all[i]));
            let signs = layout.marks;
            let shift = || match layout.has_shift {
                true => (1.0, "shift", Act::Shift),
                false => (1.0, "", Act::Pad(Pad::Turns("-:;"))),
            };
            vec![
                vec![
                    other(),
                    (1.4, "", Act::Pad(Pad::Turns(signs))),
                    several(0),
                    several(1),
                    backspace(),
                ],
                vec![
                    shift(),
                    several(2),
                    several(3),
                    several(4),
                    (1.0, "next", Act::Pad(Pad::Next)),
                ],
                vec![
                    globe(),
                    several(5),
                    several(6),
                    several(7),
                    (1.0, "", Act::Pad(Pad::Turns("-:;()"))),
                ],
                vec![
                    (1.0, "", Act::Pad(Pad::Turns("@#/&+"))),
                    space(3.0 * 1.4),
                    enter(1.0),
                ],
            ]
        }
    };
    rows.into_iter().map(|cells| (wide, cells)).collect()
}

impl Pad {
    /// What is on the key
    pub fn label(&self, is_large: bool) -> String {
        match self {
            Self::Several(all) if is_large => all.to_uppercase(),
            Self::Several(all) => (*all).to_owned(),
            Self::Turns(all) => all.chars().take(4).collect(),
            Self::Flick(all) if all[0] == "、" => "、。?!".to_owned(),
            Self::Flick(all) => all[0].to_owned(),
            Self::Change => "小゛゜".to_owned(),
            Self::Next => "→".to_owned(),
        }
    }
}

/// Which of five a finger means that has gone so far from where it began
pub fn direction(across: f64, down: f64) -> usize {
    const FAR: f64 = 15.0;
    if across.hypot(down) < FAR {
        return 0;
    }
    match across.abs() > down.abs() {
        true if across < 0.0 => 1,
        true => 3,
        false if down < 0.0 => 2,
        false => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::{find, of_source};

    #[test]
    fn rows_are_full() {
        for id in ["en", "ru", "uk", "el", "he", "japanese", "korean", "pinyin"] {
            let layout = find(id).or_else(|| of_source(id)).unwrap();
            assert!(has(layout), "{id}");
            for has_globe in [false, true] {
                let rows = rows(layout, has_globe);
                assert_eq!(rows.len(), 4);
                for (units, cells) in rows {
                    let sum: f64 = cells.iter().map(|c| c.0).sum();
                    assert!((sum - units).abs() < 1e-6, "{id}");
                }
            }
        }
        assert!(!has(find("hi").unwrap()) && !has(of_source("zhuyin").unwrap()));
    }

    #[test]
    fn all_letters_have_a_key() {
        for id in ["ru", "uk", "bg", "el", "he"] {
            let layout = find(id).unwrap();
            let all = letters(layout).unwrap().concat();
            for letter in layout.rows.concat().chars() {
                // ё is held, or found by the dictionary. Bulgarian has the others only for other languages.
                let is_rare = letter == 'ё' || id == "bg" && "ыэ".contains(letter);
                assert!(all.contains(letter) || is_rare, "{id} {letter}");
            }
        }
    }

    #[test]
    fn kana_change() {
        assert_eq!((changed('か'), changed('が')), (Some('が'), Some('か')));
        assert_eq!((changed('は'), changed('ぱ')), (Some('ば'), Some('は')));
        assert_eq!((changed('つ'), changed('ん')), (Some('っ'), None));
    }

    #[test]
    fn directions() {
        let all = [
            (0.0, 5.0),
            (-30.0, 4.0),
            (3.0, -20.0),
            (25.0, 9.0),
            (1.0, 40.0),
        ];
        assert_eq!(all.map(|(x, y)| direction(x, y)), [0, 1, 2, 3, 4]);
    }
}
