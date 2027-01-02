//! One mask, such as `000.000.000-00`, and how to fit what someone types into it

/// A mask never has more places than this. Whoever needs more wants all text with some characters.
const MOST: usize = 200;

/// Something that costs as much can't be done.
const NEVER: u32 = u32::MAX / 2;

#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    /// It stands for itself.
    Fixed(char),
    Digit,
    Letter,
    LetterOrDigit,
    Hex,
    /// One of these, or with `true`, none of them
    Set(Vec<(char, char)>, bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    what: What,
    is_optional: bool,
}

/// A mask, see `MASKS.md`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    places: Vec<Place>,
    /// It has no end for what someone types.
    is_endless: bool,
}

/// A character of the result, and which one of those that were typed it is from, if any
pub type Out = (char, Option<usize>);

/// What was typed, in a mask
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fitted {
    pub chars: Vec<Out>,
    /// How many letters and digits were added that nobody has typed
    pub cost: u32,
    /// Nothing is missing, except for what stands for itself.
    pub is_complete: bool,
    /// Which characters are in places for something, and don't stand for themselves
    pub filled: Vec<bool>,
}

impl Fitted {
    pub fn text(&self) -> String {
        self.chars.iter().map(|(c, _)| *c).collect()
    }
}

/// The digit 0 to 9 that a character stands for in any script that people here write
fn ascii(c: char) -> Option<char> {
    let code = u32::from(c);
    let zeros = [0x660, 0x6f0, 0x966, 0x9e6, 0xe50, 0x1810, 0xff10];
    for zero in zeros {
        if (zero..zero + 10).contains(&code) {
            return char::from_digit(code - zero, 10);
        }
    }
    match code {
        // Wide letters and signs, as input methods write them
        0xff01..=0xff5e => char::from_u32(code - 0xff01 + 0x21),
        0x3000 => Some(' '),
        // Dashes
        0x2010..=0x2015 | 0x2212 => Some('-'),
        _ => None,
    }
}

/// The same in ASCII, if there is that
pub fn plain_digit(c: char) -> char {
    ascii(c).unwrap_or(c)
}

/// Letters that look the same. Plates in Russia and Ukraine only have such, so that anyone can read them.
const ALIKE: [(char, char); 13] = [
    ('A', 'А'),
    ('B', 'В'),
    ('E', 'Е'),
    ('K', 'К'),
    ('M', 'М'),
    ('H', 'Н'),
    ('O', 'О'),
    ('P', 'Р'),
    ('C', 'С'),
    ('T', 'Т'),
    ('Y', 'У'),
    ('X', 'Х'),
    ('I', 'І'),
];

/// What someone may have meant with a character, the most likely first
fn meanings(c: char) -> impl Iterator<Item = char> {
    let plain = ascii(c).unwrap_or(c);
    let one = |mut it: std::char::ToUppercase| it.next().filter(|_| it.next().is_none());
    let upper = one(plain.to_uppercase());
    let lower = plain.to_lowercase().next();
    let alike = ALIKE.iter().find_map(|(latin, other)| match upper {
        Some(u) if u == *latin => Some(*other),
        Some(u) if u == *other => Some(*latin),
        _ => None,
    });
    [Some(c), Some(plain), upper, lower, alike]
        .into_iter()
        .flatten()
}

impl What {
    fn has(&self, c: char) -> bool {
        match self {
            Self::Fixed(own) => *own == c,
            Self::Digit => c.is_ascii_digit(),
            Self::Letter => c.is_ascii_uppercase(),
            Self::LetterOrDigit => c.is_ascii_uppercase() || c.is_ascii_digit(),
            Self::Hex => c.is_ascii_hexdigit(),
            Self::Set(ranges, is_not) => {
                ranges.iter().any(|(a, b)| (*a..=*b).contains(&c)) != *is_not
            }
        }
    }

    /// What a character becomes there
    fn take(&self, c: char) -> Option<char> {
        meanings(c).find(|m| self.has(*m))
    }
}

/// A set without its brackets, such as `A-HJ-N0-9`
fn parse_set(chars: &[char]) -> Option<What> {
    let (is_not, chars) = match chars {
        ['^', rest @ ..] => (true, rest),
        _ => (false, chars),
    };
    // Each character, and whether it was escaped
    let mut all: Vec<(char, bool)> = Vec::new();
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                i += 1;
                match *chars.get(i)? {
                    's' => ranges.extend([(' ', ' '), ('\t', '\r'), ('\u{a0}', '\u{a0}')]),
                    c => all.push((c, true)),
                }
            }
            c => all.push((c, false)),
        }
        i += 1;
    }
    let mut i = 0;
    while i < all.len() {
        match (all.get(i + 1), all.get(i + 2)) {
            (Some(('-', false)), Some((end, _))) if *end >= all[i].0 => {
                ranges.push((all[i].0, *end));
                i += 3;
            }
            _ => {
                ranges.push((all[i].0, all[i].0));
                i += 1;
            }
        }
    }
    (!ranges.is_empty()).then_some(What::Set(ranges, is_not))
}

impl Mask {
    /// Nothing if it can't be read
    pub fn parse(mask: &str) -> Option<Self> {
        let chars: Vec<char> = mask.chars().collect();
        let mut places: Vec<Place> = Vec::new();
        let mut is_endless = false;
        // Only what isn't fixed can be repeated.
        let mut can_repeat = false;
        let mut i = 0;
        while i < chars.len() {
            let what = match chars[i] {
                '\\' => {
                    i += 1;
                    What::Fixed(*chars.get(i)?)
                }
                '0' => What::Digit,
                'A' => What::Letter,
                '*' => What::LetterOrDigit,
                'H' => What::Hex,
                '[' => {
                    let start = i + 1;
                    i = start;
                    while *chars.get(i)? != ']' {
                        i += if chars[i] == '\\' { 2 } else { 1 };
                    }
                    parse_set(&chars[start..i])?
                }
                '{' if can_repeat => {
                    let length = chars[i..].iter().position(|c| *c == '}')?;
                    let text: String = chars[i + 1..i + length].iter().collect();
                    let (least, most) = text.split_once(',').unwrap_or((&text, &text));
                    let (least, most) = (least.parse::<usize>().ok()?, most.parse::<usize>().ok()?);
                    let what = places.pop()?.what;
                    if most < least || most == 0 {
                        return None;
                    }
                    is_endless |= places.len() + most > MOST;
                    let most = most.min(MOST.saturating_sub(places.len()).max(1));
                    places.extend((0..most).map(|n| Place {
                        what: what.clone(),
                        is_optional: n >= least,
                    }));
                    can_repeat = false;
                    i += length + 1;
                    continue;
                }
                c => What::Fixed(c),
            };
            can_repeat = !matches!(what, What::Fixed(_));
            if places.len() >= MOST {
                return None;
            }
            places.push(Place {
                what,
                is_optional: false,
            });
            i += 1;
        }
        let has_space = places.iter().any(|p| !matches!(p.what, What::Fixed(_)));
        has_space.then_some(Self { places, is_endless })
    }

    /// It only says which characters there can be, and has no form of its own.
    pub fn is_endless(&self) -> bool {
        self.is_endless
    }

    /// Whether a character has a place anywhere in it, and what it becomes there
    pub fn allows(&self, c: char) -> Option<char> {
        self.places.iter().find_map(|p| p.what.take(c))
    }

    /// The character that it begins with, if that is always the same
    pub fn first_fixed(&self) -> Option<char> {
        let mut fixed = self.places.iter().map(|p| match p.what {
            What::Fixed(c) => Some(c),
            _ => None,
        });
        fixed.find(|c| c.is_none_or(char::is_alphanumeric))?
    }

    /// What it looks like, for a field that is empty: `000.000.000-00`
    pub fn hint(&self) -> String {
        let sign = |p: &Place| match &p.what {
            What::Fixed(c) => *c,
            What::Digit | What::Hex => '0',
            What::Letter | What::LetterOrDigit => 'A',
            What::Set(ranges, _) => match ranges.iter().all(|(a, _)| a.is_ascii_digit()) {
                true => '0',
                false => ranges[0].0,
            },
        };
        let needed = self.places.iter().filter(|p| !p.is_optional);
        needed.map(sign).collect()
    }

    /// Put characters into their places, with what stands for itself between them. Signs that don't belong there are left
    /// out, but there is no result if that is so for a letter or digit. With `whole`, nothing may be missing.
    pub fn fit(&self, typed: &[char], whole: bool) -> Option<Fitted> {
        let (rows, width) = (self.places.len() + 1, typed.len() + 1);
        // The least that it costs from each place and character on, from the end
        let mut costs = vec![NEVER; rows * width];
        let at = |place: usize, char: usize| place * width + char;
        for place in (0..rows).rev() {
            for char in (0..width).rev() {
                costs[at(place, char)] = match char == typed.len() {
                    true if !whole || self.is_done(place) => 0,
                    true => NEVER,
                    false => {
                        let all = self.ways(typed, place, char);
                        let all = all.map(|w| w.cost() + costs[at(w.place, w.char)]);
                        all.min().unwrap_or(NEVER).min(NEVER)
                    }
                };
            }
        }
        let cost = costs[0];
        if cost >= NEVER {
            return None;
        }
        let (mut chars, mut filled) = (Vec::new(), Vec::new());
        let (mut place, mut char) = (0, 0);
        while char < typed.len() {
            // The first one that is the best
            let way = self
                .ways(typed, place, char)
                .find(|w| w.cost() + costs[at(w.place, w.char)] == costs[at(place, char)])?;
            if let Some(c) = way.out {
                chars.push((c, (way.char > char).then_some(char)));
                filled.push(!matches!(self.places[place].what, What::Fixed(_)));
            }
            (place, char) = (way.place, way.char);
        }
        let is_complete = self.is_done(place);
        if whole {
            for place in &self.places[place..] {
                if let (What::Fixed(c), false) = (&place.what, place.is_optional) {
                    chars.push((*c, None));
                    filled.push(false);
                }
            }
        }
        Some(Fitted {
            chars,
            cost,
            is_complete,
            filled,
        })
    }

    /// Whether only what stands for itself is missing from there on
    fn is_done(&self, place: usize) -> bool {
        let mut left = self.places[place..].iter();
        left.all(|p| p.is_optional || matches!(p.what, What::Fixed(_)))
    }

    /// What can be done with a character at a place, the best first if they cost the same
    fn ways(&self, typed: &[char], place: usize, char: usize) -> impl Iterator<Item = Way> + use<> {
        let c = typed[char];
        let found = self.places.get(place);
        let taken = found.and_then(|p| p.what.take(c)).map(|out| Way {
            place: place + 1,
            char: char + 1,
            out: Some(out),
            is_added: false,
        });
        let added = found.and_then(|p| match p.what {
            What::Fixed(own) => Some(Way {
                place: place + 1,
                char,
                out: Some(own),
                is_added: true,
            }),
            _ => None,
        });
        let skipped = found.filter(|p| p.is_optional).map(|_| Way {
            place: place + 1,
            char,
            out: None,
            is_added: false,
        });
        let dropped = (!c.is_alphanumeric()).then_some(Way {
            place,
            char: char + 1,
            out: None,
            is_added: false,
        });
        [taken, added, skipped, dropped].into_iter().flatten()
    }
}

/// A step: where one is then
struct Way {
    place: usize,
    char: usize,
    out: Option<char>,
    is_added: bool,
}

impl Way {
    fn cost(&self) -> u32 {
        u32::from(self.is_added && self.out.is_some_and(char::is_alphanumeric))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(mask: &str, typed: &str) -> Option<String> {
        let typed: Vec<char> = typed.chars().collect();
        Mask::parse(mask)?.fit(&typed, false).map(|f| f.text())
    }

    #[test]
    fn signs_come_by_themselves() {
        let cpf = |typed| fit("000.000.000-00", typed).unwrap_or_default();
        assert_eq!(cpf("123"), "123");
        assert_eq!(cpf("1234"), "123.4");
        assert_eq!(cpf("123."), "123.");
        assert_eq!(cpf("123-"), "123.");
        assert_eq!(cpf("12."), "12");
        assert_eq!(cpf("13.456"), "134.56");
        assert_eq!(cpf("39053344705"), "390.533.447-05");
        assert_eq!(cpf("390 533 447 05"), "390.533.447-05");
        assert_eq!(cpf("٣٩٠٥"), "390.5");
        assert_eq!(fit("000.000.000-00", "390533447051"), None);
        assert_eq!(fit("000.000.000-00", "39a"), None);
    }

    #[test]
    fn groups_can_be_shorter() {
        let ip = |typed| fit("0{1,3}.0{1,3}.0{1,3}.0{1,3}", typed).unwrap_or_default();
        assert_eq!(ip("1.2"), "1.2");
        assert_eq!(ip("19216811"), "192.168.11");
        assert_eq!(ip("192.168.1.1"), "192.168.1.1");
        assert_eq!(ip("10.."), "10.");
    }

    #[test]
    fn letters_and_sets() {
        assert_eq!(fit("AAA0A00", "abc1d2").unwrap(), "ABC1D2");
        assert_eq!(fit("C\\HE-000.000", "che123").unwrap(), "CHE-123");
        assert_eq!(fit("C\\HE-000.000", "1234").unwrap(), "CHE-123.4");
        assert_eq!(fit("[АВЕ]000", "a12").unwrap(), "А12");
        assert_eq!(fit("[^\\s@]{1,64}@[a-z]{2}", "a@ bc").unwrap(), "a@bc");
        assert_eq!(fit("HH:HH", "00ff").unwrap(), "00:ff");
        for bad in ["", "---", "[", "0{2", "0{3,2}", "\\", "0{0}"] {
            assert_eq!(Mask::parse(bad), None, "{bad}");
        }
        assert!(Mask::parse("0{1,99999999}").unwrap().is_endless());
    }

    #[test]
    fn whole_ones() {
        let mask = Mask::parse("0{1,2}.000-[0-9K]").unwrap();
        let typed: Vec<char> = "12345".chars().collect();
        let part = mask.fit(&typed, false).unwrap();
        assert_eq!((part.text().as_str(), part.is_complete), ("12.345", false));
        assert_eq!(mask.fit(&typed, true).unwrap().text(), "1.234-5");
        let mask = Mask::parse("(00)").unwrap();
        let fitted = mask.fit(&['1', '2'], true).unwrap();
        assert_eq!(fitted.text(), "(12)");
        assert_eq!(mask.hint(), "(00)");
    }
}
