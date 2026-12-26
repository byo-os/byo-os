//! Days, and what is in calendars, see `services/calendar/CALENDAR.md`.

use byo::Prop;
use jiff::ToSpan;
use jiff::civil::{Date, DateTime, Time, Weekday};

use crate::props::get;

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
    let names = ["LC_ALL", "LC_TIME", "LANG"];
    let place = names
        .iter()
        .find_map(|n| std::env::var(n).ok().filter(|v| !v.is_empty()));
    let place = place.unwrap_or_default();
    let country = place
        .split(['.', '@'])
        .next()
        .and_then(|p| p.split_once('_'));
    match country.map(|c| c.1) {
        Some(
            "US" | "CA" | "MX" | "BR" | "CO" | "PE" | "VE" | "JP" | "KR" | "TW" | "HK" | "IN"
            | "IL" | "ZA" | "PH" | "TH" | "SA" | "SG",
        ) => Weekday::Sunday,
        Some("EG" | "AE" | "IR" | "QA" | "KW") => Weekday::Saturday,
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
