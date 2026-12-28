//! Dates and lengths, as people read them.

use byo_kit::formats;
use jiff::Timestamp;
use jiff::tz::TimeZone;

/// `45 min`, or `13 hr 7 min`
pub fn length(seconds: f64) -> String {
    let minutes = ((seconds / 60.0).round() as u64).max(1);
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} hr"),
        (hours, minutes) => format!("{hours} hr {minutes} min"),
    }
}

/// `Today`, `Yesterday`, `Dec 24`, or with the year if it is another one
pub fn day(at: i64, now: i64, zone: &TimeZone) -> String {
    let date = |at: i64| Timestamp::from_second(at).map(|t| t.to_zoned(zone.clone()).date());
    let (Ok(date), Ok(today)) = (date(at), date(now)) else {
        return String::new();
    };
    if date == today {
        return "Today".into();
    }
    if date.tomorrow().is_ok_and(|d| d == today) {
        return "Yesterday".into();
    }
    let usual = if date.year() == today.year() {
        "%-d %b"
    } else {
        "%-d %b %Y"
    };
    date.strftime(&formats::shown(usual)).to_string()
}

pub fn clock(seconds: f64) -> String {
    formats::clock(seconds.max(0.0) as u64)
}

/// `1×`, `1.25×`
pub fn speed(speed: f64) -> String {
    format!("{speed}×")
}

/// `320 MB`
pub fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1e6;
    if megabytes >= 1000.0 {
        format!("{:.1} GB", megabytes / 1000.0)
    } else {
        format!("{:.0} MB", megabytes.max(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_long() {
        let all = [20.0, 2700.0, 7200.0, 47204.0].map(length);
        assert_eq!(all, ["1 min", "45 min", "2 hr", "13 hr 7 min"]);
        assert_eq!((speed(1.0), speed(1.25)), ("1×".into(), "1.25×".into()));
        assert_eq!(
            (size(320_400_000), size(1_300_000_000)),
            ("320 MB".into(), "1.3 GB".into())
        );
    }

    #[test]
    fn when() {
        let now = 1_798_120_800;
        let day = |ago: i64| day(now - ago * 86400, now, &TimeZone::UTC);
        assert_eq!((day(0), day(1)), ("Today".into(), "Yesterday".into()));
        assert_eq!(day(4), "20 Dec");
        assert_eq!(day(365), "24 Dec 2025");
    }
}
