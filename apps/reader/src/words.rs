//! Dates and shares, as people read them.

use std::ops::Range;

use byo_kit::formats;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

pub fn date(at: i64, zone: &TimeZone) -> Option<Date> {
    let time = Timestamp::from_second(at).ok()?;
    Some(time.to_zoned(zone.clone()).date())
}

/// From the first second of the day to that of the next one
pub fn today(now: i64, zone: &TimeZone) -> Range<i64> {
    let start = |day: Date| Some(day.to_zoned(zone.clone()).ok()?.timestamp().as_second());
    let of = |day: Date| Some(start(day)?..start(day.tomorrow().ok()?)?);
    date(now, zone).and_then(of).unwrap_or(0..0)
}

/// `14:05`, `Yesterday`, `20 Dec`, or with the year if it is another one
pub fn when(at: i64, now: i64, zone: &TimeZone) -> String {
    let (Some(day), Some(today)) = (date(at, zone), date(now, zone)) else {
        return String::new();
    };
    if day == today {
        return show(at, "%H:%M", zone);
    }
    if day.tomorrow().is_ok_and(|d| d == today) {
        return "Yesterday".into();
    }
    let usual = if day.year() == today.year() {
        "%-d %b"
    } else {
        "%-d %b %Y"
    };
    show(at, usual, zone)
}

/// `20 December 2026 at 14:05`
pub fn moment(at: i64, zone: &TimeZone) -> String {
    show(at, "%-d %B %Y at %H:%M", zone)
}

fn show(at: i64, usual: &str, zone: &TimeZone) -> String {
    let time = Timestamp::from_second(at).map(|t| t.to_zoned(zone.clone()));
    time.map_or(String::new(), |t| {
        t.strftime(&formats::shown(usual)).to_string()
    })
}

/// `24%`, from 0 to 1. Only what is over is 100%.
pub fn share(share: f64) -> String {
    let percent = (share * 100.0).clamp(0.0, 100.0);
    format!(
        "{}%",
        if percent > 99.0 && share < 0.999 {
            99.0
        } else {
            percent.round()
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_shares() {
        // December 24, 2026, 14:00 UTC
        let now = 1_798_120_800;
        let when = |ago: i64| when(now - ago, now, &TimeZone::UTC);
        assert_eq!(
            (when(60).as_str(), when(86400).as_str()),
            ("13:59", "Yesterday")
        );
        assert_eq!(
            (when(4 * 86400).as_str(), when(365 * 86400).as_str()),
            ("20 Dec", "24 Dec 2025")
        );
        assert_eq!(today(now, &TimeZone::UTC), now - 14 * 3600..now + 10 * 3600);
        assert_eq!(
            [0.0, 0.244, 0.996, 1.0].map(share),
            ["0%", "24%", "99%", "100%"]
        );
    }
}
