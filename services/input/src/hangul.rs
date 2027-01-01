//! Letters of the Korean script (jamo) that become syllables, as they are typed.
//!
//! With two sets of letters, a consonant is at the start or the end of a syllable depending on what comes next:
//! ㅎ ㅏ ㄴ ㅏ is 하나, although it was 한 before the last letter. With three sets, each key says where it belongs.

const INITIALS: &str = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
const MEDIALS: &str = "ㅏㅐㅑㅒㅓㅔㅕㅖㅗㅘㅙㅚㅛㅜㅝㅞㅟㅠㅡㅢㅣ";
const FINALS: &str = "ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ";

/// Vowels that are typed as two
const VOWELS: [(&str, char); 7] = [
    ("ㅗㅏ", 'ㅘ'),
    ("ㅗㅐ", 'ㅙ'),
    ("ㅗㅣ", 'ㅚ'),
    ("ㅜㅓ", 'ㅝ'),
    ("ㅜㅔ", 'ㅞ'),
    ("ㅜㅣ", 'ㅟ'),
    ("ㅡㅣ", 'ㅢ'),
];

/// The same for the ends of syllables
const ENDS: [(&str, char); 11] = [
    ("ㄱㅅ", 'ㄳ'),
    ("ㄴㅈ", 'ㄵ'),
    ("ㄴㅎ", 'ㄶ'),
    ("ㄹㄱ", 'ㄺ'),
    ("ㄹㅁ", 'ㄻ'),
    ("ㄹㅂ", 'ㄼ'),
    ("ㄹㅅ", 'ㄽ'),
    ("ㄹㅌ", 'ㄾ'),
    ("ㄹㅍ", 'ㄿ'),
    ("ㄹㅎ", 'ㅀ'),
    ("ㅂㅅ", 'ㅄ'),
];

/// Those that have a key of their own with two sets, but not with three
const DOUBLES: [(&str, char); 5] = [
    ("ㄱㄱ", 'ㄲ'),
    ("ㄷㄷ", 'ㄸ'),
    ("ㅂㅂ", 'ㅃ'),
    ("ㅅㅅ", 'ㅆ'),
    ("ㅈㅈ", 'ㅉ'),
];

/// What a key has on it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Letter {
    /// It can be at the start or the end.
    Consonant(char),
    Vowel(char),
    Initial(char),
    Final(char),
}

/// The syllable that is being typed: the letters of each of its parts
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Syllable {
    initial: Vec<char>,
    medial: Vec<char>,
    last: Vec<char>,
}

/// One letter for what was typed as one or two, if there is one.
fn join(letters: &[char], tables: &[&[(&str, char)]]) -> Option<char> {
    match letters {
        [one] => Some(*one),
        [_, _] => {
            let typed: String = letters.iter().collect();
            let mut all = tables.iter().flat_map(|t| t.iter());
            all.find(|(two, _)| *two == typed).map(|(_, one)| *one)
        }
        _ => None,
    }
}

fn place(letters: &str, letter: char) -> Option<u32> {
    letters.chars().position(|l| l == letter).map(|i| i as u32)
}

impl Syllable {
    pub fn is_empty(&self) -> bool {
        self.initial.is_empty() && self.medial.is_empty() && self.last.is_empty()
    }

    fn of_initial(letter: char) -> Self {
        Self {
            initial: vec![letter],
            ..Self::default()
        }
    }

    /// As it is written. Parts that aren't a syllable yet are single letters.
    pub fn text(&self) -> String {
        let initial = join(&self.initial, &[&DOUBLES]);
        let medial = join(&self.medial, &[&VOWELS]);
        let last = join(&self.last, &[&ENDS, &DOUBLES]);
        let whole = || {
            let initial = place(INITIALS, initial?)?;
            let medial = place(MEDIALS, medial?)?;
            let last = match last {
                Some(last) => place(FINALS, last)? + 1,
                None => 0,
            };
            char::from_u32(0xac00 + (initial * 21 + medial) * 28 + last)
        };
        match whole() {
            Some(syllable) => syllable.to_string(),
            None => [initial, medial, last].into_iter().flatten().collect(),
        }
    }

    /// Add a letter. Returns the syllable before it if this one starts another.
    pub fn push(&mut self, letter: Letter) -> Option<String> {
        match letter {
            Letter::Consonant(letter) => self.push_consonant(letter),
            Letter::Vowel(letter) => self.push_vowel(letter),
            Letter::Initial(letter) => {
                let is_start = self.medial.is_empty() && self.last.is_empty();
                if is_start && self.fits(&self.initial, letter, &[&DOUBLES]) {
                    self.initial.push(letter);
                    return None;
                }
                self.next(Self::of_initial(letter))
            }
            Letter::Final(letter) => {
                if !self.medial.is_empty() && self.fits(&self.last, letter, &[&ENDS, &DOUBLES]) {
                    self.last.push(letter);
                    return None;
                }
                self.next(Self {
                    last: vec![letter],
                    ..Self::default()
                })
            }
        }
    }

    fn fits(&self, letters: &[char], letter: char, tables: &[&[(&str, char)]]) -> bool {
        join(&[letters, &[letter]].concat(), tables).is_some()
    }

    /// Start another one. Returns this one, unless there was nothing in it.
    fn next(&mut self, next: Self) -> Option<String> {
        let done = std::mem::replace(self, next);
        (!done.is_empty()).then(|| done.text())
    }

    fn push_consonant(&mut self, letter: char) -> Option<String> {
        let is_open = !self.initial.is_empty() && !self.medial.is_empty();
        // ㄸ, ㅃ and ㅉ are never at the end.
        let can_end = place(FINALS, letter).is_some() && self.fits(&self.last, letter, &[&ENDS]);
        if is_open && can_end {
            self.last.push(letter);
            return None;
        }
        self.next(Self::of_initial(letter))
    }

    fn push_vowel(&mut self, letter: char) -> Option<String> {
        // Now it is clear that the last consonant belongs to the next one.
        if let Some(moved) = self.last.pop() {
            return self.next(Self {
                initial: vec![moved],
                medial: vec![letter],
                last: Vec::new(),
            });
        }
        if self.fits(&self.medial, letter, &[&VOWELS]) {
            self.medial.push(letter);
            return None;
        }
        self.next(Self {
            medial: vec![letter],
            ..Self::default()
        })
    }

    /// A vowel, or a part of one that changes what is there
    pub fn push_stroke(&mut self, stroke: char) -> Option<String> {
        if let ([.., last], true) = (self.medial.as_mut_slice(), self.last.is_empty())
            && let Some((.., new)) = STROKES.iter().find(|s| (s.0, s.1) == (*last, stroke))
        {
            *last = *new;
            return None;
        }
        self.push_vowel(stroke)
    }

    /// The same with three sets, where what is at the end stays there
    pub fn push_vowel_after(&mut self, letter: char) -> Option<String> {
        if self.last.is_empty() {
            return self.push_vowel(letter);
        }
        self.next(Self {
            medial: vec![letter],
            ..Self::default()
        })
    }

    /// Take back the last letter. Returns whether there was one.
    pub fn pop(&mut self) -> bool {
        let parts = [&mut self.last, &mut self.medial, &mut self.initial];
        parts.into_iter().any(|part| part.pop().is_some())
    }
}

/// What a stroke makes of a vowel: `ㆍ` after `ㅣ` is `ㅏ`, and so on, as on phones in Korea (Cheonjiin). `‥` are two dots
/// that wait for a line.
const STROKES: [(char, char, char); 23] = [
    ('ㅣ', 'ㆍ', 'ㅏ'),
    ('ㅏ', 'ㆍ', 'ㅑ'),
    ('ㅏ', 'ㅣ', 'ㅐ'),
    ('ㅑ', 'ㅣ', 'ㅒ'),
    ('ㆍ', 'ㆍ', '‥'),
    ('ㆍ', 'ㅣ', 'ㅓ'),
    ('‥', 'ㅣ', 'ㅕ'),
    ('ㅓ', 'ㅣ', 'ㅔ'),
    ('ㅕ', 'ㅣ', 'ㅖ'),
    ('ㆍ', 'ㅡ', 'ㅗ'),
    ('‥', 'ㅡ', 'ㅛ'),
    ('ㅗ', 'ㅣ', 'ㅚ'),
    ('ㅚ', 'ㆍ', 'ㅘ'),
    ('ㅘ', 'ㅣ', 'ㅙ'),
    ('ㅡ', 'ㆍ', 'ㅜ'),
    ('ㅜ', 'ㆍ', 'ㅠ'),
    ('ㅜ', 'ㅣ', 'ㅟ'),
    ('ㅠ', 'ㅣ', 'ㅝ'),
    ('ㅝ', 'ㅣ', 'ㅞ'),
    ('ㅡ', 'ㅣ', 'ㅢ'),
    // Back to what it was, for whoever has pressed it too often
    ('ㅑ', 'ㆍ', 'ㅏ'),
    ('ㅠ', 'ㆍ', 'ㅜ'),
    ('‥', 'ㆍ', 'ㆍ'),
];

/// A letter of Korean that a key has by itself
pub fn on_screen(key: &str) -> Option<Letter> {
    let mut chars = key.chars();
    let one = chars.next().filter(|_| chars.next().is_none())?;
    match one {
        'ㄱ'..='ㅎ' => Some(Letter::Consonant(one)),
        'ㅏ'..='ㅣ' | 'ㆍ' => Some(Letter::Vowel(one)),
        _ => None,
    }
}

/// What is on the keys of a keyboard with two sets (KS X 5002, or Dubeolsik), by what they have on
/// one for English
pub fn two_sets(key: char) -> Option<Letter> {
    const CONSONANTS: [(char, char); 14] = [
        ('q', 'ㅂ'),
        ('w', 'ㅈ'),
        ('e', 'ㄷ'),
        ('r', 'ㄱ'),
        ('t', 'ㅅ'),
        ('a', 'ㅁ'),
        ('s', 'ㄴ'),
        ('d', 'ㅇ'),
        ('f', 'ㄹ'),
        ('g', 'ㅎ'),
        ('z', 'ㅋ'),
        ('x', 'ㅌ'),
        ('c', 'ㅊ'),
        ('v', 'ㅍ'),
    ];
    const VOWELS: [(char, char); 12] = [
        ('y', 'ㅛ'),
        ('u', 'ㅕ'),
        ('i', 'ㅑ'),
        ('o', 'ㅐ'),
        ('p', 'ㅔ'),
        ('h', 'ㅗ'),
        ('j', 'ㅓ'),
        ('k', 'ㅏ'),
        ('l', 'ㅣ'),
        ('b', 'ㅠ'),
        ('n', 'ㅜ'),
        ('m', 'ㅡ'),
    ];
    match key {
        'Q' => return Some(Letter::Consonant('ㅃ')),
        'W' => return Some(Letter::Consonant('ㅉ')),
        'E' => return Some(Letter::Consonant('ㄸ')),
        'R' => return Some(Letter::Consonant('ㄲ')),
        'T' => return Some(Letter::Consonant('ㅆ')),
        'O' => return Some(Letter::Vowel('ㅒ')),
        'P' => return Some(Letter::Vowel('ㅖ')),
        _ => {}
    }
    let key = key.to_ascii_lowercase();
    let find = |all: &[(char, char)]| all.iter().find(|(k, _)| *k == key).map(|(_, l)| *l);
    find(&CONSONANTS)
        .map(Letter::Consonant)
        .or_else(|| find(&VOWELS).map(Letter::Vowel))
}

/// A key with three sets has a letter or something else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Letter(Letter),
    Symbol(char),
}

/// The final layout with three sets (Sebeolsik 391)
pub fn three_sets(key: char) -> Option<Key> {
    const INITIAL_KEYS: &str = "kㄱhㄴuㄷyㄹiㅁ;ㅂnㅅjㅇlㅈoㅊ0ㅋ'ㅌpㅍmㅎ";
    const VOWEL_KEYS: &str = "fㅏrㅐ6ㅑGㅒtㅓcㅔeㅕ7ㅖvㅗ/ㅗ4ㅛbㅜ9ㅜ5ㅠgㅡ8ㅢdㅣ";
    const FINAL_KEYS: &str =
        "xㄱ!ㄲVㄳsㄴEㄵSㄶAㄷwㄹ@ㄺFㄻDㄼTㄽ%ㄾ$ㄿRㅀzㅁ3ㅂXㅄqㅅ2ㅆaㅇ#ㅈZㅊCㅋWㅌQㅍ1ㅎ";
    const SYMBOL_KEYS: &str =
        "\"·&“('*”)~-)++,,..:4<,=>>.?!B?H0I7J1K2L3M\"N-O8P9U6Y5[(\\:]<^=_;`*{%|\\}/~※";
    let find = |all: &str| {
        let all: Vec<char> = all.chars().collect();
        let mut pairs = all.chunks_exact(2);
        pairs.find(|pair| pair[0] == key).map(|pair| pair[1])
    };
    let letter = find(INITIAL_KEYS)
        .map(Letter::Initial)
        .or_else(|| find(VOWEL_KEYS).map(Letter::Vowel))
        .or_else(|| find(FINAL_KEYS).map(Letter::Final));
    letter
        .map(Key::Letter)
        .or_else(|| find(SYMBOL_KEYS).map(Key::Symbol))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is in the text after typing something, and what is still being typed
    fn two(keys: &str) -> (String, String) {
        let mut syllable = Syllable::default();
        let mut done = String::new();
        for key in keys.chars() {
            match key {
                '<' => drop(syllable.pop()),
                _ => done.extend(syllable.push(two_sets(key).expect("there is a letter"))),
            }
        }
        (done, syllable.text())
    }

    fn all(keys: &str) -> String {
        let (done, rest) = two(keys);
        done + &rest
    }

    #[test]
    fn syllables() {
        assert_eq!(all("gks"), "한");
        assert_eq!(all("gksrmf"), "한글");
        assert_eq!(all("dkssudgktpdy"), "안녕하세요");
        assert_eq!(all("Qkfrks"), "빨간");
        assert_eq!(all("dP"), "예");
        // Shift doesn't matter where there is nothing else.
        assert_eq!(all("GKS"), "한");
    }

    #[test]
    fn a_final_moves_on() {
        assert_eq!(two("gks"), ("".into(), "한".into()));
        assert_eq!(two("gksk"), ("하".into(), "나".into()));
        // Only the last letter of a compound does.
        assert_eq!(two("dkswk"), ("안".into(), "자".into()));
        assert_eq!(two("ekfrdl"), ("닭".into(), "이".into()));
        assert_eq!(two("ekfrl"), ("달".into(), "기".into()));
        assert_eq!(all("rkqtdl"), "값이");
        // That is one letter.
        assert_eq!(all("dlTdj"), "있어");
        assert_eq!(all("dlTj"), "이써");
    }

    #[test]
    fn compounds() {
        assert_eq!(all("dhk"), "와");
        assert_eq!(all("dho"), "왜");
        assert_eq!(all("dnj"), "워");
        assert_eq!(all("dml"), "의");
        assert_eq!(all("rhks"), "관");
        assert_eq!(all("dkfg"), "앓");
        // Nothing goes with it.
        assert_eq!(all("rkk"), "가ㅏ");
        assert_eq!(all("rksr"), "간ㄱ");
        // These are never at the end.
        assert_eq!(all("rkE"), "가ㄸ");
    }

    #[test]
    fn letters_alone() {
        assert_eq!(all("r"), "ㄱ");
        assert_eq!(all("rr"), "ㄱㄱ");
        assert_eq!(all("k"), "ㅏ");
        assert_eq!(all("hk"), "ㅘ");
        assert_eq!(all("kr"), "ㅏㄱ");
        assert_eq!(all("zzz"), "ㅋㅋㅋ");
    }

    #[test]
    fn backspace_takes_letters() {
        assert_eq!(all("gks<"), "하");
        assert_eq!(all("gks<<"), "ㅎ");
        assert_eq!(two("gks<<<"), ("".into(), "".into()));
        assert_eq!(all("dkfg<"), "알");
        assert_eq!(all("dhk<"), "오");
        assert_eq!(two("gksk<"), ("하".into(), "ㄴ".into()));
        assert!(!Syllable::default().pop());
    }

    #[test]
    fn three_sets_say_where_letters_belong() {
        let type_in = |keys: &str| {
            let mut syllable = Syllable::default();
            let mut done = String::new();
            for key in keys.chars() {
                match three_sets(key) {
                    Some(Key::Letter(Letter::Vowel(l))) => {
                        done.extend(syllable.push_vowel_after(l));
                    }
                    Some(Key::Letter(letter)) => done.extend(syllable.push(letter)),
                    other => panic!("{key} is {other:?}"),
                }
            }
            done + &syllable.text()
        };
        assert_eq!(type_in("mfs"), "한");
        assert_eq!(type_in("mfskgw"), "한글");
        assert_eq!(type_in("mfhf"), "하나");
        assert_eq!(type_in("mfsf"), "한ㅏ");
        assert_eq!(type_in("kkfs"), "깐");
        assert_eq!(type_in("ufw"), "달");
        assert_eq!(type_in("uf@"), "닭");
        assert_eq!(type_in("ufwx"), "닭");
        assert_eq!(type_in("j/f"), "와");
        assert_eq!(type_in("s"), "ㄴ");
        assert_eq!(three_sets('J'), Some(Key::Symbol('1')));
        assert_eq!(three_sets('M'), Some(Key::Symbol('"')));
        assert_eq!(three_sets('é'), None);
    }

    #[test]
    fn every_key_has_one_meaning() {
        let keys: Vec<char> = (0x21..0x7f).filter_map(char::from_u32).collect();
        assert!(keys.iter().all(|k| three_sets(*k).is_some()));
        assert_eq!(two_sets('1'), None);
    }
}
