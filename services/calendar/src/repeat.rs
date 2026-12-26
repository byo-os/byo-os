//! When something happens that repeats: `RRULE`.
//!
//! All of it is on the clock of where the event is, so that a meeting at 9 stays at 9 when the
//! clocks change.

use jiff::civil::{Date, DateTime, Weekday};
use jiff::{Span, ToSpan};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Every {
    Day,
    Week,
    Month,
    Year,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub every: Every,
    pub interval: i64,
    pub count: Option<usize>,
    /// The last time that it may be, on the clock of the event
    pub until: Option<DateTime>,
    /// With which of them it is in the month or year: 0 for all, and -1 for the last one
    days: Vec<(i16, Weekday)>,
    month_days: Vec<i16>,
    year_days: Vec<i16>,
    weeks: Vec<i16>,
    months: Vec<i8>,
    positions: Vec<i16>,
    starts_on: Weekday,
}

fn weekday(name: &str) -> Option<Weekday> {
    Some(match name {
        "MO" => Weekday::Monday,
        "TU" => Weekday::Tuesday,
        "WE" => Weekday::Wednesday,
        "TH" => Weekday::Thursday,
        "FR" => Weekday::Friday,
        "SA" => Weekday::Saturday,
        "SU" => Weekday::Sunday,
        _ => return None,
    })
}

fn numbers<T: std::str::FromStr>(value: &str) -> Vec<T> {
    let all = value.split(',');
    all.filter_map(|v| v.trim().trim_start_matches('+').parse().ok())
        .collect()
}

/// The `n`th of the sorted ones, from the end if it is negative
fn nth<T: Copy>(all: &[T], n: i16) -> Option<T> {
    let at = match n {
        0 => return None,
        1.. => n as usize - 1,
        _ => all.len().checked_sub(n.unsigned_abs() as usize)?,
    };
    all.get(at).copied()
}

/// Rules that never fit, such as the 30th of February, are given up after so many tries.
const TRIES: usize = 2000;

impl Rule {
    /// `until` is given to `clock` to make it that of the event.
    pub fn parse(text: &str, clock: impl Fn(&str) -> Option<DateTime>) -> Option<Self> {
        let mut rule = Self {
            every: Every::Day,
            interval: 1,
            count: None,
            until: None,
            days: Vec::new(),
            month_days: Vec::new(),
            year_days: Vec::new(),
            weeks: Vec::new(),
            months: Vec::new(),
            positions: Vec::new(),
            starts_on: Weekday::Monday,
        };
        let mut is_known = false;
        for part in text.split(';') {
            let Some((name, value)) = part.split_once('=') else {
                continue;
            };
            let value = value.trim().to_ascii_uppercase();
            match name.trim().to_ascii_uppercase().as_str() {
                "FREQ" => {
                    is_known = true;
                    rule.every = match value.as_str() {
                        "DAILY" => Every::Day,
                        "WEEKLY" => Every::Week,
                        "MONTHLY" => Every::Month,
                        "YEARLY" => Every::Year,
                        // Nobody has appointments every hour.
                        _ => return None,
                    }
                }
                "INTERVAL" => {
                    rule.interval = value.parse().ok().filter(|i| (1..10_000).contains(i))?
                }
                "COUNT" => rule.count = Some(value.parse().ok()?),
                "UNTIL" => rule.until = Some(clock(&value)?),
                "BYDAY" => {
                    let days = value.split(',').filter_map(|day| {
                        let day = day.trim();
                        let (n, name) = day.split_at_checked(day.len().checked_sub(2)?)?;
                        let n = n.trim_start_matches('+');
                        Some((n.parse().unwrap_or(0), weekday(name)?))
                    });
                    rule.days = days.collect();
                }
                "BYMONTHDAY" => rule.month_days = numbers(&value),
                "BYYEARDAY" => rule.year_days = numbers(&value),
                "BYWEEKNO" => rule.weeks = numbers(&value),
                "BYMONTH" => rule.months = numbers(&value),
                "BYSETPOS" => rule.positions = numbers(&value),
                "WKST" => rule.starts_on = weekday(&value)?,
                _ => {}
            }
        }
        is_known.then_some(rule)
    }

    /// The days of a month or year, of which `days` are numbered if they are to be
    fn weekdays(&self, from: Date, to: Date) -> Vec<Date> {
        let mut found = Vec::new();
        for (n, day) in &self.days {
            let ahead = i64::from(from.weekday().until(*day));
            let first = from.checked_add(ahead.days()).ok();
            let mut all = Vec::new();
            let mut next = first.filter(|d| *d <= to);
            while let Some(day) = next {
                all.push(day);
                next = day.checked_add(7.days()).ok().filter(|d| *d <= to);
            }
            match n {
                0 => found.extend(all),
                n => found.extend(nth(&all, *n)),
            }
        }
        found
    }

    fn in_month(&self, month: Date, start: Date) -> Vec<Date> {
        let (first, last) = (month.first_of_month(), month.last_of_month());
        let by_number = |n: i16| {
            let all: Vec<i8> = (1..=last.day()).collect();
            nth(&all, n).and_then(|d| Date::new(first.year(), first.month(), d).ok())
        };
        match (self.month_days.is_empty(), self.days.is_empty()) {
            (true, true) => by_number(start.day().into()).into_iter().collect(),
            (true, false) => self.weekdays(first, last),
            (false, _) => {
                let days = self.month_days.iter().filter_map(|n| by_number(*n));
                days.filter(|d| self.is_day(*d)).collect()
            }
        }
    }

    fn is_day(&self, date: Date) -> bool {
        self.days.is_empty() || self.days.iter().any(|(_, day)| *day == date.weekday())
    }

    fn is_month(&self, date: Date) -> bool {
        self.months.is_empty() || self.months.contains(&date.month())
    }

    /// The day that a day, week, month or year begins with, so many of them after the first one
    fn period(&self, start: Date, n: i64) -> Option<Date> {
        let n = n.checked_mul(self.interval)?;
        let (from, span) = match self.every {
            Every::Day => (start, Span::new().try_days(n)),
            Every::Week => (self.week(start)?, Span::new().try_weeks(n)),
            Every::Month => (start.first_of_month(), Span::new().try_months(n)),
            Every::Year => (start.first_of_year(), Span::new().try_years(n)),
        };
        from.checked_add(span.ok()?).ok()
    }

    fn week(&self, date: Date) -> Option<Date> {
        let back = i64::from(self.starts_on.until(date.weekday()));
        date.checked_sub(back.days()).ok()
    }

    /// All days in one of these
    fn days_in(&self, from: Date, start: Date) -> Vec<Date> {
        let mut days = match self.every {
            Every::Day => {
                let is_number = |n: &i16| {
                    let day = i16::from(from.day());
                    *n == day || *n == day - i16::from(from.days_in_month()) - 1
                };
                let fits = self.month_days.is_empty() || self.month_days.iter().any(is_number);
                match fits && self.is_day(from) {
                    true => vec![from],
                    false => Vec::new(),
                }
            }
            Every::Week => {
                let own = [(0, start.weekday())];
                let days = if self.days.is_empty() {
                    &own[..]
                } else {
                    &self.days
                };
                let ahead = days
                    .iter()
                    .map(|(_, d)| i64::from(self.starts_on.until(*d)));
                ahead
                    .filter_map(|n| from.checked_add(n.days()).ok())
                    .collect()
            }
            Every::Month => self.in_month(from, start),
            Every::Year => self.in_year(from, start),
        };
        days.retain(|d| self.is_month(*d));
        days.sort_unstable();
        days.dedup();
        if !self.positions.is_empty() {
            let chosen = self.positions.iter().filter_map(|n| nth(&days, *n));
            let mut chosen: Vec<_> = chosen.collect();
            chosen.sort_unstable();
            chosen.dedup();
            return chosen;
        }
        days
    }

    fn in_year(&self, year: Date, start: Date) -> Vec<Date> {
        let last = year.last_of_year();
        if !self.year_days.is_empty() {
            let count = year.days_in_year();
            let days = self.year_days.iter().filter_map(|n| {
                let n = if *n < 0 { count + 1 + n } else { *n };
                let is_there = (1..=count).contains(&n);
                year.checked_add(i64::from(n - 1).days())
                    .ok()
                    .filter(|_| is_there)
            });
            return days.filter(|d| self.is_day(*d)).collect();
        }
        if !self.weeks.is_empty() {
            // The first has at least four days in this year, so the 4th of January is in it.
            let Some(first) = year.checked_add(3.days()).ok().and_then(|d| self.week(d)) else {
                return Vec::new();
            };
            let mut days = Vec::new();
            for n in &self.weeks {
                let next = Date::new(year.year() + 1, 1, 4)
                    .ok()
                    .and_then(|d| self.week(d));
                let count = next.map_or(52, |next| (next - first).get_days() / 7);
                let n = i32::from(*n);
                let n = if n < 0 { count + 1 + n } else { n };
                let own = [(0, start.weekday())];
                let which = if self.days.is_empty() {
                    &own[..]
                } else {
                    &self.days
                };
                for (_, day) in which.iter().filter(|_| (1..=count).contains(&n)) {
                    let ahead = i64::from(n - 1) * 7 + i64::from(self.starts_on.until(*day));
                    days.extend(first.checked_add(ahead.days()).ok());
                }
            }
            return days;
        }
        let months: Vec<i8> = match (self.months.is_empty(), self.month_days.is_empty()) {
            (false, _) => self.months.clone(),
            (true, false) => (1..=12).collect(),
            // Such as the last Friday of the year
            (true, true) if !self.days.is_empty() => return self.weekdays(year, last),
            (true, true) => vec![start.month()],
        };
        let months = months
            .iter()
            .filter_map(|m| Date::new(year.year(), *m, 1).ok());
        months.flat_map(|m| self.in_month(m, start)).collect()
    }

    /// When it is, from `from` until before `to`, in order. `most` is a limit for broken rules.
    pub fn times(
        &self,
        start: DateTime,
        from: DateTime,
        to: DateTime,
        most: usize,
    ) -> Vec<DateTime> {
        let day = start.date();
        let mut n = 0;
        if self.count.is_none() && from > start {
            // Nothing before that has to be counted.
            let days = i64::from((from.date() - day).get_days());
            let length = match self.every {
                Every::Day => 1,
                Every::Week => 7,
                Every::Month => 31,
                Every::Year => 366,
            };
            n = (days / length / self.interval - 1).max(0);
        }
        let mut found = Vec::new();
        let (mut counted, mut tries) = (0, 0);
        // The first one counts even if the rule doesn't fit it.
        if n == 0 {
            counted = 1;
            if start >= from && start < to {
                found.push(start);
            }
        }
        while let Some(period) = self.period(day, n) {
            n += 1;
            tries += 1;
            if tries > TRIES || period.to_datetime(start.time()) >= to && period > day {
                break;
            }
            for day in self.days_in(period, day) {
                let time = day.to_datetime(start.time());
                if time <= start {
                    continue;
                }
                let is_over = self.until.is_some_and(|until| time > until)
                    || self.count.is_some_and(|count| counted >= count)
                    || time >= to;
                if is_over {
                    return found;
                }
                (counted, tries) = (counted + 1, 0);
                if time >= from {
                    found.push(time);
                    if found.len() >= most {
                        return found;
                    }
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The days on which it is, from the start on
    #[track_caller]
    fn check(rule: &str, start: &str, expected: &str) {
        let start: DateTime = start.parse().unwrap();
        let rule = Rule::parse(rule, |t| DateTime::strptime("%Y%m%dT%H%M%SZ", t).ok());
        let count = expected.split(' ').count();
        let end = start.checked_add(200.years()).unwrap();
        let days = rule.unwrap().times(start, start, end, count + 1);
        let days: Vec<_> = days
            .iter()
            .map(|d| d.strftime("%y%m%d").to_string())
            .collect();
        let has_more = expected.ends_with('…');
        let days = &days[..if has_more { count - 1 } else { days.len() }];
        assert_eq!(days.join(" "), expected.trim_end_matches(" …"));
    }

    #[test]
    fn from_the_standard() {
        // Most are examples in RFC 5545.
        let t = "1997-09-02T09:00";
        check("FREQ=DAILY;COUNT=3", t, "970902 970903 970904");
        check(
            "FREQ=DAILY;INTERVAL=10;COUNT=5",
            t,
            "970902 970912 970922 971002 971012",
        );
        check(
            "FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=TU,TH;COUNT=5",
            t,
            "970902 970904 970916 970918 970930",
        );
        check(
            "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO",
            "1997-08-05T09:00",
            "970805 970810 970819 970824",
        );
        check(
            "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU",
            "1997-08-05T09:00",
            "970805 970817 970819 970831",
        );
        check(
            "FREQ=WEEKLY;UNTIL=19970916T090000Z",
            t,
            "970902 970909 970916",
        );
        check(
            "FREQ=MONTHLY;COUNT=3;BYDAY=1FR",
            "1997-09-05T09:00",
            "970905 971003 971107",
        );
        check(
            "FREQ=MONTHLY;COUNT=3;BYDAY=-2MO",
            "1997-09-22T09:00",
            "970922 971020 971117",
        );
        check(
            "FREQ=MONTHLY;BYMONTHDAY=-3",
            "1997-09-28T09:00",
            "970928 971029 971128 971229 980129 980226 …",
        );
        check(
            "FREQ=MONTHLY;BYDAY=FR;BYMONTHDAY=13",
            "1998-02-13T09:00",
            "980213 980313 981113 990813 001013 …",
        );
        check(
            "FREQ=MONTHLY;BYDAY=TU,WE,TH;BYSETPOS=3;COUNT=3",
            "1997-09-04T09:00",
            "970904 971007 971106",
        );
        check(
            "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-2",
            "1997-09-29T09:00",
            "970929 971030 971127 971230 …",
        );
        check(
            "FREQ=MONTHLY",
            "2026-01-31T09:00",
            "260131 260331 260531 260731 …",
        );
        check(
            "FREQ=YEARLY;COUNT=4;BYMONTH=6,7",
            "1997-06-10T09:00",
            "970610 970710 980610 980710",
        );
        check(
            "FREQ=YEARLY;INTERVAL=3;COUNT=4;BYYEARDAY=1,100,200",
            "1997-01-01T09:00",
            "970101 970410 970719 000101",
        );
        check(
            "FREQ=YEARLY;BYDAY=20MO",
            "1997-05-19T09:00",
            "970519 980518 990517 …",
        );
        check(
            "FREQ=YEARLY;BYWEEKNO=20;BYDAY=MO",
            "1997-05-12T09:00",
            "970512 980511 990517 …",
        );
        check(
            "FREQ=YEARLY;BYDAY=TH;BYMONTH=3",
            "1997-03-13T09:00",
            "970313 970320 970327 980305 …",
        );
        check(
            "FREQ=YEARLY;INTERVAL=4;BYMONTH=11;BYDAY=TU;BYMONTHDAY=2,3,4,5,6,7,8",
            "1996-11-05T09:00",
            "961105 001107 041102 …",
        );
        check("FREQ=YEARLY", "2024-02-29T09:00", "240229 280229 320229 …");
        check("FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30", t, "970902");
        assert!(Rule::parse("FREQ=HOURLY", |_| None).is_none());
        assert!(Rule::parse("COUNT=1", |_| None).is_none());
    }

    #[test]
    fn only_a_part_of_them() {
        let time = |t: &str| t.parse::<DateTime>().unwrap();
        for rule in [
            "FREQ=DAILY",
            "FREQ=WEEKLY;INTERVAL=3;BYDAY=MO,FR",
            "FREQ=MONTHLY;BYDAY=2TU",
            "FREQ=YEARLY",
        ] {
            let rule = Rule::parse(rule, |_| None).unwrap();
            let start = time("1980-03-05T10:00");
            let (from, to) = (time("2026-01-01T00:00"), time("2027-01-01T00:00"));
            let mut all = rule.times(start, start, to, usize::MAX);
            all.retain(|t| *t >= from);
            assert_eq!(rule.times(start, from, to, usize::MAX), all);
            assert!(!all.is_empty());
        }
    }
}
