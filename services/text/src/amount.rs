//! Numbers, amounts of money and percentages that people type: separators come by themselves, as they are where someone lives.
//! What programs get is always a number such as `-1234.5`.

use std::cmp::Ordering;
use std::ops::Range;

use byo::protocol::Prop;
use byo_kit::formats;
use byo_kit::localized::numbers::{self, Numbers};
use byo_masks::Shaped;

use crate::prop;

/// More digits than that aren't numbers any more.
const MOST: usize = 30;

/// How many digits there can be after the point if nobody says so
const MOST_PARTS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Plain,
    Money,
    /// The sign of the currency is at the start, and what is negative is in parentheses.
    Accounting,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Amount {
    kind: Kind,
    numbers: Numbers,
    /// How many digits there are after the point, at least and at most
    parts: (usize, usize),
    /// Digits fill it from the end, as at a till: 1, 2, 3 is 1.23.
    by_cents: bool,
    /// What is next to it, such as `R$`
    pub before: String,
    pub after: String,
    least: Option<f64>,
    most: Option<f64>,
    step: Number,
}

/// A number with all its digits
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Number {
    is_negative: bool,
    whole: String,
    part: String,
    /// There is a point, maybe with nothing after it yet.
    has_point: bool,
}

impl Number {
    /// One as programs write it
    fn read(text: &str) -> Option<Self> {
        let text = text.trim();
        let (is_negative, text) = match text.strip_prefix('-') {
            Some(text) => (true, text),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        let (whole, part) = text.split_once('.').unwrap_or((text, ""));
        let is_fine = |t: &str| t.len() <= MOST && t.bytes().all(|b| b.is_ascii_digit());
        let has_some = !whole.is_empty() || !part.is_empty();
        (has_some && is_fine(whole) && is_fine(part)).then(|| Self {
            is_negative,
            whole: whole.trim_start_matches('0').to_owned(),
            part: part.to_owned(),
            has_point: !part.is_empty(),
        })
    }

    fn is_empty(&self) -> bool {
        self.whole.is_empty() && self.part.is_empty()
    }

    fn is_zero(&self) -> bool {
        self.whole
            .bytes()
            .chain(self.part.bytes())
            .all(|b| b == b'0')
    }

    /// As programs write it
    fn plain(&self) -> String {
        let sign = if self.is_negative && !self.is_zero() {
            "-"
        } else {
            ""
        };
        let whole = self.whole.trim_start_matches('0');
        let whole = if whole.is_empty() { "0" } else { whole };
        match self.part.trim_end_matches('0') {
            "" => format!("{sign}{whole}"),
            part => format!("{sign}{whole}.{part}"),
        }
    }

    /// All of it in the smallest unit of so many digits after the point, if it isn't too large
    fn units(&self, parts: usize) -> Option<i128> {
        let part = self.part.get(..parts).unwrap_or(&self.part);
        let all = format!("{}{part:0<parts$}", self.whole);
        let units: i128 = if all.is_empty() { 0 } else { all.parse().ok()? };
        Some(if self.is_negative { -units } else { units })
    }

    fn of_units(units: i128, parts: usize) -> Self {
        let all = format!("{:0>1$}", units.unsigned_abs(), parts + 1);
        let (whole, part) = all.split_at(all.len() - parts);
        Self {
            is_negative: units < 0,
            whole: whole.trim_start_matches('0').to_owned(),
            part: part.to_owned(),
            has_point: parts > 0,
        }
    }

    /// With no more digits after the point than that
    fn round(self, parts: usize) -> Self {
        if self.part.len() <= parts {
            return self;
        }
        let is_up = self.part.as_bytes()[parts] >= b'5';
        let Some(units) = self.units(parts) else {
            return self;
        };
        let up = i128::from(is_up) * if self.is_negative { -1 } else { 1 };
        Self {
            // Whoever reads this may want to know that it isn't quite nothing.
            is_negative: self.is_negative,
            ..Self::of_units(units + up, parts)
        }
    }
}

impl Amount {
    /// Nothing if `name` isn't one of these formats
    pub fn new(name: &str, props: &[Prop]) -> Option<Self> {
        let count = |name| prop(props, name).and_then(|v| v.parse::<usize>().ok());
        let kind = match name {
            "number" | "integer" | "percent" => Kind::Plain,
            "currency" => Kind::Money,
            "accounting" => Kind::Accounting,
            _ => return None,
        };
        let now = formats::now();
        let language = byo_kit::localized::code();
        let mut numbers = byo_kit::localized::numbers();
        if prop(props, "separators") == Some("none") {
            numbers.thousands = "";
        }
        let currency = prop(props, "currency").unwrap_or(now.currency);
        let parts = match name {
            "integer" => (0, 0),
            "number" | "percent" => (0, MOST_PARTS),
            _ => (numbers::cents(currency), numbers::cents(currency)),
        };
        // `digits=2`, or `digits=0-4` if there can be fewer
        let parts = match prop(props, "digits").filter(|_| name != "integer") {
            Some(text) => {
                let (least, most) = text.split_once('-').unwrap_or((text, text));
                let number = |t: &str| t.trim().parse::<usize>().ok().map(|n| n.min(MOST_PARTS));
                number(least).zip(number(most)).filter(|(a, b)| a <= b)
            }
            None => Some(parts),
        };
        let parts = parts.unwrap_or((0, MOST_PARTS));
        let sign = match prop(props, "currency-sign") {
            Some("none") => "",
            Some("code") => currency,
            _ => numbers::sign(&language, currency),
        };
        let (before, after) = match (kind, name) {
            (Kind::Plain, "percent") => (String::new(), "%".to_owned()),
            (Kind::Plain, _) => (String::new(), prop(props, "unit").unwrap_or("").to_owned()),
            _ if sign.is_empty() => Default::default(),
            _ => numbers::around(&language, sign),
        };
        let step = prop(props, "step").and_then(Number::read);
        let limit = |name| prop(props, name).and_then(|v| v.parse::<f64>().ok());
        Some(Self {
            kind,
            numbers,
            parts,
            by_cents: prop(props, "entry") == Some("cents") && parts.1 > 0,
            before: before.trim().to_owned(),
            after: after.trim().to_owned(),
            least: limit("min"),
            most: limit("max"),
            step: step
                .filter(|s| !s.is_zero())
                .unwrap_or_else(|| Number::of_units(1, 0)),
        })
        .filter(|_| count("digits").is_none_or(|n| n <= MOST_PARTS))
    }

    /// The sign of the currency is at the start, and the number at the end.
    pub fn is_apart(&self) -> bool {
        self.kind == Kind::Accounting
    }

    pub fn can_have_point(&self) -> bool {
        self.parts.1 > 0
    }

    fn can_be_negative(&self) -> bool {
        self.least.is_none_or(|l| l < 0.0)
    }

    /// Something typed or pasted, with only digits, the point that is used here, and a minus. Nothing if it can't be there.
    fn clean(&self, text: &str) -> Option<String> {
        let text = formats::plain_digits(text);
        let point = self.numbers.point;
        let count = text.chars().count();
        let digits = |t: &str| t.chars().filter(char::is_ascii_digit).count();
        if count == 1 {
            return Some(match &*text {
                t if t == point => t.to_owned(),
                t if t == self.numbers.thousands => String::new(),
                // The key next to the digits, wherever that isn't what people write
                "." | "," | "٫" => point.to_owned(),
                "-" | "−" | "(" => "-".to_owned(),
                " " | "\u{a0}" | "\u{202f}" | ")" | "’" | "'" | "٬" | "+" => String::new(),
                t if digits(t) == 1 => t.to_owned(),
                _ => return None,
            });
        }
        let is_point = |c: &char| matches!(c, '.' | ',' | '٫');
        let signs: Vec<(usize, char)> = text.char_indices().filter(|(_, c)| is_point(c)).collect();
        let at = signs.last().and_then(|&(at, sign)| {
            let is_only = signs.iter().filter(|(_, c)| *c == sign).count() == 1;
            let is_own = point.starts_with(sign);
            let after = digits(&text[at..]);
            // `1.234` can be one or the other, so it is as it is here.
            let is_group = signs.len() == 1 && after == 3 && !is_own;
            (is_only && !is_group).then_some(at)
        });
        let mut out = String::new();
        for (i, c) in text.char_indices() {
            match c {
                '0'..='9' => out.push(c),
                '-' | '−' | '(' if out.is_empty() => out.push('-'),
                _ if Some(i) == at => out.push_str(point),
                _ => {}
            }
        }
        Some(out).filter(|o| digits(o) > 0 || count == 0)
    }

    /// What is in the field, and which of it means something: digits, the point and a minus
    fn read(&self, text: &str) -> Number {
        let mut number = Number::default();
        for c in formats::plain_digits(text).chars() {
            match c {
                '-' | '(' => number.is_negative = true,
                '0'..='9' if number.has_point => number.part.push(c),
                '0'..='9' => number.whole.push(c),
                c if self.numbers.point.starts_with(c) => number.has_point = true,
                _ => {}
            }
        }
        number
    }

    fn write(&self, number: &Number) -> String {
        let whole = match &*number.whole {
            "" if number.has_point => "0",
            whole => whole,
        };
        let mut text = self.numbers.write(whole).unwrap_or_default();
        if number.has_point {
            text.push_str(self.numbers.point);
            text.push_str(&self.numbers.shape(&number.part));
        }
        match (number.is_negative, self.kind) {
            (false, _) => text,
            // It may only be the start of something.
            (true, Kind::Accounting) if !number.is_empty() => format!("({text})"),
            (true, _) => format!("-{text}"),
        }
    }

    /// Put `inserted` in the place of a part of a text. Nothing if it can't be there.
    pub fn edit(&self, text: &str, range: Range<usize>, inserted: &str) -> Option<Shaped> {
        let new = self.clean(inserted)?;
        if new.is_empty() && !inserted.is_empty() {
            return Some(Shaped {
                text: text.to_owned(),
                caret: range.end,
            });
        }
        let counts = |t: &str| {
            let all = formats::plain_digits(t);
            let is_it = |c: &char| c.is_ascii_digit() || self.numbers.point.starts_with(*c);
            all.chars().filter(is_it).count()
        };
        let start = format!("{}{new}", &text[..range.start]);
        let end = &text[range.end..];
        let has_minus = |t: &str| t.contains(['-', '(']);
        let at_start = counts(&text[..range.start]) == 0;
        if new.starts_with('-') && (!self.can_be_negative() || !at_start || has_minus(end)) {
            return None;
        }
        let whole = format!("{start}{end}");
        if whole.matches(self.numbers.point).count() > 1 {
            return None;
        }
        if self.by_cents {
            return self.edit_cents(&whole, counts(end), new.is_empty());
        }
        let mut number = self.read(&whole);
        let is_typed = inserted.chars().count() <= 1;
        if number.has_point && !self.can_have_point()
            || number.part.len() > self.parts.1
            || number.whole.len() > MOST
        {
            // What is pasted can have more digits than one sees here.
            if is_typed || number.whole.len() > MOST {
                return None;
            }
            number = number.round(self.parts.1);
            number.has_point &= self.can_have_point();
        }
        let before = counts(&start);
        let zeros = match number.whole.trim_start_matches('0') {
            "" if !number.whole.is_empty() => number.whole.len() - 1,
            rest => number.whole.len() - rest.len(),
        };
        number.whole.drain(..zeros);
        // A 0 that comes before a point by itself is before the caret, too.
        let added = usize::from(number.has_point && number.whole.is_empty() && before > 0);
        let before = before.saturating_sub(zeros) + added;
        let text = self.write(&number);
        let caret = match before {
            0 if has_minus(&start) => text.find(['-', '(']).map_or(0, |i| i + 1),
            0 => 0,
            _ => self.after(&text, before),
        };
        Some(Shaped { text, caret })
    }

    /// The place after so many digits and points
    fn after(&self, text: &str, count: usize) -> usize {
        let plain = formats::plain_digits(text);
        let is_it = |c: char| c.is_ascii_digit() || self.numbers.point.starts_with(c);
        let mut all = text.char_indices().zip(plain.chars());
        let last = all.by_ref().filter(|(_, c)| is_it(*c)).nth(count - 1);
        last.map_or_else(
            || text.trim_end_matches(')').len(),
            |((i, c), _)| i + c.len_utf8(),
        )
    }

    fn edit_cents(&self, whole: &str, after: usize, is_deleted: bool) -> Option<Shaped> {
        let number = self.read(whole);
        let digits = format!("{}{}", number.whole, number.part);
        let digits = digits.trim_start_matches('0');
        if digits.len() > MOST {
            return None;
        }
        let is_all = self.read(whole).is_empty() || digits.is_empty() && is_deleted;
        if is_all {
            let text = if number.is_negative { "-" } else { "" };
            return Some(Shaped {
                text: text.to_owned(),
                caret: text.len(),
            });
        }
        let parts = self.parts.1;
        let all = format!("{:0>1$}", digits, parts + 1);
        let (whole, part) = all.split_at(all.len() - parts);
        let number = Number {
            whole: whole.to_owned(),
            part: part.to_owned(),
            has_point: true,
            ..number
        };
        let text = self.write(&number);
        // The caret stays as far from the end.
        let left = (all.len() + 1).saturating_sub(after);
        let caret = match left {
            0 => 0,
            left => self.after(&text, left),
        };
        Some(Shaped { text, caret })
    }

    /// A number from a program
    pub fn show(&self, value: &str) -> Option<String> {
        let number = Number::read(value)?.round(self.parts.1);
        Some(self.finish_number(number))
    }

    fn finish_number(&self, mut number: Number) -> String {
        number.is_negative &= !number.is_zero();
        let (least, _) = self.parts;
        // More than are needed only if someone has typed them
        while number.part.len() < least {
            number.part.push('0');
        }
        number.has_point = !number.part.is_empty();
        if number.whole.is_empty() {
            number.whole.push('0');
        }
        self.write(&number)
    }

    /// What someone has typed, once they are done
    pub fn finish(&self, text: &str) -> String {
        let number = self.read(text);
        match number.is_empty() {
            true => String::new(),
            false => self.finish_number(number),
        }
    }

    /// As programs get it
    pub fn plain(&self, text: &str) -> String {
        let number = self.read(text);
        match number.is_empty() {
            true => String::new(),
            false => number.plain(),
        }
    }

    pub fn problem(&self, text: &str) -> Option<&'static str> {
        let value: f64 = self.plain(text).parse().ok()?;
        let is = |limit: Option<f64>, wanted| {
            limit.is_some_and(|l| value.partial_cmp(&l) == Some(wanted))
        };
        match () {
            () if is(self.least, Ordering::Less) => Some("too-small"),
            () if is(self.most, Ordering::Greater) => Some("too-large"),
            () => None,
        }
    }

    /// The next number up or down, as far as it may go
    pub fn next(&self, text: &str, steps: i32) -> Option<String> {
        let number = Number::read(&self.plain(text)).unwrap_or_default();
        let parts = self
            .step
            .part
            .len()
            .max(number.part.len())
            .min(self.parts.1);
        let sum = self.step.units(parts)?.checked_mul(i128::from(steps))?;
        let sum = Number::of_units(number.units(parts)?.checked_add(sum)?, parts);
        let value: f64 = sum.plain().parse().ok()?;
        let limit = match steps > 0 {
            true => self.most.filter(|m| value > *m),
            false => self.least.filter(|l| value < *l),
        };
        match limit {
            // It may be beyond that already, and then only goes back.
            Some(limit) => self.show(&limit.to_string()),
            None => Some(self.finish_number(sum)),
        }
    }

    /// For an empty field
    pub fn hint(&self) -> String {
        self.finish_number(Number::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amount(name: &str, props: &[(&str, &str)], numbers: &str) -> Amount {
        let props: Vec<Prop> = props.iter().map(|(k, v)| Prop::val(*k, *v)).collect();
        let mut amount = Amount::new(name, &props).unwrap();
        let has_none = amount.numbers.thousands.is_empty();
        amount.numbers = Numbers::of("en").like(numbers);
        if has_none {
            amount.numbers.thousands = "";
        }
        amount
    }

    fn typed(amount: &Amount, text: &str) -> String {
        let mut now = Shaped {
            text: String::new(),
            caret: 0,
        };
        for c in text.chars() {
            let new = amount.edit(&now.text, now.caret..now.caret, &c.to_string());
            now = new.unwrap_or(now);
        }
        now.text
    }

    #[test]
    fn separators_come_by_themselves() {
        let en = amount("number", &[], "1,234.5");
        assert_eq!(typed(&en, "1234567.5"), "1,234,567.5");
        assert_eq!(typed(&en, "-12a34"), "-1,234");
        assert_eq!(typed(&en, ".5"), "0.5");
        assert_eq!(typed(&en, "007"), "7");
        assert_eq!(typed(&en, "0.05"), "0.05");
        assert_eq!(typed(&en, "1.2.3"), "1.23");
        assert_eq!(typed(&en, "١٢٣٤"), "1,234");
        assert_eq!(en.plain("-1,234.50"), "-1234.5");
        assert_eq!(en.plain("-"), "");
        let de = amount("number", &[], "1.234,5");
        assert_eq!(typed(&de, "1234,5"), "1.234,5");
        assert_eq!(typed(&de, "1.234"), "1.234");
        assert_eq!(de.plain("1.234,5"), "1234.5");
        let fr = amount("number", &[], "1 234,5");
        assert_eq!(typed(&fr, "1234.5"), "1\u{202f}234,5");
        let none = amount("number", &[("separators", "none")], "1,234.5");
        assert_eq!(typed(&none, "1234"), "1234");
    }

    #[test]
    fn the_caret() {
        let en = amount("number", &[], "1,234.5");
        let edit = |text: &str, range: Range<usize>, new: &str| {
            let shaped = en.edit(text, range, new).unwrap();
            format!(
                "{}|{}",
                &shaped.text[..shaped.caret],
                &shaped.text[shaped.caret..]
            )
        };
        assert_eq!(edit("1,234", 1..1, "0"), "10|,234");
        assert_eq!(edit("1,234", 0..1, ""), "|234");
        // The separator itself can't go, but the caret passes it.
        assert_eq!(edit("1,234", 1..2, ""), "1|,234");
        assert_eq!(edit("234", 0..0, "-"), "-|234");
        assert_eq!(edit("234", 3..3, "5"), "2,345|");
        assert_eq!(edit("5", 0..0, "."), "0.|5");
    }

    #[test]
    fn pasted() {
        let en = amount("currency", &[("currency", "USD")], "1,234.5");
        let paste = |a: &Amount, text: &str| a.edit("", 0..0, text).map(|s| s.text);
        assert_eq!(paste(&en, "US$ 1,234.567").unwrap(), "1,234.57");
        assert_eq!(paste(&en, "1.234,50 €").unwrap(), "1,234.50");
        assert_eq!(paste(&en, "1 234,5").unwrap(), "1,234.5");
        assert_eq!(paste(&en, "1,234").unwrap(), "1,234");
        assert_eq!(paste(&en, "1,234,567").unwrap(), "1,234,567");
        assert_eq!(paste(&en, "(12.50)").unwrap(), "-12.50");
        assert_eq!(paste(&en, "nothing"), None);
        let de = amount("number", &[], "1.234,5");
        assert_eq!(paste(&de, "1234.5").unwrap(), "1.234,5");
    }

    #[test]
    fn money_and_accounting() {
        let brl = amount("currency", &[("currency", "BRL")], "1.234,5");
        assert_eq!(typed(&brl, "1234,567"), "1.234,56");
        assert_eq!(brl.finish("1.234,5"), "1.234,50");
        assert_eq!(brl.show("1234.5").unwrap(), "1.234,50");
        assert_eq!(brl.show("-0.005").unwrap(), "-0,01");
        assert_eq!(brl.show("-0.001").unwrap(), "0,00");
        assert_eq!(brl.show("nothing"), None);
        let jpy = amount("currency", &[("currency", "JPY")], "1,234.5");
        assert_eq!(typed(&jpy, "1234.5"), "12,345");
        let usd = amount("accounting", &[("currency", "USD")], "1,234.5");
        assert!(usd.is_apart());
        assert_eq!(usd.show("-1234.5").unwrap(), "(1,234.50)");
        assert_eq!(usd.plain("(1,234.50)"), "-1234.5");
        assert_eq!(typed(&usd, "-12"), "(12)");
        assert_eq!(usd.edit("(12)", 3..3, "3").unwrap().caret, 4);
    }

    #[test]
    fn from_the_end() {
        let usd = amount(
            "currency",
            &[("currency", "USD"), ("entry", "cents")],
            "1,234.5",
        );
        assert_eq!(typed(&usd, "1"), "0.01");
        assert_eq!(typed(&usd, "123456"), "1,234.56");
        let less = usd.edit("1,234.56", 7..8, "").unwrap();
        assert_eq!((less.text.as_str(), less.caret), ("123.45", 6));
        assert_eq!(usd.edit("0.01", 3..4, "").unwrap().text, "");
        let middle = usd.edit("1.23", 1..1, "9").unwrap();
        assert_eq!((middle.text.as_str(), middle.caret), ("19.23", 2));
    }

    #[test]
    fn limits_and_steps() {
        let amount = amount(
            "number",
            &[("min", "0"), ("max", "10"), ("step", "0.25")],
            "1,234.5",
        );
        assert_eq!(typed(&amount, "-5"), "5");
        assert_eq!(amount.problem("11"), Some("too-large"));
        assert_eq!(amount.problem("10"), None);
        assert_eq!(amount.next("1", 1).unwrap(), "1.25");
        assert_eq!(amount.next("", 1).unwrap(), "0.25");
        assert_eq!(amount.next("0.1", -1).unwrap(), "0");
        assert_eq!(amount.next("9.9", 1).unwrap(), "10");
        assert_eq!(amount.next("0.1", 2).unwrap(), "0.60");
    }

    /// Nothing that someone does anywhere may crash.
    #[test]
    fn anything() {
        let all = ["number", "integer", "percent", "currency", "accounting"];
        let pieces = [
            "",
            "1",
            "-",
            ".",
            ",",
            "(",
            "abc",
            "1.2.3,4",
            "٣٤",
            "9999999999999999999999999999999999",
            "0",
        ];
        for name in all {
            for entry in ["", "cents"] {
                for numbers in byo_kit::formats::NUMBERS {
                    let amount = amount(name, &[("entry", entry)], numbers);
                    let mut texts = vec![String::new()];
                    for _ in 0..3 {
                        let mut new = Vec::new();
                        for text in &texts {
                            for from in 0..=text.len() {
                                let to = (from + 1).min(text.len());
                                if !text.is_char_boundary(from) || !text.is_char_boundary(to) {
                                    continue;
                                }
                                for piece in pieces {
                                    if let Some(s) = amount.edit(text, from..to, piece) {
                                        assert!(s.text.is_char_boundary(s.caret));
                                        amount.finish(&s.text);
                                        amount.next(&s.text, 1);
                                        new.push(s.text);
                                    }
                                }
                            }
                        }
                        new.sort();
                        new.dedup();
                        new.truncate(60);
                        texts = new;
                    }
                }
            }
        }
    }
}
