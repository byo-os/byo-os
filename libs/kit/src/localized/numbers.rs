//! Numbers and amounts of money, with the separators and digits that someone wants.

use super::dates;

/// The digits that numbers are written with
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Digits {
    #[default]
    Latin,
    /// Those of the language, if it has others: ٠١٢ for Arabic
    Native,
}

/// How numbers are written
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Numbers {
    pub point: &'static str,
    pub thousands: &'static str,
    /// How many digits a number has at least if it has separators
    pub least: usize,
    /// As in India, with groups of two after the first one: 12,34,567
    pub has_lakhs: bool,
    /// The first digit
    pub zero: char,
}

impl Numbers {
    pub fn of(language: &str) -> Self {
        let known = dates::language(language);
        let (thousands, point) = match language {
            "es-MX" | "es-US" => (",", "."),
            "de-CH" | "de-LI" | "fr-CH" | "it-CH" => ("’", "."),
            "de-AT" => ("\u{a0}", ","),
            "en-ZA" => ("\u{a0}", ","),
            _ => (known.thousands, known.point),
        };
        Self {
            point,
            thousands,
            least: known.least,
            has_lakhs: language.ends_with("-IN") || known.percent.starts_with("#,##,"),
            zero: if known.code == "fa" { '۰' } else { '0' },
        }
    }

    /// With the separators of `1.234,5` and so on, whatever the language is. Nothing if nobody knows this.
    pub fn like(mut self, example: &str) -> Self {
        (self.thousands, self.point) = match example {
            "1,234.5" => (",", "."),
            "1.234,5" => (".", ","),
            "1 234,5" => ("\u{202f}", ","),
            "1 234.5" => ("\u{202f}", "."),
            "1’234.5" | "1'234.5" => ("’", "."),
            "1234.5" => ("", "."),
            "1234,5" => ("", ","),
            _ => return self,
        };
        self.least = self.least.min(4);
        self
    }

    pub fn digits(mut self, digits: Digits, language: &str) -> Self {
        self.zero = match (digits, &*crate::language::main_part(language)) {
            (Digits::Native, "ar") => '٠',
            (Digits::Native, "fa" | "ur") => '۰',
            (Digits::Native, "hi" | "ne" | "mr") => '०',
            (Digits::Native, "bn") => '০',
            (Digits::Native, "th") => '๐',
            (Digits::Native, "mn") if language.contains("Mong") => '᠐',
            _ => '0',
        };
        self
    }

    /// A number that is written as in programs, such as `-1234.5`. `None` if it is something else.
    pub fn write(&self, text: &str) -> Option<String> {
        let text = text.trim();
        let value: f64 = text.parse().ok()?;
        let plain = text.trim_start_matches('-');
        let is_plain = plain.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        if !value.is_finite() || !is_plain {
            return None;
        }
        let (whole, part) = plain.split_once('.').unwrap_or((plain, ""));
        let mut out = String::new();
        if value < 0.0 {
            out.push('-');
        }
        for (i, digit) in whole.chars().enumerate() {
            let left = whole.len() - i;
            let is_end = match self.has_lakhs {
                true => left == 3 || (left > 3 && (left - 3).is_multiple_of(2)),
                false => left.is_multiple_of(3),
            };
            if i > 0 && whole.len() >= self.least && is_end {
                out.push_str(self.thousands);
            }
            out.push(digit);
        }
        if !part.is_empty() {
            out.push_str(self.point);
            out.push_str(part);
        }
        Some(self.shape(&out))
    }

    /// The same text with other digits
    pub fn shape(&self, text: &str) -> String {
        if self.zero == '0' {
            return text.to_owned();
        }
        let digit = |c: char| match c.to_digit(10) {
            Some(d) => char::from_u32(u32::from(self.zero) + d).unwrap_or(c),
            None => c,
        };
        text.chars().map(digit).collect()
    }
}

/// How many digits a currency has after the point
pub fn cents(currency: &str) -> usize {
    match currency {
        "CLP" | "IDR" | "IRR" | "ISK" | "JPY" | "KRW" | "VND" | "XAF" | "XOF" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

/// The sign of a currency as people write it there, such as `US$`, or its code
pub fn sign<'a>(language: &str, currency: &'a str) -> &'a str {
    let signs = dates::language(language).signs;
    let found = signs.iter().find(|(code, _)| *code == currency);
    found.map_or(currency, |(_, sign)| sign)
}

/// What is before and after an amount of money, such as `R$ ` and nothing. `sign` is the code of the currency, or what stands for it.
pub fn around(language: &str, sign: &str) -> (String, String) {
    let pattern = dates::language(language).money;
    let pattern = pattern.split(';').next().unwrap_or(pattern);
    let start = pattern.find(['#', '0']).unwrap_or(0);
    let end = pattern.rfind(['#', '0']).map_or(0, |i| i + 1);
    let (before, after) = (&pattern[..start], &pattern[end..]);
    // A code or `CHF` isn't right next to the digits.
    let is_word = sign.ends_with(|c: char| c.is_alphabetic());
    let space = if is_word && before.ends_with('¤') {
        "\u{a0}"
    } else {
        ""
    };
    (
        format!("{}{space}", before.replace('¤', sign)),
        after.replace('¤', sign),
    )
}

/// An amount of money, such as `R$ 1.234,50`
pub fn money(
    language: &str,
    numbers: &Numbers,
    amount: f64,
    currency: &str,
    digits: usize,
) -> String {
    let number = format!("{:.digits$}", amount.abs());
    let number = numbers.write(&number).unwrap_or(number);
    let (before, after) = around(language, sign(language, currency));
    let minus = if amount < 0.0 { "-" } else { "" };
    format!("{minus}{before}{number}{after}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separators() {
        let of = |language, text| Numbers::of(language).write(text).unwrap_or_default();
        assert_eq!(of("en", "1234567.50"), "1,234,567.50");
        assert_eq!(of("pt-BR", "1234.5"), "1.234,5");
        assert_eq!(of("es", "1234"), "1234");
        assert_eq!(of("es", "12345"), "12.345");
        assert_eq!(of("es-419", "1234"), "1,234");
        assert_eq!(of("fr", "12345"), "12\u{202f}345");
        assert_eq!(of("hi", "1234567"), "12,34,567");
        assert_eq!(of("fa", "1234.5"), "۱٬۲۳۴٫۵");
        assert_eq!(of("en", "1e5"), "");
        assert_eq!(of("en", "-0.5"), "-0.5");
    }

    #[test]
    fn what_someone_has_chosen() {
        let numbers = Numbers::of("en").like("1 234,5");
        assert_eq!(numbers.write("1234.5").unwrap(), "1\u{202f}234,5");
        assert_eq!(Numbers::of("en").like("?"), Numbers::of("en"));
        let numbers = Numbers::of("ar").digits(Digits::Native, "ar-EG");
        assert_eq!(numbers.write("120").unwrap(), "١٢٠");
    }

    #[test]
    fn amounts() {
        let of = |language, amount, currency| {
            let numbers = Numbers::of(language);
            money(language, &numbers, amount, currency, cents(currency))
        };
        assert_eq!(of("en", 1234.5, "USD"), "$1,234.50");
        assert_eq!(of("en", 5.0, "CHF"), "CHF\u{a0}5.00");
        assert_eq!(of("pt-BR", -1234.5, "BRL"), "-R$\u{a0}1.234,50");
        assert_eq!(of("de", 3.0, "EUR"), "3,00\u{a0}€");
        assert_eq!(of("ja", 1200.0, "JPY"), "￥1,200");
        assert_eq!(of("xx", 1.0, "XYZ"), "XYZ\u{a0}1.00");
    }
}
