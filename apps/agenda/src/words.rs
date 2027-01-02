//! Dates, times and rules as people write them.

use byo::Prop;
use byo_kit::props::get;
use byo_kit::{plain, tr_later};
use jiff::civil::{Date, DateTime, Time};

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// Such as `24 Dec 2026`, `December 24`, `24.12.`, `2026-12-24` or `tomorrow`. Without a year, it is
/// that of `near`.
pub fn date(text: &str, near: Date) -> Option<Date> {
    if let Some(date) = byo_kit::dates::read_day(text, near, jiff::Zoned::now().date()) {
        return Some(date);
    }
    let text = text.trim().to_lowercase();
    match text.as_str() {
        "today" => return Some(jiff::Zoned::now().date()),
        "tomorrow" => return jiff::Zoned::now().date().tomorrow().ok(),
        _ => {}
    }
    if let Ok(date) = text.parse() {
        return Some(date);
    }
    let words = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    let words: Vec<_> = words.collect();
    let month = |w: &str| {
        let start = w.get(..3)?;
        MONTHS.iter().position(|m| *m == start).map(|m| m as i8 + 1)
    };
    let digits = |w: &&&str| w.starts_with(|c: char| c.is_ascii_digit());
    let numbers: Vec<i16> = words
        .iter()
        .filter(digits)
        .filter_map(|w| w.trim_end_matches(char::is_alphabetic).parse().ok())
        .collect();
    let named = words.iter().find_map(|w| month(w));
    let (day, month, year) = match (named, &numbers[..]) {
        (Some(month), [day]) => (*day, month, near.year()),
        (Some(month), [day, year]) => (*day, month, *year),
        (None, [day]) => (*day, near.month(), near.year()),
        // As in most of the world, but whatever can only be a month is one.
        (None, [a, b, rest @ ..]) => {
            let (day, month) = if *b > 12 || text.contains('/') {
                (b, a)
            } else {
                (a, b)
            };
            let year = rest.first().copied().unwrap_or(near.year());
            (*day, i8::try_from(*month).ok()?, year)
        }
        _ => return None,
    };
    let year = if (0..100).contains(&year) {
        year + 2000
    } else {
        year
    };
    Date::new(year, month, i8::try_from(day).ok()?).ok()
}

/// Such as `18:00`, `9`, `6pm`, `6.30 pm` or `1830`
pub fn time(text: &str) -> Option<Time> {
    let text = text.trim().to_lowercase().replace(' ', "");
    let half = ["am", "pm", "a", "p"].iter().find(|h| text.ends_with(**h));
    let digits = text.trim_end_matches(|c: char| c.is_alphabetic());
    let (hour, minute) = match digits.split_once([':', '.', 'h']) {
        Some((hour, minute)) => (hour, minute),
        None if digits.len() >= 3 => digits.split_at_checked(digits.len() - 2)?,
        None => (digits, "0"),
    };
    let hour: i8 = hour.parse().ok()?;
    let hour = match half.map(|h| h.starts_with('p')) {
        Some(true) if hour < 12 => hour + 12,
        Some(false) if hour == 12 => 0,
        _ => hour,
    };
    let minute = if minute.is_empty() {
        0
    } else {
        minute.parse().ok()?
    };
    Time::new(hour, minute, 0, 0).ok()
}

pub fn show_date(date: Date) -> String {
    byo_kit::formats::time(date, "%-d %b %Y")
}

/// When something is, for others. The end of what takes whole days is the day after.
pub fn span(start: DateTime, end: DateTime, is_all_day: bool) -> String {
    let day = |date: Date| byo_kit::formats::time(date, "%A, %-d %B %Y");
    let time = |at: DateTime| byo_kit::formats::time(at, "%H:%M");
    let last = match is_all_day {
        true => end.date().yesterday().unwrap_or(end.date()),
        false => end.date(),
    };
    let (first_day, last_day) = (day(start.date()), day(last));
    match (is_all_day, last > start.date()) {
        (true, false) => first_day,
        (true, true) => format!("{first_day} – {last_day}"),
        (false, false) => format!("{first_day}, {} – {}", time(start), time(end)),
        (false, true) => format!("{first_day}, {} – {last_day}, {}", time(start), time(end)),
    }
}

/// How often something can be, in the menu
pub const RULES: [(&str, &str); 7] = [
    ("", tr_later!("Never")),
    ("FREQ=DAILY", tr_later!("Every day")),
    (
        "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
        tr_later!("Every weekday"),
    ),
    ("FREQ=WEEKLY", tr_later!("Every week")),
    ("FREQ=WEEKLY;INTERVAL=2", tr_later!("Every 2 weeks")),
    ("FREQ=MONTHLY", tr_later!("Every month")),
    ("FREQ=YEARLY", tr_later!("Every year")),
];

/// How often it is, and until when
pub fn split_rule(rule: &str, day: Date) -> (String, String) {
    let own_day = day.strftime("%a").to_string().to_uppercase();
    // These say what is clear without them.
    let is_clear = |p: &str| {
        p == "INTERVAL=1"
            || p.starts_with("WKST=")
            || p == format!("BYDAY={}", &own_day[..2])
            || p == format!("BYMONTHDAY={}", day.day())
            || p == format!("BYMONTH={}", day.month())
    };
    let is_yearly = rule.contains("FREQ=YEARLY");
    let mut every = Vec::new();
    let mut end = String::new();
    for part in rule.split(';').filter(|p| !p.is_empty()) {
        match part.split_once('=') {
            Some(("UNTIL", until)) => {
                let date = until
                    .get(..8)
                    .and_then(|d| Date::strptime("%Y%m%d", d).ok());
                end = date.map(show_date).unwrap_or_default();
            }
            Some(("COUNT", count)) => {
                end = count.parse().map(byo_kit::dates::times).unwrap_or_default()
            }
            Some(("BYMONTH", _)) if !is_yearly => every.push(part),
            _ if is_clear(part) => {}
            _ => every.push(part),
        }
    }
    (every.join(";"), end)
}

/// The rule with an end that someone has written: a day, or how many times
pub fn with_end(every: &str, end: &str, near: Date) -> Option<String> {
    let end = end.trim();
    if every.is_empty() || end.is_empty() {
        return Some(every.to_owned());
    }
    if let Some(count) = byo_kit::dates::read_times(end) {
        return Some(format!("{every};COUNT={count}"));
    }
    let day = date(
        end.trim_start_matches(|c: char| c.is_alphabetic() || c == ' '),
        near,
    )
    .or_else(|| date(end, near))?;
    // The end of that day, wherever one is
    let end = day.at(23, 59, 59, 0);
    let end = end.to_zoned(jiff::tz::TimeZone::system()).ok()?;
    let end = end.with_time_zone(jiff::tz::TimeZone::UTC);
    Some(format!("{every};UNTIL={}", end.strftime("%Y%m%dT%H%M%SZ")))
}

/// The text for a place that someone has chosen on a map: its name and address, or else the coordinates
pub fn place(props: &[Prop]) -> String {
    let of = |name| get(props, name).unwrap_or_default();
    let parts = [of("name"), of("address")].map(|t| plain::line(t, 300));
    let parts: Vec<&str> = parts
        .iter()
        .map(|p| &**p)
        .filter(|p| !p.is_empty())
        .collect();
    match parts.is_empty() {
        true => format!("{}, {}", of("latitude"), of("longitude")),
        false => parts.join(", "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let near: Date = "2026-12-01".parse().unwrap();
        for text in [
            "24 Dec 2026",
            "Thu 24 Dec 2026",
            "December 24th",
            "24.12.",
            "24.12.26",
            "12/24/2026",
            "24",
            "2026-12-24",
        ] {
            assert_eq!(
                date(text, near).map(|d| d.to_string()).as_deref(),
                Some("2026-12-24"),
                "{text}"
            );
        }
        assert_eq!(date("31 Feb", near), None);
        assert_eq!(date("soon", near), None);
    }

    #[test]
    fn times() {
        for (text, expected) in [
            ("18:00", "18:00"),
            ("6pm", "18:00"),
            ("6.30 pm", "18:30"),
            ("1830", "18:30"),
            ("9", "09:00"),
            ("12am", "00:00"),
            ("12 pm", "12:00"),
        ] {
            let found = time(text).map(|t| t.strftime("%H:%M").to_string());
            assert_eq!(found.as_deref(), Some(expected), "{text}");
        }
        assert!(time("25:00").is_none() && time("").is_none());
    }

    #[test]
    fn spans() {
        let at = |text: &str| text.parse::<DateTime>().unwrap();
        let (from, to) = (at("2026-12-24T18:00"), at("2026-12-24T21:00"));
        let when = "Thursday, 24 December 2026, 18:00 – 21:00";
        assert_eq!(span(from, to, false), when);
        let (from, to) = (at("2026-12-24T00:00"), at("2026-12-25T00:00"));
        assert_eq!(span(from, to, true), "Thursday, 24 December 2026");
        let to = at("2026-12-26T00:00");
        let when = "Thursday, 24 December 2026 – Friday, 25 December 2026";
        assert_eq!(span(from, to, true), when);
    }

    #[test]
    fn rules() {
        let day: Date = "2026-12-24".parse().unwrap();
        let split = |rule| split_rule(rule, day);
        assert_eq!(
            split("FREQ=WEEKLY;BYDAY=TH;COUNT=3"),
            ("FREQ=WEEKLY".into(), "3 times".into())
        );
        assert_eq!(
            split("FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=24;UNTIL=20301224"),
            ("FREQ=YEARLY".into(), "24 Dec 2030".into())
        );
        assert_eq!(split("FREQ=MONTHLY;BYDAY=2TU").0, "FREQ=MONTHLY;BYDAY=2TU");
        assert_eq!(
            with_end("FREQ=DAILY", "5 times", day).as_deref(),
            Some("FREQ=DAILY;COUNT=5")
        );
        assert!(
            with_end("FREQ=DAILY", "Thu 31 Dec 2026", day)
                .unwrap()
                .contains(";UNTIL=")
        );
        assert_eq!(with_end("FREQ=DAILY", "maybe", day), None);
        assert_eq!(with_end("", "5 times", day).as_deref(), Some(""));
    }
}
