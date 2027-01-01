//! Days, and what is in calendars, see `services/calendar/CALENDAR.md`.

use byo::Prop;
use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::{Timestamp, ToSpan, Zoned};

use crate::props::get;
use crate::{formats, tr};

/// Something that happens, on the clock here
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub id: String,
    /// Which one it is, if it repeats
    pub at: String,
    pub calendar: String,
    pub title: String,
    pub place: String,
    pub start: DateTime,
    pub end: DateTime,
    pub is_all_day: bool,
}

pub fn days_between(from: Date, to: Date) -> i32 {
    (to - from).get_days()
}

pub fn plus(date: Date, days: i32) -> Date {
    date.checked_add(days.days()).unwrap_or(date)
}

/// `Today`, `Yesterday`, `Tomorrow` or `24 Dec`, and with the year if it is another one
pub fn day(date: Date, today: Date) -> String {
    let usual = match days_between(today, date) {
        -1 => return tr!("Yesterday").to_owned(),
        0 => return tr!("Today").to_owned(),
        1 => return tr!("Tomorrow").to_owned(),
        _ if date.year() == today.year() => "%-d %b",
        _ => "%-d %b %Y",
    };
    formats::time(date, usual)
}

/// A moment in seconds since 1970, as `today at 14:05`, `yesterday at 14:05`, `3 Mar at 14:05` or `3 Mar 2025 at 14:05`.
/// [`crate::formats::capital`] makes it the start of a line.
pub fn moment(seconds: i64, now: &Zoned) -> String {
    let time = Timestamp::from_second(seconds).unwrap_or(Timestamp::UNIX_EPOCH);
    let time = time.to_zoned(now.time_zone().clone());
    let clock = formats::time(&time, "%H:%M");
    match days_between(now.date(), time.date()) {
        -1 => tr!("yesterday at {clock}", clock),
        0 => tr!("today at {clock}", clock),
        1 => tr!("tomorrow at {clock}", clock),
        _ if time.year() == now.year() => formats::time(&time, "%-d %b at %H:%M"),
        _ => formats::time(&time, "%-d %b %Y at %H:%M"),
    }
}

/// Minutes since the start of a day
pub fn minutes(from: Date, time: DateTime) -> i32 {
    let clock = time.time();
    days_between(from, time.date()) * 1440
        + i32::from(clock.hour()) * 60
        + i32::from(clock.minute())
}

pub fn after(from: Date, minutes: i32) -> DateTime {
    let start = from.to_datetime(Time::MIN);
    start
        .checked_add(i64::from(minutes).minutes())
        .unwrap_or(start)
}

pub fn read_time(text: &str) -> Option<(DateTime, bool)> {
    match text.contains('T') {
        true => Some((text.parse().ok()?, false)),
        false => Some((text.parse::<Date>().ok()?.to_datetime(Time::MIN), true)),
    }
}

impl Event {
    /// Those in the answer to `?events`
    pub fn read_all(props: &[Prop]) -> Vec<Self> {
        if get(props, "count").is_none_or(|c| c == "0") {
            return Vec::new();
        }
        let column = |name| {
            get(props, name)
                .unwrap_or_default()
                .split('\n')
                .map(str::to_owned)
        };
        let mut at = column("at");
        let mut calendars = column("calendars");
        let mut titles = column("titles");
        let mut places = column("places");
        let mut starts = column("starts");
        let mut ends = column("ends");
        let mut next = |id: String| {
            let (at, calendar) = (at.next()?, calendars.next()?);
            let (title, place) = (titles.next()?, places.next()?);
            let (start, end) = (starts.next()?, ends.next()?);
            let ((start, is_all_day), (end, _)) = (read_time(&start)?, read_time(&end)?);
            Some(Event {
                id,
                at,
                calendar,
                title,
                place,
                start,
                end,
                is_all_day,
            })
        };
        column("ids").map_while(&mut next).collect()
    }

    /// The last day that it is on
    pub fn last(&self) -> Date {
        let is_midnight = self.end.time() == Time::MIN && self.end > self.start;
        match is_midnight {
            true => plus(self.end.date(), -1),
            false => self.end.date(),
        }
    }

    /// It is with whole days, not at an hour.
    pub fn is_bar(&self) -> bool {
        self.is_all_day
            || minutes(self.start.date(), self.end) - minutes(self.start.date(), self.start) >= 1440
    }

    /// Whether it is the same one, maybe at another time
    pub fn is(&self, other: &Self) -> bool {
        self.id == other.id && self.at == other.at
    }
}

/// The day that weeks begin with, where someone is
pub fn first_day() -> Weekday {
    if let Some(formats) = crate::formats::heard() {
        return formats.first_day;
    }
    first_day_in(&crate::formats::country_of(
        &crate::formats::system().locale,
    ))
}

/// The same in a country, which has two letters
pub fn first_day_in(country: &str) -> Weekday {
    match country {
        "US" | "CA" | "MX" | "BR" | "CO" | "PE" | "VE" | "JP" | "KR" | "TW" | "HK" | "IN"
        | "IL" | "ZA" | "PH" | "TH" | "SA" | "SG" => Weekday::Sunday,
        "EG" | "AE" | "IR" | "QA" | "KW" => Weekday::Saturday,
        _ => Weekday::Monday,
    }
}

pub fn week_of(date: Date, first: Weekday) -> Date {
    let back = i32::from(first.until(date.weekday()));
    plus(date, -back)
}

/// The first day of six weeks with the whole month in them
pub fn month_of(date: Date, first: Weekday) -> Date {
    week_of(date.first_of_month(), first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn days_as_people_say_them() {
        let today = date(2026, 1, 1);
        let all = [-1, 0, 1, 2, -2].map(|n| day(plus(today, n), today));
        assert_eq!(
            all,
            ["Yesterday", "Today", "Tomorrow", "3 Jan", "30 Dec 2025"]
        );
    }
}
