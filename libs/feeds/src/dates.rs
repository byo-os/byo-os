//! Times in feeds, which are written in many ways

use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::{Offset, TimeZone};

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// `Mon, 28 Dec 2026 10:00:00 +0100`, `2026-12-28T10:00:00Z`, and what is nearly that. Without a zone, it is UTC.
pub fn parse(text: &str) -> Option<Timestamp> {
    let text = text.trim();
    if text.len() > 100 || !text.is_ascii() {
        return None;
    }
    let time = match text.get(..5)?.as_bytes() {
        [a, b, c, d, b'-'] if [a, b, c, d].iter().all(|c| c.is_ascii_digit()) => of_numbers(text),
        _ => of_words(text),
    }?;
    // Nobody had feeds before that, and wrong clocks would keep an item at the top for ever.
    (time.as_second() > 0).then_some(time)
}

/// `2026-12-28`, with a time or not
fn of_numbers(text: &str) -> Option<Timestamp> {
    let split = text.find(['T', 't', ' ']);
    let (date, time) = text.split_at(split.unwrap_or(text.len()));
    let mut parts = date.split('-').map(|p| p.parse::<i16>().ok());
    let (year, month, day) = (
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(1),
    );
    let date = Date::new(year, month.try_into().ok()?, day.try_into().ok()?).ok()?;
    let time = time.trim_start_matches(['T', 't', ' ']);
    let end = time.find(|c: char| !c.is_ascii_digit() && c != ':' && c != '.');
    let (time, zone) = time.split_at(end.unwrap_or(time.len()));
    at(date, time, zone)
}

/// `28 Dec 2026 10:00:00 GMT`, with the day of the week or not, in some order
fn of_words(text: &str) -> Option<Timestamp> {
    let (mut day, mut month, mut year) = (None, None, None);
    let mut time = "";
    let mut zone = String::new();
    for word in text.split(|c: char| c.is_whitespace() || c == ',') {
        let lower = word.to_ascii_lowercase();
        if word.contains(':') && time.is_empty() {
            // The zone can be right after it.
            let end = word.find(|c: char| !c.is_ascii_digit() && c != ':' && c != '.');
            let (first, rest) = word.split_at(end.unwrap_or(word.len()));
            time = first;
            zone += rest;
        } else if let (Some(at), None) = (
            lower
                .get(..3)
                .and_then(|w| MONTHS.iter().position(|m| *m == w)),
            month,
        ) {
            month = i8::try_from(at + 1).ok();
        } else if let Some(number) = lower
            .trim_end_matches(['s', 't', 'n', 'd', 'r', 'h', '.'])
            .parse::<i16>()
            .ok()
            .filter(|_| !word.starts_with(['+', '-']))
        {
            match day {
                None if number <= 31 => day = i8::try_from(number).ok(),
                _ if year.is_none() => year = Some(number),
                _ => {}
            }
        } else if !time.is_empty() {
            zone += word;
        }
    }
    let year = match year? {
        y @ 0..=69 => y + 2000,
        y @ 70..=99 => y + 1900,
        y => y,
    };
    at(Date::new(year, month?, day?).ok()?, time, &zone)
}

fn at(date: Date, time: &str, zone: &str) -> Option<Timestamp> {
    let mut parts = time.split([':', '.']);
    let mut next = |most: i8| {
        parts
            .next()
            .and_then(|p| p.parse::<i8>().ok())
            .unwrap_or(0)
            .min(most)
    };
    let (hour, minute, second) = (next(24), next(59), next(59));
    let zone = zone.trim();
    let half = zone.get(..2).map(str::to_ascii_uppercase);
    let (hour, zone) = match half.as_deref() {
        Some("PM") => (hour % 12 + 12, &zone[2..]),
        Some("AM") => (hour % 12, &zone[2..]),
        _ => (hour, zone),
    };
    let (date, hour) = match hour {
        24.. => (date.tomorrow().ok()?, 0),
        _ => (date, hour),
    };
    let when: DateTime = date.at(hour, minute, second, 0);
    let offset = Offset::from_seconds(seconds_of(zone)).ok()?;
    when.to_zoned(TimeZone::fixed(offset))
        .ok()
        .map(|z| z.timestamp())
}

/// How far a zone is from UTC. Unknown ones are UTC.
fn seconds_of(zone: &str) -> i32 {
    let hours = match zone.to_ascii_uppercase().as_str() {
        "EST" => -5,
        "EDT" => -4,
        "CST" => -6,
        "CDT" => -5,
        "MST" => -7,
        "MDT" => -6,
        "PST" => -8,
        "PDT" => -7,
        "BST" | "CET" => 1,
        "CEST" => 2,
        "JST" => 9,
        _ => 0,
    };
    let sign = zone.find(['+', '-']);
    let Some(at) = sign else {
        return hours * 3600;
    };
    let digits: String = zone[at + 1..]
        .chars()
        .filter(char::is_ascii_digit)
        .take(4)
        .collect();
    let number: i32 = digits.parse().unwrap_or(0);
    let (h, m) = if digits.len() <= 2 {
        (number, 0)
    } else {
        (number / 100, number % 100)
    };
    let seconds = h.min(14) * 3600 + m.min(59) * 60;
    if zone[at..].starts_with('-') {
        -seconds
    } else {
        seconds
    }
}

/// `1:02:03`, `62:03`, `3723` or `PT1H2M3S`, in seconds
pub fn duration(text: &str) -> Option<u32> {
    let text = text.trim();
    if let Some(parts) = text.strip_prefix("PT") {
        let mut sum = 0.0;
        let mut rest = parts;
        while let Some(at) = rest.find(|c: char| c.is_ascii_alphabetic()) {
            let number: f64 = rest[..at].parse().ok()?;
            sum += number
                * match rest.as_bytes()[at] {
                    b'H' => 3600.0,
                    b'M' => 60.0,
                    _ => 1.0,
                };
            rest = &rest[at + 1..];
        }
        return whole(sum);
    }
    let mut sum = 0.0;
    for part in text.split(':') {
        let number: f64 = part.trim().parse().ok()?;
        sum = sum * 60.0 + number;
    }
    whole(sum)
}

fn whole(seconds: f64) -> Option<u32> {
    let is_fine = seconds.is_finite() && seconds >= 1.0 && seconds < 1e8;
    is_fine.then_some(seconds as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        let is = |text: &str, time: &str| {
            let time: Timestamp = time.parse().unwrap();
            assert_eq!(parse(text), Some(time), "{text}");
        };
        is("Mon, 28 Dec 2026 10:00:00 +0100", "2026-12-28T09:00:00Z");
        is("Mon, 28 Dec 2026 10:00:00 GMT", "2026-12-28T10:00:00Z");
        is("28 December 2026 10:00 EST", "2026-12-28T15:00:00Z");
        is("Montag, 28 Dec 26 10:00:00 -0230", "2026-12-28T12:30:00Z");
        is("Dec 28, 2026 1:05 PM", "2026-12-28T13:05:00Z");
        is("Mon Dec 28 10:00:00 UTC 2026", "2026-12-28T10:00:00Z");
        is("2026-12-28T10:00:00.123+01:00", "2026-12-28T09:00:00Z");
        is("2026-12-28 10:00:00", "2026-12-28T10:00:00Z");
        is("28 Dec 2026 10:00:00 PST", "2026-12-28T18:00:00Z");
        is("2026-12-28", "2026-12-28T00:00:00Z");
        is("2026-12-28T10:00Z", "2026-12-28T10:00:00Z");
        for wrong in [
            "",
            "yesterday",
            "2026-13-40",
            "32 Foo 2026",
            "0000-00-00",
            "0001-01-01T00:00:00Z",
            "Dec",
        ] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn durations() {
        assert_eq!(duration("1:02:03"), Some(3723));
        assert_eq!(duration("62:03"), Some(3723));
        assert_eq!(duration(" 3723.5 "), Some(3723));
        assert_eq!(duration("PT1H2M3S"), Some(3723));
        for wrong in ["", "0", "abc", "1:x", "-5", "NaN", "inf"] {
            assert_eq!(duration(wrong), None, "{wrong}");
        }
    }
}
