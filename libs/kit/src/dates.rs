//! Days, and what is in calendars, see `services/calendar/CALENDAR.md`.

use byo::Prop;
use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::{Timestamp, ToSpan, Zoned};

use crate::localized::{self, dates::language};
use crate::props::get;
use crate::{formats, language, tr, trn};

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

/// A day that someone has written in another language than English, such as `24. Dez. 2026`, `2026年12月24日` or `morgen`: whatever
/// [`formats::time`] and [`day`] write, and a bit more. Without a year, it is that of `near`. `None` in English, which everyone
/// who reads dates knows anyway, and if there is no name of a month and the year isn't first.
pub fn read_day(text: &str, near: Date, today: Date) -> Option<Date> {
    let code = localized::code();
    if language::main_part(&code) == "en" {
        return None;
    }
    let mut text = formats::plain_digits(&text.trim().to_lowercase());
    for (days, name) in [(0, tr!("Today")), (1, tr!("Tomorrow"))] {
        if text == name.to_lowercase() {
            return Some(plus(today, days));
        }
    }
    let known = self::language(&code);
    // Some days of the week have numbers in Vietnamese: `Thứ 4, 24 thg 2`
    for day in known.days.iter().chain(known.short_days) {
        let day = day.to_lowercase();
        if day.contains(|c: char| c.is_ascii_digit()) && text.starts_with(&day) {
            text = text.split_off(day.len());
            break;
        }
    }
    let forms = [
        known.months,
        known.short_months,
        known.lone_months,
        known.lone_short_months,
    ];
    let names = forms.into_iter().flat_map(|names| (1..).zip(names));
    let names = names.map(|(month, name)| (month, name.trim_end_matches('.').to_lowercase()));
    // `12月` also has `2月` in it.
    let found = names.filter(|(_, name)| text.contains(&**name));
    let named = found.max_by_key(|(_, name)| (name.len(), text.rfind(&**name)));
    if let Some((_, name)) = &named {
        text = text.replacen(&**name, " ", 1);
    }
    let numbers = text.split(|c: char| !c.is_ascii_digit());
    let numbers: Vec<i16> = numbers.filter_map(|n| n.parse().ok()).collect();
    let (year, month, day) = match (named, &numbers[..]) {
        (Some((month, _)), [day]) => (near.year(), month, *day),
        (Some((month, _)), [year @ 100..=9999, day] | [day, year]) => (*year, month, *day),
        (None, [year @ 100..=9999, month, day]) => (*year, i8::try_from(*month).ok()?, *day),
        _ => return None,
    };
    let year = if year < 100 { year + 2000 } else { year };
    Date::new(year, month, day.try_into().ok()?).ok()
}

/// How often something happens, as people write it: `5 times`
pub fn times(count: u32) -> String {
    // Translators: How often something repeats before it ends. People can also type it
    trn!("{count} time", "{count} times", count)
}

/// The number in what [`times`] writes
pub fn read_times(text: &str) -> Option<u32> {
    let text = formats::plain_digits(&text.trim().to_lowercase());
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    let count = digits.parse().ok().filter(|n| *n > 0)?;
    let is_it = formats::plain_digits(&times(count).to_lowercase()) == text;
    let (_, rest) = text.split_once(&*digits)?;
    (is_it || matches!(rest.trim(), "times" | "x") && text.starts_with(&*digits)).then_some(count)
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

    #[test]
    fn days_that_people_write() {
        let (near, today) = (date(2026, 5, 1), date(2026, 5, 2));
        let read = |text: &str| read_day(text, near, today);
        // All that we write can be read again.
        for code in [
            "de", "fr", "es", "it", "pt-BR", "nl", "sv", "pl", "ru", "uk", "tr", "id", "hi", "th",
            "ja", "zh-Hans", "ko", "vi", "ar", "fa", "he", "mn",
        ] {
            localized::within(code, || {
                for month in 1..=12 {
                    let day = date(2027, month, 24);
                    for usual in ["%-d %b %Y", "%-d %B %Y", "%a, %-d %b %Y"] {
                        let text = formats::time(day, usual);
                        assert_eq!(read(&text), Some(day), "{code}: {text}");
                    }
                }
            });
        }
        localized::within("de", || {
            assert_eq!(read("24 dez"), Some(date(2026, 12, 24)));
            assert_eq!(read("24. Dezember 27"), Some(date(2027, 12, 24)));
            assert_eq!(read("24.12.2026"), None);
            assert_eq!(read("31. Feb. 2026"), None);
        });
        assert_eq!(read("24 Dec 2026"), None);
    }

    #[test]
    fn how_often() {
        assert_eq!((times(1), times(5)), ("1 time".into(), "5 times".into()));
        for (text, count) in [("1 time", 1), ("5 times", 5), (" 5x", 5), ("1 times", 1)] {
            assert_eq!(read_times(text), Some(count), "{text}");
        }
        for text in ["5", "0 times", "times", "24 Dec", "24.12."] {
            assert_eq!(read_times(text), None, "{text}");
        }
    }
}
