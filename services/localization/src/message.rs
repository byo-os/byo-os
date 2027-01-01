//! Putting arguments into a message, which is a part of ICU MessageFormat.

use byo_kit::formats;
use byo_kit::language::{is_rtl, main_part};

use crate::plural::category;

const DEEPEST: usize = 16;

/// Around something whose direction isn't that of the text that it is in (FSI and PDI of Unicode)
const ISOLATE: char = '\u{2068}';
const END: char = '\u{2069}';

fn is_rtl_letter(c: char) -> bool {
    matches!(u32::from(c),
        0x0590..=0x08ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x10800..=0x10fff | 0x1e800..=0x1eeff)
}

/// What is between thousands, and before a fraction
fn separators(language: &str) -> (char, char) {
    match &*main_part(language) {
        "pt" if language == "pt-PT" => ('\u{a0}', ','),
        "es" if ["-MX", "-US"].iter().any(|c| language.ends_with(c)) => (',', '.'),
        "de" if language.ends_with("-CH") => ('’', '.'),
        "pt" | "de" | "es" | "it" | "nl" | "id" | "tr" | "da" | "el" | "hr" | "vi" | "ro"
        | "ca" | "sl" | "sr" | "bs" => ('.', ','),
        "fr" => ('\u{202f}', ','),
        "ru" | "uk" | "be" | "pl" | "cs" | "sk" | "sv" | "no" | "fi" | "bg" | "hu" | "lt"
        | "lv" | "et" => ('\u{a0}', ','),
        _ => (',', '.'),
    }
}

/// A number with the separators of a language
pub fn number(language: &str, text: &str) -> Option<String> {
    let value: f64 = text.trim().parse().ok()?;
    let plain = text.trim().trim_start_matches('-');
    let is_plain = plain.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    if !value.is_finite() || !is_plain {
        return None;
    }
    let (whole, part) = plain.split_once('.').unwrap_or((plain, ""));
    let (thousands, point) = separators(language);
    // Some begin with five digits.
    let least = match &*main_part(language) {
        "es" | "pl" | "it" => 5,
        "pt" if language == "pt-PT" => 5,
        _ => 4,
    };
    let mut out = String::new();
    if value < 0.0 {
        out.push('-');
    }
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && whole.len() >= least && (whole.len() - i).is_multiple_of(3) {
            out.push(thousands);
        }
        out.push(digit);
    }
    if !part.is_empty() {
        out.push(point);
        out.push_str(part);
    }
    Some(out)
}

/// What a message is filled with
pub struct Filling<'a, 'v> {
    pub language: &'a str,
    pub arguments: &'a dyn Fn(&str) -> Option<&'v str>,
}

struct Reader<'a, 'v> {
    text: &'a str,
    at: usize,
    filling: &'a Filling<'a, 'v>,
    is_rtl: bool,
}

impl<'a> Reader<'a, '_> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn next(&mut self) -> Option<char> {
        let c = self.rest().chars().next()?;
        self.at += c.len_utf8();
        Some(c)
    }

    fn space(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    fn take(&mut self, c: char) -> bool {
        self.space();
        let is = self.rest().starts_with(c);
        self.at += if is { c.len_utf8() } else { 0 };
        is
    }

    fn word(&mut self) -> Option<&'a str> {
        self.space();
        let rest = self.rest();
        let is_end = |c: char| c.is_whitespace() || matches!(c, '{' | '}' | ',' | '\'');
        let word = &rest[..rest.find(is_end)?];
        self.at += word.len();
        (!word.is_empty()).then_some(word)
    }

    /// Something that isn't a part of the message, so it may go in another direction
    fn put(&self, out: &mut String, value: &str) {
        // Numbers are fine in both.
        let is_other = match self.is_rtl {
            true => value
                .chars()
                .any(|c| c.is_alphabetic() && !is_rtl_letter(c)),
            false => value.chars().any(is_rtl_letter),
        };
        // What ends with a sign would leave that on the wrong side, as in “Ana (2)”.
        let is_loose = !value.chars().all(|c| c.is_alphanumeric() || c == ' ');
        let has_letters = value.chars().any(char::is_alphabetic);
        if is_other || (self.is_rtl && is_loose && has_letters) {
            out.push(ISOLATE);
            // One that isn't closed would go on in the message.
            out.extend(
                value
                    .chars()
                    .filter(|c| !matches!(c, '\u{2066}'..='\u{2069}' | '\u{202a}'..='\u{202e}')),
            );
            out.push(END);
        } else {
            out.push_str(value);
        }
    }

    /// Up to the `}` that ends it, or the end of everything at the outermost level. `hash` is what `#` stands for.
    fn message(&mut self, out: &mut String, hash: Option<&str>, depth: usize) -> Option<()> {
        if depth > DEEPEST {
            return None;
        }
        loop {
            let c = match self.next() {
                Some('}') if depth > 0 => return Some(()),
                Some(c) => c,
                None => return (depth == 0).then_some(()),
            };
            match c {
                '{' => self.argument(out, hash, depth)?,
                '#' if let Some(hash) = hash => out.push_str(hash),
                '\'' if self.rest().starts_with('\'') => {
                    self.next();
                    out.push('\'');
                }
                '\'' if self.rest().starts_with(['{', '}']) => {
                    let rest = self.rest();
                    let end = rest.find('\'').unwrap_or(rest.len());
                    out.push_str(&rest[..end]);
                    self.at += (end + 1).min(rest.len());
                }
                c => out.push(c),
            }
        }
    }

    fn argument(&mut self, out: &mut String, hash: Option<&str>, depth: usize) -> Option<()> {
        let language = self.filling.language;
        let name = self.word()?;
        let value = (self.filling.arguments)(name).unwrap_or_default();
        if self.take('}') {
            // The one that plurals are for
            match number(language, value).filter(|_| name == "count") {
                Some(number) => out.push_str(&number),
                None => self.put(out, value),
            }
            return Some(());
        }
        if !self.take(',') {
            return None;
        }
        let kind = self.word()?;
        let amount: Option<f64> = value.trim().parse().ok().filter(|n: &f64| n.is_finite());
        let point = separators(language).1.to_string();
        match kind {
            "number" | "bytes" | "percent" => {
                let text = match (kind, amount) {
                    ("number", _) => number(language, value),
                    ("bytes", Some(n)) => {
                        Some(formats::bytes(n.max(0.0) as u64).replace('.', &point))
                    }
                    (_, Some(n)) => Some(format!("{}%", (n * 100.0).round())),
                    _ => None,
                };
                self.put(out, text.as_deref().unwrap_or(value));
                self.take('}').then_some(())
            }
            "plural" | "select" if self.take(',') => {
                let is_plural = kind == "plural";
                let shown = number(language, value).unwrap_or_else(|| value.to_owned());
                let form = match is_plural {
                    true => category(language, amount.unwrap_or(0.0)),
                    false => value,
                };
                // The best one so far: that for exactly this, for its form, and for all others
                let mut best: Option<(u8, usize)> = None;
                let mut cases = 0;
                while !self.take('}') {
                    let case = self.word()?;
                    if !self.take('{') {
                        return None;
                    }
                    let exact = case.strip_prefix('=').filter(|_| is_plural);
                    let fits = match exact {
                        Some(n) if amount.is_some() && n.parse().ok() == amount => 3,
                        Some(_) => 0,
                        None if case == form => 2,
                        None if case == "other" => 1,
                        None => 0,
                    };
                    if fits > best.map_or(0, |(f, _)| f) {
                        best = Some((fits, self.at));
                    }
                    self.skip(depth + 1)?;
                    cases += 1;
                    if cases > 64 {
                        return None;
                    }
                }
                let end = self.at;
                let (_, start) = best?;
                self.at = start;
                let hash = if is_plural { Some(&*shown) } else { hash };
                self.message(out, hash, depth + 1)?;
                self.at = end;
                Some(())
            }
            _ => None,
        }
    }

    /// Go past a part that isn't shown.
    fn skip(&mut self, mut depth: usize) -> Option<()> {
        let outer = depth - 1;
        while depth > outer {
            match self.next()? {
                '{' => depth += 1,
                '}' => depth -= 1,
                '\'' if self.rest().starts_with(['{', '}']) => {
                    let rest = self.rest();
                    self.at += rest.find('\'').map_or(rest.len(), |end| end + 1);
                }
                _ => {}
            }
        }
        Some(())
    }
}

/// The message with its arguments, or nothing if there is a mistake in it
pub fn fill(message: &str, filling: &Filling) -> Option<String> {
    let mut reader = Reader {
        text: message,
        at: 0,
        filling,
        is_rtl: is_rtl(filling.language),
    };
    let mut out = String::with_capacity(message.len());
    reader.message(&mut out, None, 0)?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(language: &str, message: &str, all: &[(&str, &str)]) -> Option<String> {
        let arguments = |name: &str| all.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
        fill(
            message,
            &Filling {
                language,
                arguments: &arguments,
            },
        )
    }

    fn is(language: &str, message: &str, all: &[(&str, &str)], expected: &str) {
        assert_eq!(
            of(language, message, all).as_deref(),
            Some(expected),
            "{message}"
        );
    }

    #[test]
    fn arguments() {
        is(
            "en",
            "Delete “{name}”?",
            &[("name", "{x} '")],
            "Delete “{x} '”?",
        );
        is("en", "can't '{'x'}' ''", &[], "can't {x} '");
        is(
            "pt-BR",
            "{count} em {year}",
            &[("count", "1234"), ("year", "2026")],
            "1.234 em 2026",
        );
        is(
            "en",
            "{a, number} {b, bytes} {c, percent}",
            &[("a", "-1234567.5"), ("b", "1500000"), ("c", "0.5")],
            "-1,234,567.5 1.5 MB 50%",
        );
        is("de", "{b, bytes}", &[("b", "1500000")], "1,5 MB");
        is("en", "{missing}.", &[], ".");
    }

    #[test]
    fn choices() {
        let message = "{n, plural, =0 {none} one {# file} other {# files}} {who, select, f {hers} m {his} other {theirs}}";
        is("en", message, &[("n", "0"), ("who", "f")], "none hers");
        is("en", message, &[("n", "1"), ("who", "x")], "1 file theirs");
        is(
            "en",
            message,
            &[("n", "5000"), ("who", "m")],
            "5,000 files his",
        );
        let inside =
            "{g, select, f {{n, plural, one {# foto dela} other {# fotos dela}}} other {'}' #}}";
        is("pt-BR", inside, &[("g", "f"), ("n", "2")], "2 fotos dela");
        is("pt-BR", inside, &[("g", "m"), ("n", "2")], "} #");
    }

    #[test]
    fn directions() {
        is(
            "he",
            "למחוק את {name}?",
            &[("name", "Plan (2)")],
            "למחוק את \u{2068}Plan (2)\u{2069}?",
        );
        is(
            "he",
            "{name} {count}",
            &[("name", "דנה"), ("count", "3")],
            "דנה 3",
        );
        is(
            "en",
            "Hi {name}!",
            &[("name", "דנה")],
            "Hi \u{2068}דנה\u{2069}!",
        );
        is("en", "Hi {name}!", &[("name", "Ana (2)")], "Hi Ana (2)!");
        // It can't end what is around it.
        is(
            "he",
            "{name}",
            &[("name", "a\u{2069}\u{202e}b")],
            "\u{2068}ab\u{2069}",
        );
    }

    #[test]
    fn mistakes() {
        for message in [
            "{",
            "{a",
            "{a, x}",
            "{a, plural}",
            "{a, plural, one {x}",
            "{a b}",
            "{a, select, x {y}}",
            "{}",
        ] {
            assert_eq!(of("en", message, &[("a", "5")]), None, "{message}");
        }
        let deep = "{a, select, other {".repeat(1000);
        assert_eq!(of("en", &deep, &[]), None);
        is("en", "a } b", &[], "a } b");
    }
}
