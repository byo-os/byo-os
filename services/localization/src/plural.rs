//! Which form of a word goes with a number: what `.po` files say about it, and the categories of CLDR.

use byo_kit::language::main_part;

/// Nobody needs more than that. The one for Arabic has 110 characters.
const LONGEST: usize = 1000;
const DEEPEST: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Or,
    And,
    Equal,
    Other,
    Less,
    Most,
    More,
    Least,
    Plus,
    Minus,
    Times,
    Divided,
    Rest,
}

/// How tightly each binds, from the loosest
const OPS: [(&str, Op, u8); 13] = [
    ("||", Op::Or, 1),
    ("&&", Op::And, 2),
    ("==", Op::Equal, 3),
    ("!=", Op::Other, 3),
    ("<=", Op::Most, 4),
    (">=", Op::Least, 4),
    ("<", Op::Less, 4),
    (">", Op::More, 4),
    ("+", Op::Plus, 5),
    ("-", Op::Minus, 5),
    ("*", Op::Times, 6),
    ("/", Op::Divided, 6),
    ("%", Op::Rest, 6),
];

#[derive(Debug, Clone, PartialEq)]
enum Term {
    N,
    Number(i64),
    Not(Box<Term>),
    Two(Op, Box<Term>, Box<Term>),
    If(Box<Term>, Box<Term>, Box<Term>),
}

impl Term {
    fn of(&self, n: i64) -> i64 {
        match self {
            Self::N => n,
            Self::Number(number) => *number,
            Self::Not(a) => i64::from(a.of(n) == 0),
            Self::If(a, b, c) if a.of(n) != 0 => b.of(n),
            Self::If(_, _, c) => c.of(n),
            Self::Two(op, a, b) => {
                let (a, b) = (a.of(n), b.of(n));
                match op {
                    Op::Or => i64::from(a != 0 || b != 0),
                    Op::And => i64::from(a != 0 && b != 0),
                    Op::Equal => i64::from(a == b),
                    Op::Other => i64::from(a != b),
                    Op::Less => i64::from(a < b),
                    Op::Most => i64::from(a <= b),
                    Op::More => i64::from(a > b),
                    Op::Least => i64::from(a >= b),
                    Op::Plus => a.wrapping_add(b),
                    Op::Minus => a.wrapping_sub(b),
                    Op::Times => a.wrapping_mul(b),
                    Op::Divided => a.checked_div(b).unwrap_or(0),
                    Op::Rest => a.checked_rem(b).unwrap_or(0),
                }
            }
        }
    }
}

struct Reader<'a> {
    rest: &'a str,
    depth: usize,
}

impl Reader<'_> {
    fn take(&mut self, what: &str) -> bool {
        self.rest = self.rest.trim_start();
        let rest = self.rest.strip_prefix(what);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn any(&mut self) -> Option<Term> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return None;
        }
        let first = self.two(1)?;
        let term = match self.take("?") {
            false => first,
            true => {
                let yes = self.any()?;
                if !self.take(":") {
                    return None;
                }
                Term::If(Box::new(first), Box::new(yes), Box::new(self.any()?))
            }
        };
        self.depth -= 1;
        Some(term)
    }

    fn two(&mut self, least: u8) -> Option<Term> {
        let mut left = self.one()?;
        // Each in a chain is around the one before.
        for _ in 0..DEEPEST * 4 {
            self.rest = self.rest.trim_start();
            let found = OPS.iter().find(|(sign, ..)| self.rest.starts_with(sign));
            let Some((sign, op, binds)) = found.filter(|(.., binds)| *binds >= least) else {
                return Some(left);
            };
            self.take(sign);
            let right = self.two(binds + 1)?;
            left = Term::Two(*op, Box::new(left), Box::new(right));
        }
        None
    }

    fn one(&mut self) -> Option<Term> {
        if self.take("!") {
            self.depth += 1;
            if self.depth > DEEPEST {
                return None;
            }
            let term = Term::Not(Box::new(self.one()?));
            self.depth -= 1;
            return Some(term);
        }
        if self.take("(") {
            let term = self.any()?;
            return self.take(")").then_some(term);
        }
        if self.take("n") {
            return Some(Term::N);
        }
        let end = self.rest.find(|c: char| !c.is_ascii_digit());
        let (number, rest) = self.rest.split_at(end.unwrap_or(self.rest.len()));
        let number = number.parse().ok()?;
        self.rest = rest;
        Some(Term::Number(number))
    }
}

/// `Plural-Forms` of a `.po` file
#[derive(Debug, Clone, PartialEq)]
pub struct Forms(Term);

impl Default for Forms {
    /// As in English, and as gettext does it without this line
    fn default() -> Self {
        let other = Term::Two(Op::Other, Box::new(Term::N), Box::new(Term::Number(1)));
        Self(other)
    }
}

impl Forms {
    /// `nplurals=2; plural=(n > 1);`
    pub fn read(line: &str) -> Option<Self> {
        let at = line.find("plural=")?;
        let line = line[at..].strip_prefix("plural=")?;
        let line = line.split(';').next().filter(|l| l.len() <= LONGEST)?;
        let mut reader = Reader {
            rest: line,
            depth: 0,
        };
        let term = reader.any()?;
        reader.rest.trim().is_empty().then_some(Self(term))
    }

    /// The number of the form in `msgstr[…]`
    pub fn of(&self, n: f64) -> usize {
        usize::try_from(self.0.of(n.abs() as i64)).unwrap_or(0)
    }
}

/// What CLDR calls the form for a number: `zero`, `one`, `two`, `few`, `many` or `other`
pub fn category(language: &str, number: f64) -> &'static str {
    let n = number.abs();
    let main = main_part(language);
    let i = n.trunc() as u64;
    match &*main {
        "ja" | "zh" | "ko" | "vi" | "th" | "id" | "ms" | "lo" | "my" | "km" => return "other",
        // Also “0 foto” and “1,5 foto”, but not in Portugal
        "fr" | "pt" if language != "pt-PT" => return if i <= 1 { "one" } else { "other" },
        "hi" | "bn" | "fa" | "gu" | "kn" | "zu" | "am" if n <= 1.0 => return "one",
        _ => {}
    }
    if n.fract() != 0.0 {
        return match &*main {
            "cs" | "sk" | "lt" => "many",
            "ro" => "few",
            _ => "other",
        };
    }
    let (ten, hundred) = (i % 10, i % 100);
    let is_teen = (11..=14).contains(&hundred);
    match &*main {
        "ar" => match i {
            0 => "zero",
            1 => "one",
            2 => "two",
            _ if (3..=10).contains(&hundred) => "few",
            _ if hundred >= 11 => "many",
            _ => "other",
        },
        "he" | "iw" if i == 2 => "two",
        "ru" | "uk" | "be" => match ten {
            1 if hundred != 11 => "one",
            2..=4 if !is_teen => "few",
            _ => "many",
        },
        "hr" | "sr" | "bs" => match ten {
            1 if hundred != 11 => "one",
            2..=4 if !is_teen => "few",
            _ => "other",
        },
        "pl" => match ten {
            _ if i == 1 => "one",
            2..=4 if !is_teen => "few",
            _ => "many",
        },
        "cs" | "sk" if (2..=4).contains(&i) => "few",
        "lt" => match ten {
            1 if !(11..=19).contains(&hundred) => "one",
            2..=9 if !(11..=19).contains(&hundred) => "few",
            _ => "other",
        },
        "ro" if i == 0 || (i != 1 && (1..=19).contains(&hundred)) => "few",
        "sl" => match hundred {
            1 => "one",
            2 => "two",
            3 | 4 => "few",
            _ => "other",
        },
        _ if i == 1 => "one",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARABIC: &str = "nplurals=6; plural=(n==0 ? 0 : n==1 ? 1 : n==2 ? 2 : n%100>=3 && n%100<=10 ? 3 : n%100>=11 ? 4 : 5);";

    #[test]
    fn forms_of_files() {
        let of = |line, all: &[i64]| {
            let forms = Forms::read(line).unwrap();
            all.iter().map(|n| forms.of(*n as f64)).collect::<Vec<_>>()
        };
        let all = [0, 1, 2, 3, 10, 11, 99, 100, 102, 103];
        assert_eq!(of(ARABIC, &all), [0, 1, 2, 3, 3, 4, 4, 5, 5, 3]);
        assert_eq!(of("nplurals=2; plural=(n > 1);", &[0, 1, 2]), [0, 0, 1]);
        assert_eq!(of("nplurals=1; plural=0;", &[0, 1, 7]), [0, 0, 0]);
        let russian = "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);";
        assert_eq!(
            of(russian, &[1, 2, 5, 11, 12, 21, 22]),
            [0, 1, 2, 2, 2, 0, 1]
        );
        assert_eq!(of("plural=10-2-3", &[0]), [5]);
        assert_eq!(of("plural=n/0+n%0", &[3]), [0]);
    }

    #[test]
    fn nonsense_does_no_harm() {
        for line in [
            "",
            "plural=",
            "plural=(n",
            "plural=n n",
            "plural=n ? 1",
            "plural=x",
            "plural=99999999999999999999",
        ] {
            assert_eq!(Forms::read(line), None, "{line}");
        }
        let deep = |what: &str, n| format!("plural={}n", what.repeat(n));
        for what in ["(", "!", "n?", "n+", "n?n:"] {
            assert_eq!(Forms::read(&deep(what, 300)), None, "{what}");
        }
    }

    /// Files and CLDR have to agree, or else `plural` in a message and `msgstr[…]` would be different.
    #[test]
    fn categories() {
        let arabic = Forms::read(ARABIC).unwrap();
        let names = ["zero", "one", "two", "few", "many", "other"];
        for n in 0..1000 {
            let n = f64::from(n);
            assert_eq!(category("ar", n), names[arabic.of(n)], "{n}");
        }
        let of = |language, all: &[f64]| {
            all.iter()
                .map(|n| category(language, *n))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            of("pt-BR", &[0.0, 1.0, 1.5, 2.0]),
            ["one", "one", "one", "other"]
        );
        assert_eq!(of("pt-PT", &[0.0, 1.0]), ["other", "one"]);
        assert_eq!(of("ja", &[1.0]), ["other"]);
        assert_eq!(of("he", &[1.0, 2.0, 3.0]), ["one", "two", "other"]);
        assert_eq!(of("en-US", &[0.0, 1.0, 1.5]), ["other", "one", "other"]);
        assert_eq!(
            of("pl", &[1.0, 3.0, 5.0, 12.0, 22.0]),
            ["one", "few", "many", "many", "few"]
        );
    }
}
