//! Dates, rules and so on, as people say them.

use byo_kit::dates::days_between;
use jiff::civil::{Date, DateTime};

/// How often something can be, in the menu
pub const RULES: [(&str, &str); 7] = [
    ("", "Never"),
    ("FREQ=DAILY", "Every day"),
    ("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", "Every weekday"),
    ("FREQ=WEEKLY", "Every week"),
    ("FREQ=WEEKLY;INTERVAL=2", "Every 2 weeks"),
    ("FREQ=MONTHLY", "Every month"),
    ("FREQ=YEARLY", "Every year"),
];

/// When there is a notification, in minutes before it is due. `is_all_day` counts from midnight.
pub fn alarms(is_all_day: bool) -> &'static [(&'static str, &'static str)] {
    match is_all_day {
        true => &[
            ("", "Never"),
            ("-540", "On the day at 9:00"),
            ("-1080", "On the day at 18:00"),
            ("900", "1 day before at 9:00"),
            ("9540", "1 week before at 9:00"),
        ],
        false => &[
            ("", "Never"),
            ("0", "When due"),
            ("5", "5 minutes before"),
            ("15", "15 minutes before"),
            ("30", "30 minutes before"),
            ("60", "1 hour before"),
            ("1440", "1 day before"),
        ],
    }
}

pub const PRIORITIES: [(&str, &str, &str); 4] = [
    ("none", "None", ""),
    ("low", "Low", "!"),
    ("medium", "Medium", "!!"),
    ("high", "High", "!!!"),
];

/// Such as `!!`
pub fn marks(priority: &str) -> &'static str {
    let found = PRIORITIES.iter().find(|p| p.0 == priority);
    found.map_or("", |p| p.2)
}

/// `2026-12-24` or `2026-12-24T18:00`
pub fn write_time(time: DateTime, is_all_day: bool) -> String {
    let format = if is_all_day {
        "%Y-%m-%d"
    } else {
        "%Y-%m-%dT%H:%M"
    };
    time.strftime(format).to_string()
}

pub fn day(day: Date, today: Date) -> String {
    match days_between(today, day) {
        -1 => "Yesterday".to_owned(),
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        2..=6 => day.strftime("%A").to_string(),
        _ if day.year() == today.year() => day
            .strftime(&byo_kit::formats::shown("%a, %-d %b"))
            .to_string(),
        _ => day
            .strftime(&byo_kit::formats::shown("%-d %b %Y"))
            .to_string(),
    }
}

pub fn due((due, is_all_day): (DateTime, bool), today: Date) -> String {
    let day = day(due.date(), today);
    match is_all_day {
        true => day,
        false => format!(
            "{day} at {}",
            due.strftime(&byo_kit::formats::shown("%H:%M"))
        ),
    }
}

/// For a field, which has space for all of it
pub fn long_day(day: Date) -> String {
    day.strftime(&byo_kit::formats::shown("%-d %b %Y"))
        .to_string()
}

/// How often something is, without when it ends
pub fn rule(rule: &str) -> String {
    let mut frequency = "";
    let mut interval = 1_u32;
    let mut days = Vec::new();
    let mut month_day = None;
    for part in rule.split(';') {
        match part.split_once('=') {
            Some(("FREQ", value)) => frequency = value,
            Some(("INTERVAL", value)) => interval = value.parse().unwrap_or(1),
            Some(("BYDAY", value)) => days = value.split(',').collect(),
            Some(("BYMONTHDAY", value)) => month_day = value.parse::<i32>().ok(),
            Some(("UNTIL" | "COUNT" | "WKST" | "BYMONTH", _)) | None => {}
            // Whatever it is, it isn't as simple as what is below.
            Some(_) => return "Repeats".to_owned(),
        }
    }
    let unit = match frequency {
        "DAILY" => "day",
        "WEEKLY" => "week",
        "MONTHLY" => "month",
        "YEARLY" => "year",
        _ => return "Repeats".to_owned(),
    };
    let every = match interval {
        0 | 1 => format!("Every {unit}"),
        2 => format!("Every 2 {unit}s"),
        n => format!("Every {n} {unit}s"),
    };
    let name = |day: &&str| match *day {
        "MO" => Some("Mon"),
        "TU" => Some("Tue"),
        "WE" => Some("Wed"),
        "TH" => Some("Thu"),
        "FR" => Some("Fri"),
        "SA" => Some("Sat"),
        "SU" => Some("Sun"),
        _ => None,
    };
    let names: Option<Vec<_>> = days.iter().map(name).collect();
    match (names, month_day) {
        (None, _) => "Repeats".to_owned(),
        (Some(names), None) if names.is_empty() => every,
        (Some(names), _) if !names.is_empty() => match (&days[..], interval) {
            (["MO", "TU", "WE", "TH", "FR"], 1) => "Every weekday".to_owned(),
            (_, 1) if unit == "week" => format!("Every {}", names.join(", ")),
            _ => format!("{every} on {}", names.join(", ")),
        },
        (_, Some(-1)) => format!("{every} on the last day"),
        (_, Some(day)) => format!("{every} on day {day}"),
        _ => every,
    }
}

/// How often it is, and until when, as people can write it
pub fn split_rule(rule: &str) -> (String, String) {
    let mut every = Vec::new();
    let mut end = String::new();
    for part in rule.split(';').filter(|p| !p.is_empty()) {
        match part.split_once('=') {
            Some(("UNTIL", until)) => {
                let date = until.get(..8);
                let date = date.and_then(|d| Date::strptime("%Y%m%d", d).ok());
                end = date.map(long_day).unwrap_or_default();
            }
            Some(("COUNT", count)) => end = format!("{count} times"),
            _ => every.push(part),
        }
    }
    (every.join(";"), end)
}

/// The rule with an end that someone has written: a day, or how many times
pub fn with_end(every: &str, end: &str, now: DateTime) -> Option<String> {
    let end = end.trim();
    if every.is_empty() || end.is_empty() {
        return Some(every.to_owned());
    }
    if let Some(count) = end.strip_suffix("times").or(end.strip_suffix('x')) {
        let count: u32 = count.trim().parse().ok().filter(|c| *c > 0)?;
        return Some(format!("{every};COUNT={count}"));
    }
    let day = crate::quick::read_day(end, now)?;
    Some(format!("{every};UNTIL={}", day.strftime("%Y%m%d")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let today: Date = "2026-06-10".parse().unwrap();
        let due = |text: &str| super::due((text.parse().unwrap(), text.len() < 12), today);
        assert_eq!(due("2026-06-11T17:00"), "Tomorrow at 17:00");
        assert_eq!(super::day("2026-06-13".parse().unwrap(), today), "Saturday");
        assert_eq!(
            super::day("2026-12-24".parse().unwrap(), today),
            "Thu, 24 Dec"
        );
        assert_eq!(
            super::day("2027-12-24".parse().unwrap(), today),
            "24 Dec 2027"
        );
    }

    #[test]
    fn rules() {
        for (text, expected) in [
            ("FREQ=DAILY", "Every day"),
            ("FREQ=DAILY;COUNT=5", "Every day"),
            ("FREQ=WEEKLY;INTERVAL=2", "Every 2 weeks"),
            ("FREQ=WEEKLY;BYDAY=MO,TH", "Every Mon, Thu"),
            ("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", "Every weekday"),
            ("FREQ=WEEKLY;INTERVAL=3;BYDAY=MO", "Every 3 weeks on Mon"),
            ("FREQ=MONTHLY;BYMONTHDAY=-1", "Every month on the last day"),
            ("FREQ=MONTHLY;BYDAY=2TU", "Repeats"),
            ("FREQ=MONTHLY;BYSETPOS=1;BYDAY=MO", "Repeats"),
        ] {
            assert_eq!(rule(text), expected, "{text}");
        }
        let now: DateTime = "2026-06-10T14:20".parse().unwrap();
        let (every, end) = split_rule("FREQ=DAILY;UNTIL=20261224T100000Z");
        assert_eq!((&*every, &*end), ("FREQ=DAILY", "24 Dec 2026"));
        let same = with_end(&every, &end, now);
        assert_eq!(same.as_deref(), Some("FREQ=DAILY;UNTIL=20261224"));
        let five = with_end(&every, "5 times", now);
        assert_eq!(five.as_deref(), Some("FREQ=DAILY;COUNT=5"));
        assert_eq!(with_end(&every, "some day", now), None);
    }
}
