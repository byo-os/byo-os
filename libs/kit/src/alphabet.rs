//! Alphabetical order, as in the language that someone has chosen: “Ä” is with “A” in German, and after “Z” in Swedish.
//!
//! Chinese characters are in the order of Unicode, which is by radicals. Their sounds would need a table of all of them.

use std::cmp::Ordering;
use std::iter::Peekable;

use unicode_normalization::UnicodeNormalization;

use crate::find::{composed, plain};

/// Letters that are others than those without what they have, and after which one they come. All languages not listed have
/// them where the plain ones are. What comes first in a list is before what is next if they come after the same one.
const OWN: [(&str, &str); 24] = [
    ("sv fi", "zå zä zö"),
    ("da nb nn no", "zæ zø zå"),
    ("is", "aá dð eé ií oó uú yý zþ zæ zö"),
    ("es gl eu", "nñ"),
    ("et", "sš sž võ vä vö vü"),
    ("lv", "cč gģ kķ lļ nņ sš zž"),
    ("lt", "cč sš zž"),
    ("pl", "aą cć eę lł nń oó sś zź zż"),
    ("cs", "cč rř sš zž"),
    ("sk", "aä cč oô sš zž"),
    ("sl hr bs", "cč cć dđ sš zž"),
    ("hu", "oö uü"),
    ("ro", "aă aâ iî sș sş tț tţ"),
    ("tr", "cç gğ hı oö sş uü"),
    ("az", "cç eə gğ hı oö sş uü"),
    ("sq", "cç eë"),
    ("vi", "aă aâ dđ eê oô oơ uư"),
    ("ru be", "ий"),
    ("uk", "гґ еє иі иї ий"),
    ("mn", "ий оө уү"),
    ("sr mk", "дђ дѓ зѕ иј лљ нњ тћ тќ џџ"),
    ("bg", "ий"),
    ("kk", "аә гғ ий кқ нң оө уұ уү хһ иі"),
    ("fa", "بپ جچ زژ كگ وه"),
];

/// Where a letter is: that of a plain one, and how far after it
type Place = (char, u8);

/// The letters of a language
#[derive(Debug, Clone, Default)]
pub struct Alphabet(Vec<(char, Place)>);

impl Alphabet {
    pub fn of(language: &str) -> Self {
        let main = crate::language::main_part(language);
        let own = OWN
            .iter()
            .find(|(all, _)| all.split(' ').any(|l| l == main));
        let pairs = own.map_or("", |(_, letters)| letters).split(' ');
        let mut all: Vec<(char, Place)> = Vec::new();
        for pair in pairs {
            let mut letters = pair.chars();
            let (Some(after), Some(letter)) = (letters.next(), letters.next()) else {
                continue;
            };
            let before = all.iter().filter(|(_, (c, _))| *c == after).count();
            all.push((letter, (after, before as u8 + 1)));
        }
        Self(all)
    }

    /// Whether a small letter counts as one of its own
    pub fn has(&self, letter: char) -> bool {
        self.0.iter().any(|(c, _)| *c == letter)
    }

    fn place(&self, letter: char) -> Place {
        let own = self.0.iter().find(|(c, _)| *c == letter);
        if let Some((_, place)) = own {
            return *place;
        }
        // が is with か.
        let plain = plain(letter);
        let is_kana = ('ぁ'..='ゖ').contains(&plain);
        let base = plain.nfd().next().filter(|_| is_kana);
        (base.unwrap_or(plain), 0)
    }

    /// As people would sort them: `a2` before `A10`. Only if all letters are the same, accents decide, and then capitals.
    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        if a.is_ascii() && b.is_ascii() {
            // Most names of files, of which there can be very many
            let order = letters(
                a.bytes().map(|c| char::from(c.to_ascii_lowercase())),
                b.bytes().map(|c| char::from(c.to_ascii_lowercase())),
                |c| (c, 0),
            );
            // In the same way as below, or else there could be three names of which each is before the next one
            let small = |text: &str| text.to_ascii_lowercase();
            return order
                .then_with(|| small(a).cmp(&small(b)))
                .then_with(|| a.cmp(b));
        }
        let (small_a, small_b) = (composed(a), composed(b));
        let order = letters(small_a.iter().copied(), small_b.iter().copied(), |c| {
            self.place(c)
        });
        order
            .then_with(|| small_a.cmp(&small_b))
            .then_with(|| a.cmp(b))
    }
}

/// Small letters by their places, and numbers by how large they are
fn letters(
    a: impl Iterator<Item = char>,
    b: impl Iterator<Item = char>,
    place: impl Fn(char) -> Place,
) -> Ordering {
    let (mut a, mut b) = (a.peekable(), b.peekable());
    loop {
        let (Some(&c), Some(&d)) = (a.peek(), b.peek()) else {
            return a.peek().is_some().cmp(&b.peek().is_some());
        };
        let order = if c.is_ascii_digit() && d.is_ascii_digit() {
            let (m, n) = (digits(&mut a), digits(&mut b));
            m.len().cmp(&n.len()).then(m.cmp(&n))
        } else {
            a.next();
            b.next();
            place(c).cmp(&place(d))
        };
        if order.is_ne() {
            return order;
        }
    }
}

/// A whole number, without zeros at its start
fn digits(chars: &mut Peekable<impl Iterator<Item = char>>) -> String {
    let digits = std::iter::from_fn(|| chars.next_if(char::is_ascii_digit));
    digits.skip_while(|c| *c == '0').collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(language: &str, names: &str) -> String {
        let order = Alphabet::of(language);
        let mut all: Vec<&str> = names.split(' ').collect();
        all.sort_by(|a, b| order.compare(a, b));
        all.join(" ")
    }

    #[test]
    fn letters_are_where_the_language_has_them() {
        assert_eq!(
            sorted("de", "Zoo Äpfel Apfel Birne Ast"),
            "Apfel Äpfel Ast Birne Zoo"
        );
        assert_eq!(
            sorted("sv", "Öl Äpple Zoo Ål Ananas"),
            "Ananas Zoo Ål Äpple Öl"
        );
        assert_eq!(sorted("es", "ñu oso nube nácar"), "nácar nube ñu oso");
        assert_eq!(sorted("en", "ñu oso nube"), "ñu nube oso");
        assert_eq!(sorted("tr", "iz ız hız çam cam"), "cam çam hız ız iz");
        assert_eq!(
            sorted("pl", "łan lot mak źle zza żal"),
            "lot łan mak zza źle żal"
        );
        assert_eq!(sorted("mn", "өвөл ор үг ус оюу"), "ор оюу өвөл ус үг");
        assert_eq!(
            sorted("uk", "їжак йод ірис кіт ибіс"),
            "ибіс ірис їжак йод кіт"
        );
        assert_eq!(sorted("ru", "Ёж Еда Жук йод икра"), "Еда Ёж Жук икра йод");
        assert_eq!(
            sorted("fa", "گل لب کار پدر تاب باد"),
            "باد پدر تاب کار گل لب"
        );
        assert_eq!(
            sorted("ja", "カメラ かさ ガス あお"),
            "あお かさ ガス カメラ"
        );
    }

    #[test]
    fn numbers_and_capitals() {
        assert_eq!(sorted("en", "a10 A2 a02 b a"), "a a02 A2 a10 b");
        assert_eq!(sorted("fr", "cote côté coté côte"), "cote coté côte côté");
        assert_eq!(Alphabet::of("en").compare("a", "A"), Ordering::Greater);
        assert_eq!(Alphabet::of("en").compare("a", "a"), Ordering::Equal);
    }

    /// Sorting can panic otherwise.
    #[test]
    fn never_in_a_circle() {
        let all = [
            "a2",
            "A2",
            "a02",
            "A02",
            "a02\u{301}",
            "ä2",
            "a\u{308}2",
            "Ä02",
            "a",
            "ａ2",
            "é",
            "É",
            "e",
            "ゕ2",
            "か",
        ];
        for language in ["en", "sv", "ja"] {
            let order = Alphabet::of(language);
            for a in all {
                for b in all {
                    assert_eq!(order.compare(a, b), order.compare(b, a).reverse());
                    for c in all {
                        let is_sorted = order.compare(a, b).is_le() && order.compare(b, c).is_le();
                        assert!(!is_sorted || order.compare(a, c).is_le(), "{a} {b} {c}");
                    }
                }
            }
        }
    }
}
