//! Where events are: next to each other in a week, and below each other in a month.

use jiff::ToSpan;
use jiff::civil::{Date, DateTime, Weekday};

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
    let start = from.to_datetime(jiff::civil::Time::MIN);
    start
        .checked_add(i64::from(minutes).minutes())
        .unwrap_or(start)
}

impl Event {
    /// The last day that it is on
    pub fn last(&self) -> Date {
        let is_midnight = self.end.time() == jiff::civil::Time::MIN && self.end > self.start;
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

pub fn week_of(date: Date, first: Weekday) -> Date {
    let back = i32::from(first.until(date.weekday()));
    plus(date, -back)
}

/// The first day of six weeks with the whole month in them
pub fn month_of(date: Date, first: Weekday) -> Date {
    week_of(date.first_of_month(), first)
}

/// The rows of things that each go from one column to another, both with them
pub fn lanes(items: &[(i32, i32)]) -> Vec<usize> {
    let mut rows: Vec<Vec<(i32, i32)>> = Vec::new();
    let found = items.iter().map(|(from, to)| {
        let is_free = |row: &Vec<(i32, i32)>| row.iter().all(|(a, b)| to < a || from > b);
        let at = rows.iter().position(is_free).unwrap_or(rows.len());
        if at == rows.len() {
            rows.push(Vec::new());
        }
        rows[at].push((*from, *to));
        at
    });
    found.collect()
}

/// For things with a start and end, in the order of when they start: which column each is in, and how
/// many there are
pub fn columns(items: &[(i32, i32)]) -> Vec<(usize, usize)> {
    let mut found: Vec<(usize, usize)> = Vec::new();
    // Those that are next to each other, directly or through others
    let mut group = 0;
    let mut ends: Vec<i32> = Vec::new();
    for (i, (from, to)) in items.iter().enumerate() {
        if ends.iter().all(|end| end <= from) {
            let count = ends.len();
            found[group..].iter_mut().for_each(|f| f.1 = count);
            group = i;
            ends.clear();
        }
        let at = ends
            .iter()
            .position(|end| end <= from)
            .unwrap_or(ends.len());
        if at == ends.len() {
            ends.push(0);
        }
        ends[at] = *to;
        found.push((at, 0));
    }
    let count = ends.len();
    found[group..].iter_mut().for_each(|f| f.1 = count);
    found
}

/// Where an event is drawn
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// Its number
    pub event: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Shown {
    pub fn has(&self, x: f64, y: f64) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }
}

/// The height of a line in a month, or above the hours
pub const LINE: f64 = 22.0;

/// The bars in some days, the first at the top
pub fn bars(events: &[Event], from: Date, days: i32, width: f64) -> (Vec<Shown>, usize) {
    let shown = |e: &Event| {
        let first = days_between(from, e.start.date()).max(0);
        let last = days_between(from, e.last()).min(days - 1);
        (e.is_bar() && first <= last).then_some((first, last))
    };
    let which = events.iter().enumerate();
    let which: Vec<_> = which.filter_map(|(i, e)| Some((i, shown(e)?))).collect();
    let rows = lanes(&which.iter().map(|w| w.1).collect::<Vec<_>>());
    let column = width / f64::from(days);
    let all = which
        .iter()
        .zip(&rows)
        .map(|((event, (first, last)), row)| Shown {
            event: *event,
            x: f64::from(*first) * column + 1.0,
            y: *row as f64 * LINE + 2.0,
            width: f64::from(last - first + 1) * column - 4.0,
            height: LINE - 2.0,
        });
    (all.collect(), rows.iter().max().map_or(0, |r| r + 1))
}

/// The height of an hour
pub const HOUR: f64 = 48.0;

/// Shorter ones couldn't be seen.
const SHORTEST: i32 = 25;

/// Those with an hour, in columns of days
pub fn hours(events: &[Event], from: Date, days: i32, width: f64) -> Vec<Shown> {
    let column = width / f64::from(days);
    let mut all = Vec::new();
    for day in 0..days {
        let on = |e: &Event| {
            let start = minutes(from, e.start) - day * 1440;
            let end = (minutes(from, e.end) - day * 1440).max(start + SHORTEST);
            let is_there = !e.is_bar() && start < 1440 && end > 0;
            // The rest of one that began yesterday, but not its last moment
            let is_there = is_there && (start >= 0 || minutes(from, e.end) > day * 1440);
            is_there.then_some((start.max(0), end.min(1440)))
        };
        let which = events.iter().enumerate();
        let which: Vec<_> = which.filter_map(|(i, e)| Some((i, on(e)?))).collect();
        let places = columns(&which.iter().map(|w| w.1).collect::<Vec<_>>());
        for ((event, (start, end)), (at, count)) in which.into_iter().zip(places) {
            let one = (column - 6.0) / count as f64;
            all.push(Shown {
                event,
                x: f64::from(day) * column + 1.0 + at as f64 * one,
                y: f64::from(start) / 60.0 * HOUR + 1.0,
                width: one - 1.0,
                height: f64::from(end - start) / 60.0 * HOUR - 2.0,
            });
        }
    }
    all
}

/// A week of a month: its events, and how many more there are on each day
pub fn week(events: &[Event], from: Date, width: f64, rows: usize) -> (Vec<Shown>, [usize; 7]) {
    let mut which: Vec<_> = events
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let last = if e.is_bar() { e.last() } else { e.start.date() };
            let first = days_between(from, e.start.date()).max(0);
            let last = days_between(from, last).min(6);
            (first <= last).then_some((i, (first, last)))
        })
        .collect();
    which.sort_by_key(|(i, _)| !events[*i].is_bar());
    let lines = lanes(&which.iter().map(|w| w.1).collect::<Vec<_>>());
    let days = |(first, last): (i32, i32)| first as usize..=last as usize;
    let mut has_more = [false; 7];
    for ((_, range), line) in which.iter().zip(&lines) {
        if *line >= rows {
            has_more[days(*range)].fill(true);
        }
    }
    let mut more = [0; 7];
    let mut shown = Vec::new();
    for ((event, range), line) in which.iter().zip(&lines) {
        // The last line says how many more there are.
        let is_last = *line + 1 >= rows;
        if is_last && days(*range).any(|d| has_more[d]) {
            days(*range).for_each(|d| more[d] += 1);
            continue;
        }
        let column = width / 7.0;
        shown.push(Shown {
            event: *event,
            x: f64::from(range.0) * column + 2.0,
            y: *line as f64 * LINE,
            width: f64::from(range.1 - range.0 + 1) * column - 5.0,
            height: LINE - 2.0,
        });
    }
    (shown, more)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(start: &str, end: &str) -> Event {
        let is_all_day = !start.contains('T');
        let time = |t: &str| match is_all_day {
            true => t
                .parse::<Date>()
                .unwrap()
                .to_datetime(jiff::civil::Time::MIN),
            false => t.parse().unwrap(),
        };
        Event {
            id: start.into(),
            at: String::new(),
            calendar: String::new(),
            title: String::new(),
            place: String::new(),
            start: time(start),
            end: time(end),
            is_all_day,
        }
    }

    #[test]
    fn next_to_each_other() {
        assert_eq!(
            columns(&[(0, 60), (30, 90), (60, 120), (120, 150)]),
            [(0, 2), (1, 2), (0, 2), (0, 1)]
        );
        assert_eq!(columns(&[]), []);
        assert_eq!(lanes(&[(0, 2), (1, 1), (3, 5), (2, 3)]), [0, 1, 0, 1]);
    }

    #[test]
    fn a_week() {
        let from: Date = "2026-12-21".parse().unwrap();
        let events = [
            event("2026-12-20", "2026-12-23"),
            event("2026-12-22T09:00", "2026-12-22T10:00"),
            event("2026-12-22T23:00", "2026-12-23T01:00"),
            event("2026-12-24T18:00", "2026-12-24T18:00"),
        ];
        let (above, rows) = bars(&events, from, 7, 700.0);
        assert_eq!((above.len(), rows, above[0].width), (1, 1, 196.0));
        let all = hours(&events, from, 7, 700.0);
        let which: Vec<_> = all.iter().map(|s| (s.event, s.x, s.y)).collect();
        assert_eq!(
            which,
            [
                (1, 101.0, 433.0),
                (2, 101.0, 1105.0),
                (2, 201.0, 1.0),
                (3, 301.0, 865.0)
            ]
        );
        // With one line left on the 22nd, for how many there are
        let (shown, more) = week(&events, from, 700.0, 2);
        assert_eq!(more, [0, 2, 0, 0, 0, 0, 0]);
        assert_eq!(shown.iter().map(|s| s.event).collect::<Vec<_>>(), [0, 3]);
        assert_eq!(week(&events, from, 700.0, 3).1, [0; 7]);
    }
}
