//! Dates, rules and so on, as people say them.

use byo_kit::dates::{self, days_between};
use byo_kit::{tr, tr_later, trn};
use jiff::civil::{Date, DateTime};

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

/// When there is a notification, in minutes before it is due. `is_all_day` counts from midnight.
pub fn alarms(is_all_day: bool) -> &'static [(&'static str, &'static str)] {
    match is_all_day {
        true => &[
            ("", tr_later!("Never")),
            ("-540", tr_later!("On the day at 9:00")),
            ("-1080", tr_later!("On the day at 18:00")),
            ("900", tr_later!("1 day before at 9:00")),
            ("9540", tr_later!("1 week before at 9:00")),
        ],
        false => &[
            ("", tr_later!("Never")),
            ("0", tr_later!("When due")),
            ("5", tr_later!("5 minutes before")),
            ("15", tr_later!("15 minutes before")),
            ("30", tr_later!("30 minutes before")),
            ("60", tr_later!("1 hour before")),
            ("1440", tr_later!("1 day before")),
        ],
    }
}

pub const PRIORITIES: [(&str, &str, &str); 4] = [
    // Translators: No priority
    ("none", tr_later!("None"), ""),
    // Translators: The priority of a reminder
    ("low", tr_later!("Low"), "!"),
    ("medium", tr_later!("priority", "Medium"), "!!"),
    ("high", tr_later!("priority", "High"), "!!!"),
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
        2..=6 => byo_kit::formats::time(day, "%A"),
        // The weekday helps with those that are not so far away.
        7.. | ..=-2 if day.year() == today.year() => byo_kit::formats::time(day, "%a, %-d %b"),
        _ => dates::day(day, today),
    }
}

pub fn due((due, is_all_day): (DateTime, bool), today: Date) -> String {
    let day = day(due.date(), today);
    match is_all_day {
        true => day,
        // Translators: {day} is a day such as “Tomorrow”, “Saturday” or “Thu, 24 Dec”.
        false => tr!(
            "{day} at {time}",
            day,
            time = byo_kit::formats::time(due, "%H:%M")
        ),
    }
}

/// For a field, which has space for all of it
pub fn long_day(day: Date) -> String {
    byo_kit::formats::time(day, "%-d %b %Y")
}

/// The day that someone has written in a field, in their language or in English
pub fn read_day(text: &str, now: DateTime) -> Option<Date> {
    let today = now.date();
    dates::read_day(text, today, today).or_else(|| crate::quick::read_day(text, now))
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
            // Translators: It is repeated in some way that can’t be said in short
            Some(_) => return tr!("Repeats").to_owned(),
        }
    }
    let every = match frequency {
        "DAILY" => trn!("Every day", "Every {count} days", interval.max(1)),
        "WEEKLY" => trn!("Every week", "Every {count} weeks", interval.max(1)),
        "MONTHLY" => trn!("Every month", "Every {count} months", interval.max(1)),
        "YEARLY" => trn!("Every year", "Every {count} years", interval.max(1)),
        _ => return tr!("Repeats").to_owned(),
    };
    let known = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    let name = |day: &&str| {
        let at = known.iter().position(|d| d == day)?;
        Some(byo_kit::formats::short_day_names()[at])
    };
    let names: Option<Vec<_>> = days.iter().map(name).collect();
    match (names, month_day) {
        (None, _) => tr!("Repeats").to_owned(),
        (Some(names), None) if names.is_empty() => every,
        (Some(names), _) if !names.is_empty() => {
            let names = byo_kit::formats::list(&names);
            match (&days[..], interval) {
                (["MO", "TU", "WE", "TH", "FR"], 1) => tr!("Every weekday").to_owned(),
                // Translators: {days} are days of the week, such as “Mon and Thu”.
                (_, 1) if frequency == "WEEKLY" => tr!("Every {days}", days = names),
                // Translators: {every} is how often, such as “Every 2 weeks”, and {days} are days such as “Mon and Thu”.
                _ => tr!("{every} on {days}", every, days = names),
            }
        }
        // Translators: {every} is how often, such as “Every month”.
        (_, Some(-1)) => tr!("{every} on the last day", every),
        // Translators: {every} is how often, such as “Every 2 months”, and {day} the number of a day.
        (_, Some(day)) => tr!("{every} on day {day}", every, day),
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
            Some(("COUNT", count)) => end = count.parse().map(dates::times).unwrap_or_default(),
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
    if let Some(count) = dates::read_times(end) {
        return Some(format!("{every};COUNT={count}"));
    }
    let day = read_day(end, now)?;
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
            ("FREQ=WEEKLY;BYDAY=MO,TH", "Every Mon and Thu"),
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
