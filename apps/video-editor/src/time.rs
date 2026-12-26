//! Moments and frame rates, without rounding.
//!
//! Times are whole numbers of a unit that all usual frame rates and sample rates fit into, so a frame begins
//! exactly where the one before it ends, however many there are.

use std::ops::{Add, Sub};

/// How many of the unit are a second. One frame at 24, 25, 30, 50, 60 or 120 per second is a whole number of
/// these, also at 1000/1001 of those, as is one sample at 44.1 or 48 kHz.
pub const SECOND: i64 = 705_600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Time(pub i64);

/// The nearest whole number. `b` is above zero.
fn divide(a: i128, b: i128) -> i64 {
    let nearest = (2 * a + b).div_euclid(2 * b);
    nearest.clamp(i64::MIN.into(), i64::MAX.into()) as i64
}

impl Time {
    pub const ZERO: Self = Self(0);

    pub fn from_seconds(seconds: f64) -> Self {
        // Numbers that are too large become the largest one.
        Self((seconds * SECOND as f64).round() as i64)
    }

    pub fn seconds(self) -> f64 {
        self.0 as f64 / SECOND as f64
    }

    /// `count` of what there are `rate` of in a second
    pub fn of(count: i64, rate: Rate) -> Self {
        let unit = i128::from(SECOND) * i128::from(rate.den);
        Self(divide(i128::from(count) * unit, rate.num.into()))
    }

    /// A decimal number of seconds, as `ffprobe` writes it
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (is_negative, digits) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
        let is_number = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
        if whole.is_empty() || whole.len() > 9 || !is_number(whole) || !is_number(part) {
            return None;
        }
        let part = &part[..part.len().min(9)];
        let scale = 10_i128.pow(part.len() as u32);
        let count = whole.parse::<i128>().ok()? * scale + part.parse::<i128>().unwrap_or(0);
        let time = divide(count * i128::from(SECOND), scale);
        Some(Self(if is_negative { -time } else { time }))
    }

    /// In seconds for `ffmpeg`, which reads millionths. It is never later than it should be, so that no frame
    /// is missed.
    pub fn decimal(self) -> String {
        let millionths = i128::from(self.0.max(0)) * 1_000_000 / i128::from(SECOND);
        format!("{}.{:06}", millionths / 1_000_000, millionths % 1_000_000)
    }

    /// For people: `1:02:03.45`
    pub fn show(self) -> String {
        let hundredths = divide(i128::from(self.0.max(0)) * 100, SECOND.into());
        let (seconds, part) = (hundredths / 100, hundredths % 100);
        format!("{}.{part:02}", clock(seconds))
    }

    /// The same without parts of seconds
    pub fn show_short(self) -> String {
        clock(divide(self.0.max(0).into(), SECOND.into()))
    }

    /// As long as this, if it plays at some percent of its speed
    pub fn at_speed(self, percent: i64) -> Self {
        Self(divide(i128::from(self.0) * 100, percent.max(1).into()))
    }

    /// How much of the original is played in this time then
    pub fn of_original(self, percent: i64) -> Self {
        Self(divide(i128::from(self.0) * i128::from(percent), 100))
    }
}

fn clock(seconds: i64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

impl Add for Time {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

impl Sub for Time {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }
}

/// How many of something there are in a second, such as 30000/1001 frames
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rate {
    pub num: i64,
    pub den: i64,
}

/// Rates that videos are made with. Files often say something close to one of them.
const USUAL: [Rate; 12] = [
    Rate::new(12, 1),
    Rate::new(15, 1),
    Rate::new(24_000, 1001),
    Rate::new(24, 1),
    Rate::new(25, 1),
    Rate::new(30_000, 1001),
    Rate::new(30, 1),
    Rate::new(48, 1),
    Rate::new(50, 1),
    Rate::new(60_000, 1001),
    Rate::new(60, 1),
    Rate::new(120, 1),
];

impl Rate {
    pub const fn new(num: i64, den: i64) -> Self {
        Self { num, den }
    }

    /// `30000/1001`, or `25`. Nothing if it isn't above zero, or if it makes no sense.
    pub fn parse(text: &str) -> Option<Self> {
        let (num, den) = text.trim().split_once('/').unwrap_or((text.trim(), "1"));
        let rate = Self::new(num.parse().ok()?, den.parse().ok()?);
        let is_fine = (1..=1 << 40).contains(&rate.num) && (1..=1 << 40).contains(&rate.den);
        is_fine.then_some(rate)
    }

    pub fn value(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// The one that was most likely meant
    pub fn usual(self) -> Self {
        let off = |r: &Rate| (self.value() / r.value() - 1.0).abs();
        let closest = USUAL.into_iter().min_by(|a, b| off(a).total_cmp(&off(b)));
        closest.filter(|r| off(r) < 0.01).unwrap_or(self)
    }

    /// How many have begun, at the closest beginning of one
    pub fn count(self, time: Time) -> i64 {
        let unit = i128::from(SECOND) * i128::from(self.den);
        divide(i128::from(time.0) * i128::from(self.num), unit)
    }

    pub fn length(self) -> Time {
        Time::of(1, self)
    }

    /// The closest moment at which one begins
    pub fn snap(self, time: Time) -> Time {
        Time::of(self.count(time), self)
    }

    /// For `ffmpeg`
    pub fn fraction(self) -> String {
        match self.den {
            1 => self.num.to_string(),
            den => format!("{}/{den}", self.num),
        }
    }

    /// For people: `29.97`
    pub fn show(self) -> String {
        let text = format!("{:.2}", self.value());
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_whole() {
        for rate in USUAL {
            let length = rate.length();
            assert_eq!(length.0 * rate.num, SECOND * rate.den, "{rate:?}");
            // No matter how many there are
            assert_eq!(Time::of(1_000_000, rate).0, length.0 * 1_000_000);
            assert_eq!(rate.count(Time::of(1_000_000, rate)), 1_000_000);
        }
        for samples in [8000, 22_050, 44_100, 48_000, 96_000] {
            assert_eq!(SECOND % samples, 0, "{samples}");
        }
        assert_eq!(SECOND % 90_000, 0);
    }

    #[test]
    fn reading_numbers() {
        assert_eq!(Time::parse("1.5"), Some(Time(SECOND * 3 / 2)));
        assert_eq!(Time::parse("-0.007000"), Some(Time(-SECOND * 7 / 1000)));
        assert_eq!(Time::parse("12"), Some(Time(SECOND * 12)));
        for text in ["", "N/A", "1e5", "-", ".5", "99999999999", "1.x", "--1"] {
            assert_eq!(Time::parse(text), None, "{text}");
        }
        assert_eq!(Rate::parse("30000/1001"), Some(Rate::new(30_000, 1001)));
        assert_eq!(Rate::parse("25"), Some(Rate::new(25, 1)));
        for text in ["0/0", "0/1", "-5/1", "x", "", "1/0"] {
            assert_eq!(Rate::parse(text), None, "{text}");
        }
    }

    #[test]
    fn writing_numbers() {
        // The third frame at 30 begins a bit later than what millionths can say.
        let time = Time::of(2, Rate::new(30, 1));
        assert_eq!(time.decimal(), "0.066666");
        assert_eq!(Time(SECOND * 3661).decimal(), "3661.000000");
        assert_eq!(Time(-5).decimal(), "0.000000");
        assert_eq!(time.show(), "0:00.07");
        assert_eq!(Time::from_seconds(3723.456).show(), "1:02:03.46");
        // It doesn't become 0:60.
        assert_eq!(Time::from_seconds(59.999).show(), "1:00.00");
        assert_eq!(Time::from_seconds(59.4).show_short(), "0:59");
        assert_eq!(Rate::new(30_000, 1001).show(), "29.97");
        assert_eq!(Rate::new(50, 1).show(), "50");
        assert_eq!(Rate::new(24_000, 1001).fraction(), "24000/1001");
    }

    #[test]
    fn what_a_file_meant() {
        assert_eq!(Rate::new(2997, 100).usual(), Rate::new(30_000, 1001));
        assert_eq!(Rate::new(179_821, 6000).usual(), Rate::new(30_000, 1001));
        assert_eq!(Rate::new(18, 1).usual(), Rate::new(18, 1));
        let odd = Rate::new(30, 1).snap(Time::from_seconds(1.01));
        assert_eq!(odd, Time(SECOND));
    }

    #[test]
    fn other_speeds() {
        let time = Time(SECOND * 3);
        assert_eq!(time.at_speed(200), Time(SECOND * 3 / 2));
        assert_eq!(time.at_speed(50), Time(SECOND * 6));
        assert_eq!(time.at_speed(200).of_original(200), time);
    }
}
