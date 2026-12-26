//! Understands dates and so on in what someone types, such as “Call Ana tomorrow at 5 #work !!”.
//!
//! Words that could mean something else aren't taken: “Call May” is about a person, and “Buy sun
//! cream” isn't about Sunday. What was understood is shown while someone types, and they can have the
//! text stay as it is.

use jiff::ToSpan;
use jiff::civil::{Date, DateTime, Time, Weekday};

/// What is meant by a text
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Quick {
    pub title: String,
    /// When it is due, and whether that is a whole day
    pub due: Option<(DateTime, bool)>,
    /// As in calendars, such as `FREQ=DAILY`
    pub repeat: String,
    /// `high`, `medium`, `low` or nothing
    pub priority: &'static str,
    pub tags: Vec<String>,
}

impl Quick {
    /// Only a title
    pub fn plain(text: &str) -> Self {
        Self {
            title: text.trim().to_owned(),
            ..Self::default()
        }
    }

    pub fn is_plain(&self) -> bool {
        self.due.is_none() && self.priority.is_empty() && self.tags.is_empty()
    }
}

struct Word<'a> {
    raw: &'a str,
    /// Without capital letters, and what is around it
    low: String,
}

/// An hour and a minute, and whether it could be in the afternoon as well
#[derive(Clone, Copy)]
struct Clock {
    time: Time,
    is_vague: bool,
}

/// Something with a day, such as “in 2 hours”, “tonight” or “friday”
struct Day {
    date: Date,
    time: Option<Time>,
}

const MORNING: i8 = 9;
const AFTERNOON: i8 = 15;
const EVENING: i8 = 19;
const NIGHT: i8 = 20;

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

const DAYS: [(&str, Weekday); 7] = [
    ("monday", Weekday::Monday),
    ("tuesday", Weekday::Tuesday),
    ("wednesday", Weekday::Wednesday),
    ("thursday", Weekday::Thursday),
    ("friday", Weekday::Friday),
    ("saturday", Weekday::Saturday),
    ("sunday", Weekday::Sunday),
];

const NUMBERS: [&str; 11] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
];

/// The word at a place, or an empty one after the end
fn at<'a>(words: &'a [Word], i: usize) -> &'a str {
    words.get(i).map_or("", |w| w.low.as_str())
}

fn hour(hour: i8) -> Time {
    Time::constant(hour, 0, 0, 0)
}

fn number(word: &str) -> Option<i64> {
    let named = NUMBERS.iter().position(|n| *n == word);
    match word {
        "a" | "an" => Some(1),
        _ => named.map(|n| n as i64).or_else(|| {
            let is_right = word.len() <= 3 && word.bytes().all(|b| b.is_ascii_digit());
            is_right.then(|| word.parse().ok()).flatten()
        }),
    }
}

/// `is_short` is whether abbreviations are clear here.
fn weekday(word: &str, is_short: bool) -> Option<Weekday> {
    let word = word
        .strip_suffix('s')
        .filter(|w| w.len() > 5)
        .unwrap_or(word);
    let found = DAYS.iter().find(|(name, _)| {
        let is_start = is_short && (3..=5).contains(&word.len()) && name.starts_with(word);
        *name == word || is_start
    });
    found.map(|(_, day)| *day)
}

fn month(word: &str) -> Option<i8> {
    let is_it = |name: &str| name == word || (word.len() == 3 && name.starts_with(word));
    let found = MONTHS.iter().position(|name| is_it(name));
    let found = found.or_else(|| (word == "sept").then_some(8));
    found.map(|i| i as i8 + 1)
}

/// `24`, `1st` or `22nd`
fn day_number(word: &str) -> Option<i8> {
    let ends = ["st", "nd", "rd", "th"];
    let digits = ends.iter().find_map(|e| word.strip_suffix(e));
    let digits = digits.unwrap_or(word);
    let is_right = matches!(digits.len(), 1 | 2) && digits.bytes().all(|b| b.is_ascii_digit());
    let day = is_right.then(|| digits.parse().ok()).flatten()?;
    (1..=31).contains(&day).then_some(day)
}

fn year(word: &str) -> Option<i16> {
    let year = word.parse().ok()?;
    (word.len() == 4 && (2000..2200).contains(&year)).then_some(year)
}

/// Without a year, the next one of that name is meant.
fn coming(year: Option<i16>, month: i8, day: i8, today: Date) -> Option<Date> {
    match year {
        Some(year) => Date::new(year, month, day).ok(),
        // The 29th of February can be years away.
        None => (0..9)
            .filter_map(|y| Date::new(today.year() + y, month, day).ok())
            .find(|d| *d >= today),
    }
}

/// `2026-12-24`, `24.12.`, `24.12.2026` or `12/24/2026`. Others are only dates if `is_led`.
fn written(raw: &str, is_led: bool, today: Date) -> Option<Date> {
    let raw = raw.trim_end_matches([',', ';', ')', '!', '?']);
    let dashes = raw.trim_end_matches('.');
    if dashes.len() == 10
        && let Ok(date) = dashes.parse()
    {
        return Some(date);
    }
    let separator = ['.', '/'].into_iter().find(|s| raw.contains(*s))?;
    let ends = raw.ends_with(separator);
    let parts: Vec<_> = raw.trim_end_matches(separator).split(separator).collect();
    let (first, second, own) = match parts[..] {
        [a, b] => (day_number(a)?, day_number(b)?, None),
        [a, b, c] => {
            let short = || day_number(c).map(|y| i16::from(y) + 2000);
            (
                day_number(a)?,
                day_number(b)?,
                Some(year(c).or_else(short)?),
            )
        }
        _ => return None,
    };
    let is_date = own.is_some() || is_led || (separator == '.' && ends);
    // As in the calendar: with slashes, the month is first, if it can be one.
    let (day, month) = match (separator == '/' && first <= 12) || second > 12 {
        true => (second, first),
        false => (first, second),
    };
    is_date.then(|| coming(own, month, day, today)).flatten()
}

fn next(day: Weekday, from: Date) -> Date {
    let days = from.weekday().until(day);
    byo_kit::dates::plus(from, i32::from(days))
}

/// The part of a day that a word names
fn part(word: &str) -> Option<i8> {
    match word {
        "morning" => Some(MORNING),
        "afternoon" => Some(AFTERNOON),
        "evening" => Some(EVENING),
        "night" => Some(NIGHT),
        _ => None,
    }
}

/// “in 3 days” or “in half an hour”
fn span(words: &[Word], now: DateTime) -> Option<(usize, Day)> {
    if at(words, 0) != "in" {
        return None;
    }
    let is_half = at(words, 1) == "half" && at(words, 2) == "an" && at(words, 3) == "hour";
    if is_half {
        let then = now.checked_add(30.minutes()).ok()?;
        let day = Day {
            date: then.date(),
            time: Some(
                then.time()
                    .with()
                    .second(0)
                    .subsec_nanosecond(0)
                    .build()
                    .ok()?,
            ),
        };
        return Some((4, day));
    }
    let count = number(at(words, 1)).filter(|n| *n > 0)?;
    let (span, has_time) = match at(words, 2) {
        "minute" | "minutes" | "min" => (count.minutes(), true),
        "hour" | "hours" => (count.hours(), true),
        "day" | "days" => (count.days(), false),
        "week" | "weeks" => (count.weeks(), false),
        "month" | "months" => (count.months(), false),
        "year" | "years" => (count.years(), false),
        _ => return None,
    };
    let then = now.checked_add(span).ok()?;
    let time = then
        .time()
        .with()
        .second(0)
        .subsec_nanosecond(0)
        .build()
        .ok()?;
    let day = Day {
        date: then.date(),
        time: has_time.then_some(time),
    };
    Some((3, day))
}

/// A day at the start of these words, and how many it takes
fn day(words: &[Word], now: DateTime) -> Option<(usize, Day)> {
    let today = now.date();
    if let Some(found) = span(words, now) {
        return Some(found);
    }
    let lead = usize::from(matches!(at(words, 0), "on" | "by" | "due" | "until"));
    let is_led = lead > 0;
    // “the 24th”
    let is_ordinal = |word: &str| day_number(word).is_some() && word.ends_with(char::is_alphabetic);
    let is_the = at(words, lead) == "the" && is_ordinal(at(words, lead + 1));
    let lead = lead + usize::from(is_the);
    let words = &words[lead..];
    let day = |count: usize, date: Date| {
        // “tomorrow evening”
        let time = part(at(words, count)).map(hour);
        let count = lead + count + usize::from(time.is_some());
        Some((count, Day { date, time }))
    };
    let plus = |days| byo_kit::dates::plus(today, days);
    let first = at(words, 0);
    match first {
        "today" => return day(1, today),
        "tonight" => {
            let time = Some(hour(NIGHT));
            return Some((lead + 1, Day { date: today, time }));
        }
        "tomorrow" | "tmrw" => return day(1, plus(1)),
        "day" if at(words, 1) == "after" && at(words, 2) == "tomorrow" => return day(3, plus(2)),
        "the" if at(words, 1) == "day" && at(words, 2) == "after" && at(words, 3) == "tomorrow" => {
            return day(4, plus(2));
        }
        "this" if part(at(words, 1)).is_some() => return day(1, today),
        "this" => {
            let found = weekday(at(words, 1), true)?;
            return day(2, next(found, today));
        }
        "next" => {
            let monday = next(Weekday::Monday, plus(1));
            return match at(words, 1) {
                "week" => day(2, monday),
                "month" => day(2, today.first_of_month().checked_add(1.month()).ok()?),
                name => day(2, next(weekday(name, true)?, monday)),
            };
        }
        _ => {}
    }
    if let Some(found) = weekday(first, is_led) {
        // On a Friday, “friday” isn't today.
        return day(1, next(found, plus(1)));
    }
    // “24 dec”, “24th of december 2026”
    if let Some(number) = day_number(first) {
        let of = usize::from(at(words, 1) == "of");
        if let Some(month) = month(at(words, 1 + of)) {
            let own = year(at(words, 2 + of));
            let count = 2 + of + usize::from(own.is_some());
            return day(count, coming(own, month, number, today)?);
        }
    }
    if is_led && is_the {
        let number = day_number(first)?;
        let mut month = today.first_of_month();
        for _ in 0..12 {
            let found = month.with().day(number).build();
            if let Some(date) = found.ok().filter(|d| *d >= today) {
                return day(1, date);
            }
            month = month.checked_add(1.month()).ok()?;
        }
        return None;
    }
    // “dec 24, 2026”
    if let Some(month) = month(first)
        && let Some(number) = day_number(at(words, 1))
    {
        let own = year(at(words, 2));
        let count = 2 + usize::from(own.is_some());
        return day(count, coming(own, month, number, today)?);
    }
    let raw = words.first()?.raw;
    day(1, written(raw, is_led, today)?)
}

/// `5`, `5:30`, `17.30`, `5pm` or `5:30pm`. A lonely number is only one if `is_led`.
fn clock(word: &str, is_led: bool) -> Option<Clock> {
    let digits = word.trim_end_matches(|c: char| c.is_alphabetic() || c == '.');
    let half = match word[digits.len()..].replace('.', "").as_str() {
        "" | "h" => None,
        "am" | "a" => Some(0),
        "pm" | "p" => Some(12),
        _ => return None,
    };
    let (hour, minute, has_minute) = match digits.split_once([':', '.']) {
        Some((hour, minute)) if minute.len() == 2 => (hour, minute, digits.contains(':')),
        Some(_) => return None,
        None => (digits, "0", false),
    };
    if hour.is_empty() || hour.len() > 2 || !(is_led || has_minute || half.is_some()) {
        return None;
    }
    let is_vague = half.is_none() && !hour.starts_with('0');
    let number: i8 = hour.parse().ok()?;
    let hour = match half {
        Some(half) => (1..=12).contains(&number).then_some(number % 12 + half)?,
        None => number,
    };
    let time = Time::new(hour, minute.parse().ok()?, 0, 0).ok()?;
    Some(Clock {
        time,
        is_vague: is_vague && (1..12).contains(&hour),
    })
}

/// A time at the start of these words, and how many it takes
fn time(words: &[Word]) -> Option<(usize, Clock)> {
    let sure = |hour| Clock {
        time: self::hour(hour),
        is_vague: false,
    };
    let lead = usize::from(matches!(at(words, 0), "at" | "@" | "by"));
    let words = &words[lead..];
    let (first, second) = (at(words, 0), at(words, 1));
    match first {
        "noon" => return Some((lead + 1, sure(12))),
        "midnight" if lead > 0 => return Some((lead + 1, sure(0))),
        "in" if second == "the" && lead == 0 => {
            return Some((3, sure(part(at(words, 2))?)));
        }
        _ => {}
    }
    // “5 pm”
    let joined = format!("{first}{}", second.replace('.', ""));
    let (mut count, mut found) = match second.replace('.', "").as_str() {
        "am" | "pm" => (2, clock(&joined, true)?),
        _ => (1, clock(first, lead > 0)?),
    };
    let is_bare = first.bytes().all(|b| b.is_ascii_digit());
    let after = words.get(count);
    // “at 5 Elm Street”
    let is_name = |w: &Word| {
        w.raw.starts_with(char::is_uppercase) && day(&words[1..], DateTime::ZERO).is_none()
    };
    if count == 1 && is_bare && after.is_some_and(is_name) {
        return None;
    }
    if matches!(at(words, count), "o'clock" | "o’clock") {
        count += 1;
    }
    // “at 8 in the evening”
    let named = match at(words, count) {
        "in" if at(words, count + 1) == "the" => part(at(words, count + 2)).map(|p| (p, 3)),
        "tonight" => Some((NIGHT, 0)),
        "at" if at(words, count + 1) == "night" => Some((NIGHT, 2)),
        _ => None,
    };
    if let Some((part, more)) = named.filter(|_| found.is_vague) {
        count += more;
        found.is_vague = false;
        if part > MORNING {
            found.time = found.time.wrapping_add(12.hours());
        }
    }
    // An apple at 5 is in the afternoon.
    if found.is_vague && found.time.hour() < 7 {
        found.time = found.time.wrapping_add(12.hours());
        found.is_vague = false;
    }
    Some((lead + count, found))
}

/// How often, the first day of that, and a time if it has one
struct Every {
    rule: String,
    days: Vec<Weekday>,
    month_day: Option<i8>,
    time: Option<Time>,
}

impl Every {
    fn new(rule: impl Into<String>) -> Self {
        Self {
            rule: rule.into(),
            days: Vec::new(),
            month_day: None,
            time: None,
        }
    }

    fn on(days: Vec<Weekday>) -> Self {
        let names = days.iter().filter_map(|day| {
            let (name, _) = DAYS.iter().find(|(_, d)| d == day)?;
            Some(name[..2].to_uppercase())
        });
        let names: Vec<_> = names.collect();
        Self {
            days,
            ..Self::new(format!("FREQ=WEEKLY;BYDAY={}", names.join(",")))
        }
    }

    fn weekdays() -> Self {
        Self::on(DAYS[..5].iter().map(|(_, day)| *day).collect())
    }

    /// The first one from a day on
    fn first(&self, from: Date) -> Date {
        let all = (0..366).map(|i| byo_kit::dates::plus(from, i));
        let is_it = |date: &Date| {
            (self.days.is_empty() || self.days.contains(&date.weekday()))
                && self.month_day.is_none_or(|day| date.day() == day)
        };
        let first = all.into_iter().find(is_it);
        first.unwrap_or(from)
    }
}

fn every(words: &[Word]) -> Option<(usize, Every)> {
    let is_last = |i: usize| matches!(at(words, i), "" | "at" | "on");
    let simple = match at(words, 0) {
        "daily" => "FREQ=DAILY",
        "weekly" => "FREQ=WEEKLY",
        "monthly" => "FREQ=MONTHLY",
        "yearly" | "annually" => "FREQ=YEARLY",
        "on" if at(words, 1) == "weekdays" => return Some((2, Every::weekdays())),
        "every" | "each" => "",
        _ => return None,
    };
    if !simple.is_empty() {
        // “Read the daily news” says what, not how often.
        return is_last(1).then(|| (1, Every::new(simple)));
    }
    let second = at(words, 1);
    if let Some(time) = part(second) {
        let every = Every {
            time: Some(hour(time)),
            ..Every::new("FREQ=DAILY")
        };
        return Some((2, every));
    }
    if matches!(second, "weekday" | "workday") {
        return Some((2, Every::weekdays()));
    }
    if let Some(first) = weekday(second, true) {
        let mut days = vec![first];
        let mut count = 2;
        loop {
            let and = usize::from(matches!(at(words, count), "and" | "&"));
            let Some(day) = weekday(at(words, count + and), true) else {
                break;
            };
            days.push(day);
            count += and + 1;
        }
        days.sort_by_key(|d| d.to_monday_zero_offset());
        days.dedup();
        return Some((count, Every::on(days)));
    }
    if let Some(day) = day_number(second).filter(|_| second.ends_with(char::is_alphabetic)) {
        let every = Every {
            month_day: Some(day),
            ..Every::new(format!("FREQ=MONTHLY;BYMONTHDAY={day}"))
        };
        return Some((2, every));
    }
    let (count, unit) = match second {
        "other" => (2, 2),
        _ => match number(second) {
            Some(n) => (n, 2),
            None => (1, 1),
        },
    };
    let unit_name = at(words, unit);
    let frequency = match unit_name.strip_suffix('s').unwrap_or(unit_name) {
        "day" => "DAILY",
        "week" => "WEEKLY",
        "month" => "MONTHLY",
        "year" => "YEARLY",
        _ => return None,
    };
    let rule = match count {
        0 => return None,
        1 => format!("FREQ={frequency}"),
        n => format!("FREQ={frequency};INTERVAL={n}"),
    };
    Some((unit + 1, Every::new(rule)))
}

fn priority(word: &str) -> Option<&'static str> {
    match word {
        "!" => Some("low"),
        "!!" => Some("medium"),
        "!!!" => Some("high"),
        _ => None,
    }
}

fn tag(word: &str) -> Option<String> {
    let name = word.strip_prefix('#')?;
    let name = name.trim_end_matches(|c: char| !c.is_alphanumeric());
    // “#1” says how good something is.
    let is_tag = name.starts_with(char::is_alphabetic) && !name.contains(['#', ',']);
    is_tag.then(|| name.to_owned())
}

fn split(text: &str) -> Vec<Word<'_>> {
    let words = text.split_whitespace().map(|raw| {
        let around = |c: char| matches!(c, ',' | ';' | '.' | '!' | '?' | ')' | '(' | '"');
        let low = match raw.chars().all(around) {
            true => raw.to_owned(),
            false => raw.trim_matches(around).to_lowercase(),
        };
        Word { raw, low }
    });
    words.collect()
}

/// Such as today at 8 in the evening if someone says “at 8” at noon
fn soon(clock: Clock, now: DateTime) -> DateTime {
    let today = now.date().to_datetime(clock.time);
    let later = now.date().to_datetime(clock.time.wrapping_add(12.hours()));
    match today > now {
        true => today,
        false if clock.is_vague && later > now => later,
        false => today.checked_add(1.day()).unwrap_or(today),
    }
}

pub fn read(text: &str, now: DateTime) -> Quick {
    let words = split(text);
    let mut quick = Quick::default();
    let mut title = Vec::new();
    let mut the_day: Option<Day> = None;
    let mut the_time: Option<Clock> = None;
    let mut the_rule: Option<Every> = None;
    let mut i = 0;
    while i < words.len() {
        let rest = &words[i..];
        let word = rest[0].raw;
        if let Some(tag) = tag(word) {
            if !quick.tags.contains(&tag) {
                quick.tags.push(tag);
            }
            i += 1;
            continue;
        }
        if let Some(found) = priority(word).filter(|_| i > 0) {
            quick.priority = found;
            i += 1;
            continue;
        }
        if the_rule.is_none()
            && let Some((count, found)) = every(rest)
        {
            the_rule = Some(found);
            i += count;
            continue;
        }
        if the_day.is_none()
            && let Some((count, found)) = day(rest, now)
        {
            the_day = Some(found);
            i += count;
            continue;
        }
        if the_time.is_none()
            && let Some((count, found)) = time(rest)
        {
            the_time = Some(found);
            i += count;
            continue;
        }
        title.push(word);
        i += 1;
    }
    // “Friday” alone is about something, whatever that is.
    if title.is_empty() {
        return Quick::plain(text);
    }
    let title = title.join(" ");
    quick.title = title.trim_end_matches([',', ';', ' ']).to_owned();
    let of_day = the_day.as_ref().and_then(|d| d.time);
    let of_rule = the_rule.as_ref().and_then(|r| r.time);
    let named = of_day.or(of_rule).map(|time| Clock {
        time,
        is_vague: false,
    });
    let clock = match (the_time, named) {
        // “tonight at 8”
        (Some(clock), Some(named)) if clock.is_vague && named.time.hour() >= 12 => Some(Clock {
            time: clock.time.wrapping_add(12.hours()),
            is_vague: false,
        }),
        (clock, named) => clock.or(named),
    };
    let date = the_day.map(|d| d.date);
    quick.due = match (&the_rule, date, clock) {
        (None, None, None) => None,
        (None, None, Some(clock)) => Some((soon(clock, now), false)),
        (_, Some(date), Some(clock)) => Some((date.to_datetime(clock.time), false)),
        (_, Some(date), None) => Some((date.to_datetime(Time::MIN), true)),
        (Some(every), None, Some(clock)) => {
            let first = every.first(now.date()).to_datetime(clock.time);
            let first = match first > now {
                true => first,
                false => every
                    .first(byo_kit::dates::plus(now.date(), 1))
                    .to_datetime(clock.time),
            };
            Some((first, false))
        }
        (Some(every), None, None) => Some((every.first(now.date()).to_datetime(Time::MIN), true)),
    };
    quick.repeat = the_rule.map(|r| r.rule).unwrap_or_default();
    quick
}

/// A day that someone writes into a field for it, where everything is about that
pub fn read_day(text: &str, now: DateTime) -> Option<Date> {
    let text = format!("on {}", text.trim());
    let words = split(&text);
    // Some words are only for themselves.
    let whole = |words: &[Word]| day(words, now).filter(|(count, _)| *count == words.len());
    let (_, day) = whole(&words).or_else(|| whole(&words[1..]))?;
    Some(day.date)
}

/// The same for a time, such as `18:00`, `9`, `6pm` or `1830`. Someone who writes `5` means the
/// morning here, as there is no text around it.
pub fn read_time(text: &str) -> Option<Time> {
    let text = text.trim().to_lowercase().replace(' ', "");
    let is_joined = matches!(text.len(), 3 | 4) && text.bytes().all(|b| b.is_ascii_digit());
    let text = match is_joined {
        true => format!("{}:{}", &text[..text.len() - 2], &text[text.len() - 2..]),
        false => text,
    };
    match text.as_str() {
        "noon" => Some(hour(12)),
        "midnight" => Some(hour(0)),
        text => clock(text, true).map(|c| c.time),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Wednesday
    const NOW: &str = "2026-06-10T14:20";

    fn now() -> DateTime {
        NOW.parse().unwrap()
    }

    fn show(quick: &Quick) -> String {
        let due = quick.due.map(|(due, is_all_day)| {
            let format = if is_all_day { "%m-%d" } else { "%m-%d %H:%M" };
            due.strftime(format).to_string()
        });
        due.unwrap_or_default()
    }

    #[track_caller]
    fn check(text: &str, title: &str, due: &str) {
        let quick = read(text, now());
        assert_eq!((&*quick.title, &*show(&quick)), (title, due), "{text}");
    }

    #[track_caller]
    fn repeats(text: &str, title: &str, due: &str, rule: &str) {
        check(text, title, due);
        assert_eq!(read(text, now()).repeat, rule, "{text}");
    }

    #[test]
    fn days() {
        check("Call Ana tomorrow", "Call Ana", "06-11");
        check("Tomorrow call Ana", "call Ana", "06-11");
        check("Taxes the day after tomorrow", "Taxes", "06-12");
        check("Call Ana today.", "Call Ana", "06-10");
        check("Party on Friday", "Party", "06-12");
        check("Party friday, bring cake", "Party bring cake", "06-12");
        check("Meet Wednesday", "Meet", "06-17");
        check("Meet this wednesday", "Meet", "06-10");
        check("Meet next friday", "Meet", "06-19");
        check("Meet on sat", "Meet", "06-13");
        check("Plan next week", "Plan", "06-15");
        check("Rent next month", "Rent", "07-01");
        check("Water plants in 3 days", "Water plants", "06-13");
        check("Look again in a week", "Look again", "06-17");
        check("Renew in two months", "Renew", "08-10");
    }

    #[test]
    fn dates() {
        check("Gifts 24 dec", "Gifts", "12-24");
        check("Gifts dec 24", "Gifts", "12-24");
        check("Gifts by December 24th, 2027", "Gifts", "12-24");
        assert_eq!(read("x 24 dec 2027", now()).due.unwrap().0.year(), 2027);
        check("Taxes on the 24th of may", "Taxes", "05-24");
        assert_eq!(read("x 24 may", now()).due.unwrap().0.year(), 2027);
        check("Rent on the 1st", "Rent", "07-01");
        check("Gifts 24.12.", "Gifts", "12-24");
        check("Gifts 24.12.2026", "Gifts", "12-24");
        check("Gifts 2026-12-24", "Gifts", "12-24");
        check("Gifts on 12/24", "Gifts", "12-24");
        check("Gifts 24/12/2026", "Gifts", "12-24");
        check("Born 29 feb", "Born", "02-29");
    }

    #[test]
    fn times() {
        check("Call tomorrow at 5", "Call", "06-11 17:00");
        check("Call tomorrow at 5:30", "Call", "06-11 17:30");
        check("Call at 5 tomorrow", "Call", "06-11 17:00");
        check("Call at 5 Friday", "Call", "06-12 17:00");
        check("Call tomorrow at 10", "Call", "06-11 10:00");
        check("Call at 5pm", "Call", "06-10 17:00");
        check("Call 5 p.m.", "Call", "06-10 17:00");
        check("Call 17:45", "Call", "06-10 17:45");
        // It is after two already.
        check("Call at 9", "Call", "06-10 21:00");
        check("Call at 09:00", "Call", "06-11 09:00");
        check("Call at 9am", "Call", "06-11 09:00");
        check("Call at 12", "Call", "06-11 12:00");
        check("Lunch noon", "Lunch", "06-11 12:00");
        check("Call at 8 in the evening", "Call", "06-10 20:00");
        check("Call tomorrow in the morning", "Call", "06-11 09:00");
        check("Call tomorrow evening", "Call", "06-11 19:00");
        check("Film tonight", "Film", "06-10 20:00");
        check("Film tonight at 9", "Film", "06-10 21:00");
        check("Film at 9 tonight", "Film", "06-10 21:00");
        check("Eggs in 10 minutes", "Eggs", "06-10 14:30");
        check("Eggs in half an hour", "Eggs", "06-10 14:50");
        check("Train on 24 dec at 7:05", "Train", "12-24 07:05");
        check("Tee at 7 o'clock tomorrow", "Tee", "06-11 07:00");
    }

    #[test]
    fn again_and_again() {
        repeats("Pills every day at 8", "Pills", "06-11 08:00", "FREQ=DAILY");
        repeats("Pills every morning", "Pills", "06-11 09:00", "FREQ=DAILY");
        repeats("Pills daily", "Pills", "06-10", "FREQ=DAILY");
        repeats(
            "Bins every monday and thu at 7:00",
            "Bins",
            "06-11 07:00",
            "FREQ=WEEKLY;BYDAY=MO,TH",
        );
        repeats(
            "Stand up every weekday at 10am",
            "Stand up",
            "06-11 10:00",
            "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
        );
        repeats(
            "Call every 2 weeks",
            "Call",
            "06-10",
            "FREQ=WEEKLY;INTERVAL=2",
        );
        repeats(
            "Call every other day",
            "Call",
            "06-10",
            "FREQ=DAILY;INTERVAL=2",
        );
        repeats(
            "Rent every 1st",
            "Rent",
            "07-01",
            "FREQ=MONTHLY;BYMONTHDAY=1",
        );
        repeats(
            "Gifts every year on dec 24",
            "Gifts",
            "12-24",
            "FREQ=YEARLY",
        );
        repeats("Report weekly on friday", "Report", "06-12", "FREQ=WEEKLY");
    }

    #[test]
    fn other_marks() {
        let quick = read("Milk #shop #at-home #shop !!!", now());
        assert_eq!((&*quick.title, quick.priority), ("Milk", "high"));
        assert_eq!(quick.tags, ["shop", "at-home"]);
        assert_eq!(read("Milk ! tomorrow", now()).priority, "low");
        assert!(read("Milk", now()).is_plain() && !quick.is_plain());
    }

    #[test]
    fn what_isnt_a_date() {
        for text in [
            "Call May",
            "March for something",
            "Buy sun cream",
            "Sat phone",
            "Meet at 5 Elm Street",
            "Room 12",
            "Read the daily news",
            "Every little thing",
            "Put 1/2 cup of milk in",
            "Version 1.5",
            "Be the #1",
            "Hello!",
            "In a way",
            "at",
            "on",
            "Look at this",
            "Friday",
            "Go in the house",
            "",
            "!!!",
            "Buy 300 screws",
            "ação 日本 ß",
        ] {
            let quick = read(text, now());
            assert_eq!(quick, Quick::plain(text), "{text}");
        }
    }

    #[test]
    fn in_fields() {
        let day = |text: &str| read_day(text, now()).map(|d| d.strftime("%m-%d").to_string());
        for (text, expected) in [
            ("tomorrow", "06-11"),
            ("fri", "06-12"),
            ("24 Dec 2026", "12-24"),
            ("Dec 24", "12-24"),
            ("24/12", "12-24"),
            ("24.12", "12-24"),
            ("in 3 days", "06-13"),
            ("the 1st", "07-01"),
            ("next week", "06-15"),
        ] {
            assert_eq!(day(text).as_deref(), Some(expected), "{text}");
        }
        assert_eq!(day("soon"), None);
        assert_eq!(day("tomorrow or so"), None);
        assert_eq!(day(""), None);
        let time = |text: &str| read_time(text).map(|t| t.strftime("%H:%M").to_string());
        for (text, expected) in [
            ("5", "05:00"),
            ("1830", "18:30"),
            ("6 pm", "18:00"),
            ("6.30pm", "18:30"),
            ("12am", "00:00"),
            ("noon", "12:00"),
        ] {
            assert_eq!(time(text).as_deref(), Some(expected), "{text}");
        }
        assert_eq!(time("25"), None);
        assert_eq!(time("late"), None);
    }
}
