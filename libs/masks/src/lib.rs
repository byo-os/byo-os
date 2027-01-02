//! Masks for what has a form of its own, such as numbers of taxpayers, plates of cars and addresses of computers: what someone
//! types gets its dots and dashes by itself, and a wrong digit is noticed. Which there are is in `formats.toml`. See `MASKS.md`.

mod mask;
mod numbers;
mod phone;
mod texts;

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

pub use crate::mask::{Fitted, Mask, Out};
pub use crate::texts::tidy_ipv6;

/// Something with a form of its own
#[derive(Debug)]
pub struct Format {
    /// `br.cpf` if it is of a country, or only a name such as `mac`
    pub id: String,
    /// What people there call it
    pub name: String,
    /// The code of the country, or nothing
    pub country: String,
    /// What it is for, such as `plate` or `tax-id`
    pub kind: String,
    /// The most usual one first
    masks: Vec<Mask>,
    /// How many of them are still given out. The others are only on old documents.
    new: usize,
    check: String,
    /// It is usually hidden.
    pub is_secret: bool,
    /// Nobody knows for sure that nothing else is right, so it is never refused.
    pub is_soft: bool,
    calling_code: String,
    /// What the numbers of a brand of cards start with
    prefixes: Vec<(String, String)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", default)]
#[derive(Default)]
struct Entry {
    id: String,
    name: String,
    country: String,
    kind: String,
    masks: Vec<String>,
    older: Vec<String>,
    check: String,
    secret: bool,
    soft: bool,
    calling_code: String,
    prefixes: Vec<String>,
}

#[derive(Deserialize)]
struct File {
    format: Vec<Entry>,
    iban: BTreeMap<String, String>,
}

struct All {
    formats: Vec<Format>,
    iban: BTreeMap<String, Mask>,
}

/// Those that say which characters there can be, but not where
const FREE: [&str; 17] = [
    "ipv6",
    "ipv6-canonical",
    "ipv6-zone",
    "ipv6-cidr",
    "hostname",
    "email",
    "url",
    "website",
    "semver",
    "coordinates",
    "isbn-13",
    "isbn-10",
    "sepa-creditor",
    "time",
    "date-time",
    "us.plate",
    "ca.plate",
];

/// Those where signs mean something, so that one can't leave them out
const WITH_SIGNS: [&str; 4] = ["network", "computing", "date", "custom"];

const DATES: [&str; 4] = ["date", "time", "date-time", "coordinates"];

/// The codes of ISO 3166, and that of Kosovo
const COUNTRIES: &str = "AD AE AF AG AI AL AM AO AQ AR AS AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM BN BO BQ BR BS BT BV BW BY BZ \
    CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX CY CZ DE DJ DK DM DO DZ EC EE EG EH ER ES ET FI FJ FK FM FO FR GA GB GD GE GF GG \
    GH GI GL GM GN GP GQ GR GS GT GU GW GY HK HM HN HR HT HU ID IE IL IM IN IO IQ IR IS IT JE JM JO JP KE KG KH KI KM KN KP KR KW KY KZ \
    LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MF MG MH MK ML MM MN MO MP MQ MR MS MT MU MV MW MX MY MZ NA NC NE NF NG NI NL NO NP NR \
    NU NZ OM PA PE PF PG PH PK PL PM PN PR PS PT PW PY QA RE RO RS RU RW SA SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ \
    TC TD TF TG TH TJ TK TL TM TN TO TR TT TV TW TZ UA UG UM US UY UZ VA VC VE VG VI VN VU WF WS XK YE YT ZA ZM ZW";

/// The mask of an IBAN, from what the registry says, in groups of four
fn iban_mask(country: &str, structure: &str) -> Option<Mask> {
    let mut places: Vec<String> = country.chars().map(|c| format!("\\{c}")).collect();
    places.extend(["0".to_owned(), "0".to_owned()]);
    let mut count = 0;
    for c in structure.chars() {
        let place = match c {
            '0'..='9' => {
                count = count * 10 + c.to_digit(10)? as usize;
                continue;
            }
            '!' => continue,
            'n' => "0",
            'a' => "A",
            'c' => "*",
            _ => return None,
        };
        places.extend(std::iter::repeat_n(place.to_owned(), count));
        count = 0;
    }
    let groups: Vec<String> = places.chunks(4).map(<[String]>::concat).collect();
    Mask::parse(&groups.join(" "))
}

fn read() -> All {
    let file: File = toml::from_str(include_str!("../formats.toml")).expect("it is tested");
    let formats = file.format.into_iter().map(|entry| {
        let masks = entry.masks.iter().chain(&entry.older);
        let prefixes = entry.prefixes.iter().map(|p| {
            let (from, to) = p.split_once('-').unwrap_or((p, p));
            (from.to_owned(), to.to_owned())
        });
        Format {
            masks: masks.filter_map(|m| Mask::parse(m)).collect(),
            new: entry.masks.len(),
            prefixes: prefixes.collect(),
            id: entry.id,
            name: entry.name,
            country: entry.country,
            kind: entry.kind,
            check: entry.check,
            is_secret: entry.secret,
            is_soft: entry.soft,
            calling_code: entry.calling_code,
        }
    });
    let formats = formats.collect();
    let iban = file.iban.iter();
    let iban = iban.filter_map(|(country, s)| Some((country.clone(), iban_mask(country, s)?)));
    All {
        formats,
        iban: iban.collect(),
    }
}

fn everything() -> &'static All {
    static ALL: OnceLock<All> = OnceLock::new();
    ALL.get_or_init(read)
}

/// All that there are
pub fn all() -> &'static [Format] {
    &everything().formats
}

/// One by its name. For what each country has in its own form, such as `phone`, `plate`, `postal-code` and `vat`, it is that of
/// `country`, which may not have one.
pub fn get(name: &str, country: &str) -> Option<&'static Format> {
    let mut all = all().iter();
    all.find(|f| f.id == name)
        .or_else(|| in_country(country).find(|f| f.kind == name))
}

/// Those of a country
pub fn in_country(country: &str) -> impl Iterator<Item = &'static Format> {
    let is_there = move |f: &&Format| !f.country.is_empty() && f.country == country;
    all().iter().filter(is_there)
}

/// The brand of a card by the start of its number, such as `visa`
pub fn brand(number: &str) -> Option<&'static str> {
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    let fits = |(from, to): &(String, String)| {
        let start = digits.get(..from.len())?;
        (from.as_str()..=to.as_str())
            .contains(&start)
            .then_some(from.len())
    };
    let longest = |f: &&'static Format| f.prefixes.iter().filter_map(fits).max();
    let brands = all().iter().filter(|f| longest(f).is_some());
    let best = brands.rev().max_by_key(longest)?;
    best.id.strip_prefix("card.")
}

/// Nothing longer fits into a mask, so nobody has to try.
const LONGEST: usize = 1000;

/// Only letters and digits, all of them large
fn bare(text: &str) -> String {
    let all = text.chars().filter(|c| c.is_alphanumeric());
    all.flat_map(char::to_uppercase).collect()
}

/// Why something isn't right
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// Something is missing.
    Incomplete,
    /// It can't be like that: a digit is wrong, or so.
    Wrong,
}

impl Format {
    /// Whether it only says which characters there can be
    fn is_free(&self) -> bool {
        FREE.contains(&&*self.id) || self.masks.iter().any(Mask::is_endless)
    }

    /// The masks for this text, as some depend on how it starts
    fn masks_for(&self, typed: &[char]) -> Vec<&Mask> {
        let text: String = typed.iter().collect();
        match &*self.id {
            "iban" => {
                let start: String = bare(&text).chars().take(2).collect();
                match everything().iban.get(&start) {
                    Some(mask) => vec![mask],
                    None => self.masks.iter().collect(),
                }
            }
            "card" => {
                let brand = brand(&text).and_then(|b| get(&format!("card.{b}"), ""));
                let own = brand.iter().flat_map(|b| &b.masks);
                own.chain(&self.masks).collect()
            }
            _ => self.masks.iter().collect(),
        }
    }

    /// Nothing if all is fine
    pub fn check(&self, text: &str) -> Option<Problem> {
        let text = text.trim();
        let chars: Vec<char> = text.chars().collect();
        let is_whole = |m: &&Mask| m.fit(&chars, true).is_some_and(|f| f.text() == text);
        // What was written without dashes is fine, too.
        let fits = self.masks_for(&chars).iter().any(is_whole)
            || (self.is_free() && !self.check.is_empty());
        if !fits {
            return match self.kind.as_str() {
                "phone" if phone::is_possible(text) => None,
                _ => Some(Problem::Incomplete),
            };
        }
        let is_right = match &*self.check {
            "" => true,
            "iban" => {
                let bare = bare(text);
                let (start, body) = bare.split_at_checked(4).unwrap_or_default();
                let is_known = everything()
                    .iban
                    .contains_key(start.get(..2).unwrap_or_default());
                is_known && numbers::by_97(body, start)
            }
            "bic" => {
                let country = text.get(4..6).unwrap_or_default();
                COUNTRIES.split(' ').any(|c| c == country)
            }
            name => match texts::check(name, text) {
                Some(is_right) => is_right,
                None => numbers::check(name, &bare(text)).unwrap_or(true),
            },
        };
        (!is_right).then_some(Problem::Wrong)
    }

    /// As programs keep it: without dots and dashes if they say nothing. Phone numbers are as in `+5511961234567`.
    pub fn plain(&self, text: &str) -> String {
        let text = text.trim();
        if self.kind == "phone" {
            return phone::plain(self, text);
        }
        match &*self.id {
            "ipv6" => return tidy_ipv6(text).unwrap_or_else(|| text.to_owned()),
            "hostname" => return text.to_lowercase(),
            id if DATES.contains(&id) => return text.to_owned(),
            _ => {}
        }
        match WITH_SIGNS.contains(&&*self.kind) {
            true => text.to_owned(),
            false => bare(text),
        }
    }
}

/// What a field takes: some formats, or masks that someone has written
#[derive(Debug, Clone)]
pub struct Shape {
    formats: Vec<&'static Format>,
    masks: Vec<Mask>,
}

/// What a text is like in its shape
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shaped {
    pub text: String,
    /// Where the caret is now, in bytes
    pub caret: usize,
}

impl Shape {
    /// `formats` are their names, with spaces between them, and `masks` has a line for each. Nothing if there are none.
    pub fn new(formats: &str, masks: &str, country: &str) -> Option<Self> {
        let formats = formats.split_whitespace();
        let shape = Self {
            formats: formats.filter_map(|name| get(name, country)).collect(),
            masks: masks.split('\n').filter_map(Mask::parse).collect(),
        };
        (!shape.formats.is_empty() || !shape.masks.is_empty()).then_some(shape)
    }

    /// Whether one of them is usually hidden
    pub fn is_secret(&self) -> bool {
        self.formats.iter().any(|f| f.is_secret)
    }

    /// Its formats, such as for the kind of keyboard that fits
    pub fn formats(&self) -> &[&'static Format] {
        &self.formats
    }

    /// Whether there are only digits in it, apart from signs
    pub fn has_only_digits(&self) -> bool {
        let of_formats = self.formats.iter().flat_map(|f| &f.masks[..f.new]);
        let mut all = self.masks.iter().chain(of_formats);
        !self.formats.iter().any(|f| f.is_free())
            && all.all(|m| m.allows('X').is_none() && m.allows('B').is_none())
    }

    /// What it looks like, for an empty field
    pub fn hint(&self) -> Option<String> {
        if let Some(mask) = self.masks.first() {
            return Some(mask.hint());
        }
        let format = self.formats.first().filter(|f| !f.is_free())?;
        match &*format.id {
            // Each country has its own.
            "iban" | "card" => None,
            _ => Some(format.masks.first()?.hint()),
        }
    }

    /// Put what was typed into the best mask, with the caret where it belongs. Nothing if a character has no place in any.
    pub fn fit(&self, text: &str, caret: usize) -> Option<Shaped> {
        let chars: Vec<char> = text.chars().collect();
        let before = text[..caret.min(text.len())].chars().count();
        let out = self.best(&chars, false)?;
        Some(shaped(&out.chars, before, chars.len()))
    }

    /// The same for something that was pasted or dropped: what has no place is left out.
    pub fn fit_any(&self, text: &str, caret: usize) -> Option<Shaped> {
        let text = text.trim_end();
        let caret = caret.min(text.len());
        if let Some(shaped) = self.fit(text, caret) {
            return Some(shaped);
        }
        // `CPF: 390.533.447-05`
        let mut left = String::new();
        let mut at = 0;
        for (i, c) in text.char_indices() {
            if left.len() < LONGEST / 2 && self.allows(c) {
                left.push(c);
                at += if i < caret { c.len_utf8() } else { 0 };
            }
        }
        // All that fits
        while !left.is_empty() {
            if let Some(shaped) = self.fit(&left, at.min(left.len())) {
                return Some(shaped);
            }
            left.pop();
        }
        None
    }

    fn allows(&self, c: char) -> bool {
        let of_formats = self.formats.iter().flat_map(|f| &f.masks);
        let mut all = self.masks.iter().chain(of_formats);
        all.any(|m| m.allows(c).is_some())
    }

    fn best(&self, chars: &[char], whole: bool) -> Option<Fitted> {
        let phone = || self.formats.iter().find(|f| f.kind == "phone");
        let is_abroad = chars.iter().find(|c| !c.is_whitespace()) == Some(&'+');
        if is_abroad && phone().is_some() {
            return phone::abroad(chars);
        }
        let of_formats = self.formats.iter().filter(|f| !f.is_free());
        let masks = of_formats.flat_map(|f| f.masks_for(chars));
        let fitted = self.masks.iter().chain(masks);
        let fitted = fitted.filter(|_| chars.len() <= LONGEST);
        let fitted = fitted.filter_map(|m| m.fit(chars, whole));
        let is_same = |f: &Fitted| f.chars.iter().map(|(c, _)| c).eq(chars);
        // What is right already stays as it is. Or else the first one of those that cost the same
        let best = fitted.min_by_key(|f| (f.cost, !(f.is_complete && is_same(f))));
        // With something that has no form, nobody knows yet where signs go.
        let free = self.formats.iter().filter(|f| f.is_free());
        let free = free.filter_map(|f| f.take_any(chars)).next();
        match (best, free) {
            (Some(best), Some(_)) if is_same(&best) => Some(best),
            (_, Some(free)) => Some(free),
            (Some(best), None) => Some(best),
            (None, None) => phone().and_then(|_| phone::any(chars)),
        }
    }

    /// What someone has typed, once they are done: signs that were missing at the end are there, and groups that can be
    /// shorter are as they have to be.
    pub fn finish(&self, text: &str) -> String {
        let text = text.trim();
        let chars: Vec<char> = text.chars().collect();
        let whole = self.best(&chars, true).map(|f| f.text());
        // Of several that fit, the one that is right
        let is_fine = |text: &String| self.problem(text).is_none();
        match whole {
            Some(whole) if is_fine(&whole) || !is_fine(&text.to_owned()) => whole,
            _ => text.to_owned(),
        }
    }

    /// The format that a text is in, if it is right, or the closest one
    pub fn format_of(&self, text: &str) -> Option<&'static Format> {
        let right = self.formats.iter().find(|f| f.check(text).is_none());
        let wrong = || {
            let is_wrong = |f: &&&Format| f.check(text) == Some(Problem::Wrong);
            self.formats.iter().find(is_wrong)
        };
        right.or_else(wrong).or(self.formats.first()).copied()
    }

    /// Nothing if all is fine, or nobody can tell for sure
    pub fn problem(&self, text: &str) -> Option<Problem> {
        let chars: Vec<char> = text.trim().chars().collect();
        let is_whole = |m: &Mask| {
            let fitted = m.fit(&chars, true);
            fitted.is_some_and(|f| f.text() == text.trim())
        };
        if self.masks.iter().any(is_whole) {
            return None;
        }
        let Some(format) = self.format_of(text) else {
            return Some(Problem::Incomplete);
        };
        let problem = format.check(text)?;
        let is_sure = problem == Problem::Incomplete || !format.is_soft;
        is_sure.then_some(problem)
    }

    /// See [`Format::plain`]. For a mask that someone has written, it is what was filled in.
    pub fn plain(&self, text: &str) -> String {
        if let Some(format) = self.format_of(text) {
            return format.plain(text);
        }
        let chars: Vec<char> = text.chars().collect();
        let Some(fitted) = self.best(&chars, false) else {
            return text.to_owned();
        };
        let all = fitted.chars.iter().zip(&fitted.filled);
        all.filter(|(_, is_filled)| **is_filled)
            .map(|((c, _), _)| *c)
            .collect()
    }
}

impl Format {
    /// Text that only has the characters that it can have
    fn take_any(&self, chars: &[char]) -> Option<Fitted> {
        let mut out = Vec::new();
        for (i, c) in chars.iter().enumerate() {
            // It is never at the start or end, as pasted text often has one there.
            let at_start = out.is_empty() && c.is_whitespace();
            match self.masks.iter().find_map(|m| m.allows(*c)) {
                Some(c) if !at_start => out.push((c, Some(i))),
                None if !c.is_whitespace() => return None,
                _ => {}
            }
        }
        Some(Fitted {
            filled: vec![true; out.len()],
            chars: out,
            cost: 0,
            is_complete: false,
        })
    }
}

/// The caret stays after the same character that it was after.
fn shaped(out: &[Out], before: usize, typed: usize) -> Shaped {
    let is_before = |(_, from): &Out| from.is_some_and(|i| i < before);
    let caret = match before {
        0 => 0,
        _ if before >= typed => out.len(),
        _ => out.iter().rposition(is_before).map_or(0, |i| i + 1),
    };
    let bytes = |out: &[Out]| out.iter().map(|(c, _)| c.len_utf8()).sum();
    Shaped {
        text: out.iter().map(|(c, _)| *c).collect(),
        caret: bytes(&out[..caret]),
    }
}

#[cfg(test)]
mod tests;
