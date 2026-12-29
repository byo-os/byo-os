//! Days as people write them: `today`, `last week`, `march 2025`, `2026-12-01..2026-12-24` or `<7d`.

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};

/// From a day to the one before another. Without one of them, it has no end there.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Days {
    pub from: Option<Date>,
    pub to: Option<Date>,
}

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

fn days(from: Date, to: Option<Date>) -> Option<Days> {
    Some(Days {
        from: Some(from),
        to: Some(to?),
    })
}

fn after(day: Date, count: i64) -> Option<Date> {
    day.checked_add(count.days()).ok()
}

fn month(first: Date, count: i64) -> Option<Date> {
    first.checked_add(count.months()).ok()
}

/// The first day of the week that a day is in
fn week_of(day: Date, first: Weekday) -> Option<Date> {
    let back = day.weekday().since(first);
    after(day, -i64::from(back))
}

fn name_of_month(word: &str) -> Option<i8> {
    // `mar` is enough, but `m` could be anything.
    let at = MONTHS
        .iter()
        .position(|m| word.len() >= 3 && m.starts_with(word))?;
    i8::try_from(at + 1).ok()
}

fn year(word: &str) -> Option<i16> {
    let is_year = word.len() == 4 && word.bytes().all(|b| b.is_ascii_digit());
    let year = word.parse().ok().filter(|_| is_year);
    year.filter(|y| (1900..=2200).contains(y))
}

/// How many days `7d`, `2w`, `3m` or `1y` are
fn age(word: &str) -> Option<i64> {
    let unit = word.chars().last()?;
    let number: i64 = word[..word.len() - unit.len_utf8()].parse().ok()?;
    let days = match unit {
        'd' => 1,
        'w' => 7,
        'm' => 30,
        'y' => 365,
        _ => return None,
    };
    (0..=100_000)
        .contains(&number)
        .then(|| (number * days).min(100_000))
}

/// One day, month, year or something like `last week`, in small letters
fn named(text: &str, today: Date, first: Weekday) -> Option<Days> {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|w| !w.is_empty())
        .collect();
    let week = || week_of(today, first);
    let this_month = today.first_of_month();
    let this_year = today.first_of_year();
    match words[..] {
        ["today"] => days(today, after(today, 1)),
        ["yesterday"] => days(after(today, -1)?, Some(today)),
        ["tomorrow"] => days(after(today, 1)?, after(today, 2)),
        ["this", "week"] => days(week()?, after(week()?, 7)),
        ["last", "week"] => days(after(week()?, -7)?, week()),
        ["next", "week"] => days(after(week()?, 7)?, after(week()?, 14)),
        ["this", "month"] => days(this_month, month(this_month, 1)),
        ["last", "month"] => days(month(this_month, -1)?, Some(this_month)),
        ["this", "year"] => days(this_year, month(this_year, 12)),
        ["last", "year"] => days(month(this_year, -12)?, Some(this_year)),
        [one] => {
            if let Some(year) = year(one) {
                let start = Date::new(year, 1, 1).ok()?;
                return days(start, month(start, 12));
            }
            // The last one that there was
            let number = name_of_month(one)?;
            let start = Date::new(today.year(), number, 1).ok()?;
            let start = if start > today {
                month(start, -12)?
            } else {
                start
            };
            days(start, month(start, 1))
        }
        [a, b] => {
            let (number, year) = match (name_of_month(a), year(b)) {
                (Some(number), Some(year)) => (number, year),
                // 2025-03
                _ => (b.parse().ok().filter(|_| b.len() <= 2)?, year(a)?),
            };
            let start = Date::new(year, number, 1).ok()?;
            days(start, month(start, 1))
        }
        [a, b, c] => {
            let day = Date::new(year(a)?, b.parse().ok()?, c.parse().ok()?).ok()?;
            days(day, after(day, 1))
        }
        _ => None,
    }
}

/// `first` is the day that weeks begin with.
pub fn parse(text: &str, today: Date, first: Weekday) -> Option<Days> {
    let text = text.trim().to_lowercase();
    if text.len() > 60 {
        return None;
    }
    if let Some((from, to)) = text.split_once("..") {
        let one = |text: &str| match text.trim() {
            "" => Some(Days::default()),
            text => named(text, today, first),
        };
        let (from, to) = (one(from)?, one(to)?);
        let found = Days {
            from: from.from,
            to: to.to,
        };
        return (found != Days::default()).then_some(found);
    }
    let (sign, rest) = match text.strip_prefix(['<', '>']) {
        Some(rest) => (text.chars().next(), rest.trim_start_matches('=').trim()),
        None => (None, text.as_str()),
    };
    let Some(sign) = sign else {
        return named(rest, today, first);
    };
    // `<7d` is less than a week old, but `<2025` is before that year.
    if let Some(age) = age(rest) {
        let day = after(today, -age)?;
        return Some(match sign {
            '<' => Days {
                from: Some(day),
                to: None,
            },
            _ => Days {
                from: None,
                to: Some(day),
            },
        });
    }
    let found = named(rest, today, first)?;
    Some(match sign {
        '<' => Days {
            from: None,
            to: found.from,
        },
        _ => Days {
            from: found.to,
            to: None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> String {
        // A Tuesday
        let today = Date::new(2026, 12, 29).unwrap();
        let show = |day: Option<Date>| day.map(|d| d.to_string()).unwrap_or_default();
        match parse(text, today, Weekday::Monday) {
            Some(days) => format!("{}..{}", show(days.from), show(days.to)),
            None => "nothing".into(),
        }
    }

    #[test]
    fn as_people_write_them() {
        for (text, days) in [
            ("today", "2026-12-29..2026-12-30"),
            ("Yesterday", "2026-12-28..2026-12-29"),
            ("last week", "2026-12-21..2026-12-28"),
            ("last-week", "2026-12-21..2026-12-28"),
            ("this month", "2026-12-01..2027-01-01"),
            ("last year", "2025-01-01..2026-01-01"),
            ("2025", "2025-01-01..2026-01-01"),
            ("march 2025", "2025-03-01..2025-04-01"),
            ("mar", "2026-03-01..2026-04-01"),
            ("2025-03", "2025-03-01..2025-04-01"),
            ("2026-12-01..2026-12-24", "2026-12-01..2026-12-25"),
            ("2025..", "2025-01-01.."),
            ("<7d", "2026-12-22.."),
            (">1y", "..2025-12-29"),
            ("<2025", "..2025-01-01"),
            (">2025", "2026-01-01.."),
        ] {
            assert_eq!(found(text), days, "{text}");
        }
    }

    #[test]
    fn what_is_no_date() {
        for text in [
            "",
            "..",
            "<",
            "later",
            "2025-13",
            "2025-02-30",
            "99999999999999d",
            "1-2-3-4",
            "ß",
            "<ß",
        ] {
            assert_eq!(found(text), "nothing", "{text}");
        }
    }

    #[test]
    fn weeks_begin_where_people_say() {
        let today = Date::new(2026, 12, 27).unwrap();
        let days = parse("this week", today, Weekday::Sunday).unwrap();
        assert_eq!(days.from, Some(today));
        let days = parse("this week", today, Weekday::Monday).unwrap();
        assert_eq!(days.from, Date::new(2026, 12, 21).ok());
    }
}
