//! Numbers and times as people read them.

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::item::{Unit, When};
use crate::sources::Trouble;
use byo_kit::{formats, tr};

/// With separators between thousands
pub fn number(value: f64, decimals: usize) -> String {
    signed(value, decimals, formats::fixed(value.abs(), decimals))
}

/// The same text with a minus, if it is less than zero. Nothing is that is shown as zero.
fn signed(value: f64, decimals: usize, text: String) -> String {
    let is_less = value < 0.0 && !is_zero(value, decimals);
    if is_less { format!("−{text}") } else { text }
}

fn is_zero(value: f64, decimals: usize) -> bool {
    !format!("{:.decimals$}", value.abs()).contains(|c: char| matches!(c, '1'..='9'))
}

fn with_plus(value: f64, decimals: usize, text: String) -> String {
    let is_more = value > 0.0 && !is_zero(value, decimals);
    if is_more { format!("+{text}") } else { text }
}

pub fn percent(value: f64) -> String {
    let text = formats::exact_percent(value.abs() / 100.0, 2);
    with_plus(value, 2, signed(value, 2, text))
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

/// What large numbers are counted in, as CLDR has it
type Steps = [(f64, &'static str); 3];
const OWN_STEPS: [(&str, Steps); 5] = [
    ("zh-Hans", [(1e12, "万亿"), (1e8, "亿"), (1e4, "万")]),
    ("zh", [(1e12, "兆"), (1e8, "億"), (1e4, "萬")]),
    ("ja", [(1e12, "兆"), (1e8, "億"), (1e4, "万")]),
    ("ko", [(1e12, "조"), (1e8, "억"), (1e4, "만")]),
    ("hi", [(1e11, " ख॰"), (1e7, " क॰"), (1e5, " लाख")]),
];

/// Like “1.2 trillion”, with letters
pub fn large(value: f64) -> String {
    let short = |size: f64| number(value / size, 2);
    // Some languages count in other steps, such as ten thousands.
    let code = byo_kit::localized::code();
    let own = OWN_STEPS
        .iter()
        .find(|(language, _)| code.starts_with(language));
    if let Some((_, steps)) = own {
        let step = steps.iter().find(|(size, _)| value.abs() >= *size);
        return step.map_or_else(
            || number(value, 0),
            |(size, unit)| format!("{}{unit}", short(*size)),
        );
    }
    match value.abs() {
        // Translators: Trillions (a million millions), as short as possible
        v if v >= 1e12 => tr!("{number}T", number = short(1e12)),
        // Translators: Billions (a thousand millions), as short as possible
        v if v >= 1e9 => tr!("{number}B", number = short(1e9)),
        // Translators: Millions, as short as possible
        v if v >= 1e6 => tr!("{number}M", number = short(1e6)),
        _ => number(value, 0),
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

    pub fn show(&self, price: f64) -> String {
        let decimals = self.decimals(price);
        if self.is_rate || self.currency.is_empty() {
            return number(price, decimals);
        }
        let text = formats::exact_money(price.abs(), &self.currency, decimals);
        signed(price, decimals, text)
    }

    pub fn show_large(&self, value: f64) -> String {
        if self.is_rate || self.currency.is_empty() {
            return large(value);
        }
        // Where the sign is depends on the language.
        let sample = formats::exact_money(1.0, &self.currency, 0);
        sample.replacen(&formats::fixed(1.0, 0), &large(value), 1)
    }

    /// How much a price has changed, with as many digits as the price has
    pub fn change(&self, change: f64, price: f64) -> String {
        {
            let decimals = self.decimals(price);
            with_plus(change, decimals, number(change, decimals))
        }
    }
}

fn format(at: i64, zone: &TimeZone, how: &str) -> String {
    let time = Timestamp::from_second(at).unwrap_or(Timestamp::UNIX_EPOCH);
    formats::time(&time.to_zoned(zone.clone()), how)
}

/// A day that is known by its start in UTC
pub fn day(at: i64) -> String {
    format(at, &TimeZone::UTC, "%a, %-d %b")
}

pub fn time(at: i64, now: i64, zone: &TimeZone) -> String {
    let date = |at| {
        Timestamp::from_second(at)
            .map(|t| zone.to_datetime(t).date())
            .ok()
    };
    let how = match date(at) == date(now) {
        true => "%H:%M",
        false => "%-d %b, %H:%M",
    };
    format(at, zone, how)
}

/// What is below a chart or at the pointer. Those of whole days have no time.
pub fn moment(at: i64, days: i64, is_day: bool, zone: &TimeZone) -> String {
    let zone = if is_day { &TimeZone::UTC } else { zone };
    let how = match days {
        ..=1 => "%H:%M",
        2..=92 if is_day => "%-d %b",
        2..=92 => "%-d %b, %H:%M",
        _ => "%-d %b %Y",
    };
    format(at, zone, how)
}

pub fn when(when: When, now: i64, zone: &TimeZone) -> String {
    match when {
        When::At(at) => tr!("As of {time}", time = time(at, now, zone)),
        When::Close(at) => tr!("Closing price of {day}", day = day(at)),
        When::Rate(at) => tr!("Reference rate of {day}", day = day(at)),
    }
}

/// What is wrong, for people. `label` is who was asked.
pub fn trouble(trouble: Trouble, label: &str) -> String {
    match trouble {
        Trouble::Offline => tr!("{label} can’t be reached.", label),
        Trouble::Busy => tr!("{label} is limiting requests at the moment.", label),
        Trouble::Limit => tr!(
            "You’ve reached the request limit of {label} for today.",
            label
        ),
        Trouble::Key => tr!("{label} didn’t accept your key.", label),
        Trouble::Refused => tr!("{label} refused the request.", label),
        Trouble::Unknown => tr!("{label} has no prices for this symbol.", label),
        Trouble::Broken => tr!("{label} sent an answer that can’t be read.", label),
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
        assert_eq!(day(at), "Thu, 24 Dec");
        assert_eq!(time(at, at + 3600, &TimeZone::UTC), "14:00");
        assert_eq!(time(at, at + 86400, &TimeZone::UTC), "24 Dec, 14:00");
        assert_eq!(
            when(When::Close(at), at, &TimeZone::UTC),
            "Closing price of Thu, 24 Dec"
        );
        assert_eq!(moment(at, 366, true, &TimeZone::UTC), "24 Dec 2026");
    }
}
