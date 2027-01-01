//! Dates and numbers, as people say them.

use byo_kit::{tr, trn};
use std::time::SystemTime;

use jiff::{Timestamp, Zoned};

/// When something was changed, on the clock here
fn here(time: SystemTime, now: &Zoned) -> Option<Zoned> {
    let time = Timestamp::try_from(time).ok()?;
    Some(time.to_zoned(now.time_zone().clone()))
}

/// As short as possible, for lists
pub fn short(time: SystemTime, now: &Zoned) -> String {
    let Some(then) = here(time, now) else {
        return String::new();
    };
    let days = byo_kit::dates::days_between(then.date(), now.date());
    match days {
        0 => byo_kit::formats::time(&then, "%H:%M"),
        1 => tr!("Yesterday").to_owned(),
        2..=6 => byo_kit::formats::time(&then, "%A"),
        _ if then.year() == now.year() => byo_kit::formats::time(&then, "%-d %b"),
        _ => byo_kit::formats::time(&then, "%-d %b %Y"),
    }
}

pub fn long(time: SystemTime, now: &Zoned) -> String {
    let then = here(time, now);
    then.map_or(String::new(), |t| {
        byo_kit::formats::time(&t, "%-d %B %Y at %H:%M")
    })
}

pub fn count(count: usize) -> String {
    match count {
        0 => tr!("No notes").to_owned(),
        n => trn!("{count} note", "{count} notes", n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let now: Zoned = "2026-12-24T10:20:00+00:00[UTC]".parse().unwrap();
        let time = |text: &str| -> SystemTime {
            let time: Timestamp = text.parse().unwrap();
            time.into()
        };
        for (then, shown) in [
            ("2026-12-24T09:05:00Z", "09:05"),
            ("2026-12-23T23:59:00Z", "Yesterday"),
            ("2026-12-20T12:00:00Z", "Sunday"),
            ("2026-12-17T12:00:00Z", "17 Dec"),
            ("2025-12-24T12:00:00Z", "24 Dec 2025"),
            // Another computer's clock is wrong.
            ("2027-01-01T12:00:00Z", "1 Jan 2027"),
        ] {
            assert_eq!(short(time(then), &now), shown);
        }
        let then = time("2026-12-03T09:05:00Z");
        assert_eq!(long(then, &now), "3 December 2026 at 09:05");
        assert_eq!(
            [count(0), count(1), count(12)],
            ["No notes", "1 note", "12 notes"]
        );
    }
}
