//! Numbers and times as people read them.

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::item::{Unit, When};
use crate::sources::Trouble;

/// Shorter ways to write a currency that everybody knows
const SIGNS: [(&str, &str); 4] = [("USD", "$"), ("EUR", "€"), ("GBP", "£"), ("JPY", "¥")];

/// With commas between thousands
pub fn number(value: f64, decimals: usize) -> String {
    let text = format!("{:.decimals$}", value.abs());
    let (whole, rest) = match text.split_once('.') {
        Some((whole, rest)) => (whole, format!(".{rest}")),
        None => (&*text, String::new()),
    };
    let mut out = String::new();
    // Nothing is less than zero that is shown as zero.
    if value < 0.0 && text.contains(|c: char| matches!(c, '1'..='9')) {
        out.push('−');
    }
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out + &rest
}

fn with_plus(text: String) -> String {
    let is_more = !text.starts_with('−') && text.contains(|c: char| matches!(c, '1'..='9'));
    if is_more { format!("+{text}") } else { text }
}

pub fn percent(value: f64) -> String {
    with_plus(number(value, 2)) + "%"
}

/// Two decimals, or four digits that say something for what is worth less than one
fn decimals(value: f64) -> usize {
    let value = value.abs();
    if value >= 1.0 || value <= 0.0 {
        return 2;
    }
    let zeros = (-value.log10()).floor().clamp(0.0, 8.0) as usize;
    zeros + 4
}

/// Like “1.2 trillion”, with letters
pub fn large(value: f64) -> String {
    let units = [(1e12, "T"), (1e9, "B"), (1e6, "M")];
    match units.iter().find(|(size, _)| value.abs() >= *size) {
        Some((size, letter)) => format!("{}{letter}", number(value / size, 2)),
        None => number(value, 0),
    }
}

impl Unit {
    pub fn money(currency: &str) -> Self {
        Self {
            currency: currency.to_uppercase(),
            is_rate: false,
        }
    }

    fn decimals(&self, price: f64) -> usize {
        match self.is_rate {
            true if price >= 100.0 => 2,
            true if price >= 1.0 => 4,
            true => decimals(price).max(5),
            false => decimals(price),
        }
    }

    fn with(&self, text: &str) -> String {
        if self.is_rate || self.currency.is_empty() {
            return text.to_owned();
        }
        let sign = SIGNS.iter().find(|(code, _)| *code == self.currency);
        match sign {
            Some((_, sign)) => format!("{sign}{text}"),
            None => format!("{}\u{a0}{text}", self.currency),
        }
    }

    pub fn show(&self, price: f64) -> String {
        self.with(&number(price, self.decimals(price)))
    }

    pub fn show_large(&self, value: f64) -> String {
        self.with(&large(value))
    }

    /// How much a price has changed, with as many digits as the price has
    pub fn change(&self, change: f64, price: f64) -> String {
        with_plus(number(change, self.decimals(price)))
    }
}

fn format(at: i64, zone: &TimeZone, how: &str) -> String {
    let time = Timestamp::from_second(at).unwrap_or(Timestamp::UNIX_EPOCH);
    time.to_zoned(zone.clone()).strftime(how).to_string()
}

/// A day that is known by its start in UTC
pub fn day(at: i64) -> String {
    format(at, &TimeZone::UTC, "%a, %b %-d")
}

pub fn time(at: i64, now: i64, zone: &TimeZone) -> String {
    let date = |at| format(at, zone, "%Y-%m-%d");
    let how = match date(at) == date(now) {
        true => "%H:%M",
        false => "%b %-d, %H:%M",
    };
    format(at, zone, how)
}

/// What is below a chart or at the pointer. Those of whole days have no time.
pub fn moment(at: i64, days: i64, is_day: bool, zone: &TimeZone) -> String {
    let zone = if is_day { &TimeZone::UTC } else { zone };
    let how = match days {
        ..=1 => "%H:%M",
        2..=92 if is_day => "%b %-d",
        2..=92 => "%b %-d, %H:%M",
        _ => "%b %-d, %Y",
    };
    format(at, zone, how)
}

pub fn when(when: When, now: i64, zone: &TimeZone) -> String {
    match when {
        When::At(at) => format!("As of {}", time(at, now, zone)),
        When::Close(at) => format!("Closing price of {}", day(at)),
        When::Rate(at) => format!("Reference rate of {}", day(at)),
    }
}

/// What is wrong, for people. `label` is who was asked.
pub fn trouble(trouble: Trouble, label: &str) -> String {
    match trouble {
        Trouble::Offline => format!("{label} can’t be reached."),
        Trouble::Busy => format!("{label} is limiting requests at the moment."),
        Trouble::Limit => format!("You’ve reached the request limit of {label} for today."),
        Trouble::Key => format!("{label} didn’t accept your key."),
        Trouble::Refused => format!("{label} refused the request."),
        Trouble::Unknown => format!("{label} has no prices for this symbol."),
        Trouble::Broken => format!("{label} sent an answer that can’t be read."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(number(1234567.891, 2), "1,234,567.89");
        assert_eq!(number(-999.0, 0), "−999");
        assert_eq!(number(-0.001, 2), "0.00");
        assert_eq!(percent(1.594), "+1.59%");
        assert_eq!(percent(-1.594), "−1.59%");
        assert_eq!(percent(0.0), "0.00%");
        assert_eq!(large(1_234_000_000_000.0), "1.23T");
        assert_eq!(large(1_722_487.0), "1.72M");
        assert_eq!(large(9_876.0), "9,876");
    }

    #[test]
    fn prices() {
        let euros = Unit::money("eur");
        assert_eq!(euros.show(46278.0), "€46,278.00");
        assert_eq!(euros.show(0.1234567), "€0.1235");
        assert_eq!(euros.show(0.00001234567), "€0.00001235");
        assert_eq!(euros.change(-4.45, 284.0), "−4.45");
        assert_eq!(Unit::money("GBX").show(401.2), "GBX\u{a0}401.20");
        let rate = Unit {
            currency: "USD".into(),
            is_rate: true,
        };
        assert_eq!(rate.show(1.0695), "1.0695");
        assert_eq!(rate.show(173.21), "173.21");
        assert_eq!(rate.show(0.83718), "0.83718");
    }

    #[test]
    fn times() {
        // December 24, 2026, 14:00 UTC, a Thursday
        let at = 1_798_120_800;
        assert_eq!(day(at), "Thu, Dec 24");
        assert_eq!(time(at, at + 3600, &TimeZone::UTC), "14:00");
        assert_eq!(time(at, at + 86400, &TimeZone::UTC), "Dec 24, 14:00");
        assert_eq!(
            when(When::Close(at), at, &TimeZone::UTC),
            "Closing price of Thu, Dec 24"
        );
        assert_eq!(moment(at, 366, true, &TimeZone::UTC), "Dec 24, 2026");
    }
}
