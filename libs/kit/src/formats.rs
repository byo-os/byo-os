//! How times, dates and temperatures are written where someone lives.
//!
//! `byo-settings` decides that, from the domain `region` and what the system says, and has it in the object `region`. Who
//! wants to follow it calls [`observe`] once, and [`shown`] for each format, which is written in the usual form:
//!
//! ```ignore
//! time.strftime(&formats::shown("%-d %B %Y at %H:%M")) // “December 27, 2026 at 2:05 PM” in the US
//! ```
//!
//! [`crate::input::read`] listens to the object, so nobody else has to. Whoever wants to draw again when it changes gets
//! it like any other.

use std::sync::{OnceLock, RwLock};

use byo::{Command, Prop};
use jiff::civil::Weekday;

use crate::dates::first_day_in;
use crate::out::{SharedOut, val};
use crate::props::get;

pub const OBSERVED: &str = "region";

/// Only this one counts, as anyone can make objects.
const OWNER: &str = "settings:";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Units {
    Metric,
    /// Everything in miles, feet and pounds
    Us,
    /// Miles, but kilograms
    Uk,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Formats {
    /// With AM and PM
    pub has_12_hours: bool,
    /// December 27 instead of 27 December
    pub is_month_first: bool,
    pub first_day: Weekday,
    pub is_fahrenheit: bool,
    pub units: Units,
}

/// As it is as long as nobody has said anything else
const PLAIN: Formats = Formats {
    has_12_hours: false,
    is_month_first: false,
    first_day: Weekday::Monday,
    is_fahrenheit: false,
    units: Units::Metric,
};

/// The props of the object, and what they mean
static HEARD: RwLock<(Vec<Prop>, Option<Formats>)> = RwLock::new((Vec::new(), None));

/// The country in a locale such as `pt_PT.UTF-8` or `pt-PT`, or nothing
pub fn country_of(locale: &str) -> String {
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let parts = name.split(['_', '-']).skip(1);
    // There can be a script before it, as in `zh_Hant_TW`.
    let mut countries =
        parts.filter(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic()));
    countries.next().unwrap_or_default().to_ascii_uppercase()
}

impl Formats {
    /// What is usual in a country
    pub fn of_country(country: &str) -> Self {
        const HOURS: [&str; 26] = [
            "US", "CA", "AU", "NZ", "IN", "PK", "BD", "LK", "PH", "MY", "SG", "HK", "TW", "KR",
            "EG", "SA", "AE", "JO", "KW", "QA", "BH", "OM", "CO", "VE", "PR", "GR",
        ];
        const MONTHS: [&str; 8] = ["US", "CA", "PH", "PR", "BZ", "FM", "PW", "GU"];
        const FAHRENHEIT: [&str; 9] = ["US", "LR", "BS", "BZ", "KY", "PW", "FM", "MH", "PR"];
        let is_fahrenheit = FAHRENHEIT.contains(&country);
        Self {
            has_12_hours: HOURS.contains(&country),
            is_month_first: MONTHS.contains(&country),
            first_day: first_day_in(country),
            is_fahrenheit,
            units: match country {
                "GB" => Units::Uk,
                _ if is_fahrenheit => Units::Us,
                _ => Units::Metric,
            },
        }
    }

    /// What someone has chosen in the domain `region`. All else is as in the country of `locale`, or as `system` says.
    pub fn choose(chosen: &[Prop], system: &System) -> (String, Self) {
        let of = |name| get(chosen, name).unwrap_or("auto");
        let country = match of("locale") {
            "auto" | "" => country_of(&system.locale),
            locale => country_of(locale),
        };
        let mut formats = Self::of_country(&country);
        match of("clock") {
            "12" => formats.has_12_hours = true,
            "24" => formats.has_12_hours = false,
            _ if of("locale") == "auto" => {
                formats.has_12_hours = system.has_12_hours.unwrap_or(formats.has_12_hours);
            }
            _ => {}
        }
        match of("date") {
            "month-first" => formats.is_month_first = true,
            "day-first" => formats.is_month_first = false,
            _ => {}
        }
        match of("temperature") {
            "c" => formats.is_fahrenheit = false,
            "f" => formats.is_fahrenheit = true,
            _ => {}
        }
        match of("units") {
            "metric" => formats.units = Units::Metric,
            "us" => formats.units = Units::Us,
            "uk" => formats.units = Units::Uk,
            _ => {}
        }
        (country, formats)
    }

    /// The props of the `region` object
    pub fn props(&self, country: &str) -> Vec<Prop> {
        let first = match self.first_day {
            Weekday::Sunday => "sunday",
            Weekday::Saturday => "saturday",
            _ => "monday",
        };
        let units = match self.units {
            Units::Metric => "metric",
            Units::Us => "us",
            Units::Uk => "uk",
        };
        let date = if self.is_month_first {
            "month-first"
        } else {
            "day-first"
        };
        vec![
            val("country", country),
            val("clock", if self.has_12_hours { "12" } else { "24" }),
            val("date", date),
            val("first-day", first),
            val("temperature", if self.is_fahrenheit { "f" } else { "c" }),
            val("units", units),
        ]
    }

    pub fn read(props: &[Prop]) -> Self {
        Self {
            has_12_hours: get(props, "clock") == Some("12"),
            is_month_first: get(props, "date") == Some("month-first"),
            first_day: match get(props, "first-day") {
                Some("sunday") => Weekday::Sunday,
                Some("saturday") => Weekday::Saturday,
                _ => Weekday::Monday,
            },
            is_fahrenheit: get(props, "temperature") == Some("f"),
            units: match get(props, "units") {
                Some("us") => Units::Us,
                Some("uk") => Units::Uk,
                _ => Units::Metric,
            },
        }
    }

    /// A format for `strftime` in the form that these want. `usual` has days before months, as in `%-d %B %Y`, and `%H:%M`.
    pub fn apply(&self, usual: &str) -> String {
        let mut format = usual.to_owned();
        if self.is_month_first {
            for month in ["%B", "%b"] {
                format = format.replace(&format!("%-d {month} %Y"), &format!("{month} %-d, %Y"));
                format = format.replace(&format!("%-d {month}"), &format!("{month} %-d"));
            }
        }
        if self.has_12_hours {
            format = format.replace("%H:%M:%S", "%-I:%M:%S %p");
            format = format.replace("%H:%M", "%-I:%M %p");
        }
        format
    }
}

/// What the system says about where someone lives
#[derive(Debug, Clone, Default, PartialEq)]
pub struct System {
    pub locale: String,
    /// If that isn't as usual there
    pub has_12_hours: Option<bool>,
}

/// It doesn't change while a program runs.
pub fn system() -> &'static System {
    static SYSTEM: OnceLock<System> = OnceLock::new();
    SYSTEM.get_or_init(|| {
        let names = ["LC_ALL", "LC_TIME", "LANG"].map(std::env::var);
        let mut set = names.into_iter().flatten();
        let locale = set.find(|l| !l.is_empty()).unwrap_or_default();
        of_system(locale)
    })
}

#[cfg(not(target_os = "macos"))]
fn of_system(locale: String) -> System {
    System {
        locale,
        has_12_hours: None,
    }
}

/// Apps don't get variables there, and people choose this in System Settings.
#[cfg(target_os = "macos")]
fn of_system(locale: String) -> System {
    use std::time::Duration;

    use crate::programs;
    let read = |key: &str| {
        let mut defaults = std::process::Command::new("/usr/bin/defaults");
        let answer = programs::ask(defaults.args(["read", "-g", key]), Duration::from_secs(5))?;
        Some(answer.trim().to_owned()).filter(|t| !t.is_empty())
    };
    let is_on = |key| read(key).is_some_and(|v| v == "1");
    let has_12_hours = match (
        is_on("AppleICUForce24HourTime"),
        is_on("AppleICUForce12HourTime"),
    ) {
        (true, _) => Some(false),
        (_, true) => Some(true),
        _ => None,
    };
    System {
        locale: read("AppleLocale").unwrap_or(locale),
        has_12_hours,
    }
}

/// Follow what `byo-settings` says.
pub fn observe(out: &SharedOut) {
    out.batch(|em| em.observe(OBSERVED));
}

/// Look for it in what has come in. Only those who don't use [`crate::input::read`] have to do this. Returns whether
/// anything is different.
pub fn hear(commands: &[Command]) -> bool {
    let mut has_changed = false;
    for command in commands {
        let (props, is_new) = match command {
            Command::Upsert { kind, id, props } if kind == OBSERVED && id.starts_with(OWNER) => {
                (props, true)
            }
            Command::Patch { kind, id, props } if kind == OBSERVED && id.starts_with(OWNER) => {
                (props, false)
            }
            _ => continue,
        };
        let Ok(mut heard) = HEARD.write() else {
            continue;
        };
        if is_new {
            heard.0.clear();
        }
        for prop in props {
            heard.0.retain(|p| p.key() != prop.key());
            if !matches!(prop, Prop::Remove { .. }) {
                heard.0.push(prop.clone());
            }
        }
        let new = Some(Formats::read(&heard.0));
        has_changed |= heard.1 != new;
        heard.1 = new;
    }
    has_changed
}

/// Whether there is something about it in what has come in, so that one has to draw again
pub fn is_new(commands: &[Command]) -> bool {
    commands.iter().any(|c| match c {
        Command::Upsert { kind, .. } | Command::Patch { kind, .. } => kind == OBSERVED,
        _ => false,
    })
}

/// What someone has chosen, once that is known
pub fn heard() -> Option<Formats> {
    HEARD.read().ok()?.1
}

pub fn now() -> Formats {
    heard().unwrap_or(PLAIN)
}

/// See [`Formats::apply`].
pub fn shown(usual: &str) -> String {
    now().apply(usual)
}

/// `1 item`, or `3 items`
pub fn count(number: usize, one: &str) -> String {
    match number {
        1 => format!("1 {one}"),
        _ => format!("{number} {one}s"),
    }
}

/// How long ago something was, for the middle of a sentence: `just now`, `5 minutes ago` or `2 years ago`. Both are in seconds
/// since 1970. The clocks of two devices are never quite the same, so what is still to come was just now, too.
pub fn ago(now: i64, then: i64) -> String {
    let (number, what) = match now.saturating_sub(then) {
        ..60 => return "just now".to_owned(),
        s @ 60..3600 => (s / 60, "minute"),
        s @ 3600..86_400 => (s / 3600, "hour"),
        s @ 86_400..2_592_000 => (s / 86_400, "day"),
        s @ 2_592_000..31_536_000 => (s / 2_592_000, "month"),
        s => (s / 31_536_000, "year"),
    };
    format!("{} ago", count(number as usize, what))
}

/// The same text for the start of a line: `Just now`
pub fn capital(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// `Ana`, `Ana and Ben`, or `Ana, Ben and 3 more`, with at most `most` of them. There is one more if only that would be left.
pub fn names(all: &[impl AsRef<str>], most: usize) -> String {
    let shown = if all.len() <= most + 1 {
        all.len()
    } else {
        most
    };
    let mut parts: Vec<String> = all[..shown].iter().map(|n| n.as_ref().to_owned()).collect();
    if shown < all.len() {
        parts.push(format!("{} more", all.len() - shown));
    }
    match parts.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, others)) => format!("{} and {last}", others.join(", ")),
    }
}

/// The first letters of the first and the last name, for those without a picture. `None` if there are no letters.
pub fn initials(name: &str) -> Option<String> {
    let first = |word: &str| word.chars().find(|c| c.is_alphanumeric());
    let mut letters = name.split_whitespace().filter_map(first);
    let one = letters.next()?;
    let both = std::iter::once(one).chain(letters.next_back());
    Some(both.flat_map(char::to_uppercase).collect())
}

/// The size of a file and so on: `1 byte`, `1.5 KB` or `234 MB`. A KB is 1000 bytes, as disks are sold.
pub fn bytes(number: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if number < 1000 {
        return count(number as usize, "byte");
    }
    let mut value = number as f64 / 1000.0;
    let mut unit = 0;
    // What would be rounded to 1000 is in the next one.
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    let digits = usize::from(value < 99.95);
    format!("{value:.digits$} {}", UNITS[unit])
}

/// How much of something is there: `3.1 of 16.0 GB`, with the unit only once if it is the same
pub fn part(done: u64, total: u64) -> String {
    let (done, total) = (bytes(done), bytes(total));
    let done = match (done.split_once(' '), total.split_once(' ')) {
        (Some((number, a)), Some((_, b))) if a == b => number,
        _ => &done,
    };
    format!("{done} of {total}")
}

/// How long something still takes, as people say it. Nobody can know it exactly. `None` if it is too long to say
/// anything.
pub fn left(seconds: f64) -> Option<String> {
    let several = |number: f64, what: &str| format!("{} remaining", count(number as usize, what));
    Some(match seconds {
        s if !s.is_finite() || s > 60.0 * 86400.0 => return None,
        ..5.5 => "a few seconds remaining".to_owned(),
        ..55.0 => several((seconds / 5.0).ceil() * 5.0, "second"),
        ..3300.0 => several((seconds / 60.0).round().max(1.0), "minute"),
        ..86400.0 => {
            let minutes = (seconds / 300.0).round() * 5.0;
            match (minutes / 60.0).floor() {
                hours if minutes % 60.0 == 0.0 => several(hours, "hour"),
                hours => format!("{hours} h {} min remaining", minutes % 60.0),
            }
        }
        _ => several((seconds / 86400.0).round(), "day"),
    })
}

/// How long something is, or where one is in it: `2:03`, or `1:02:03`. That is the same everywhere.
pub fn clock(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn countries() {
        let all = ["pt_PT.UTF-8", "zh_Hant_TW", "en-US", "nb_NO@x", "C", ""].map(country_of);
        assert_eq!(all, ["PT", "TW", "US", "NO", "", ""]);
        let us = Formats::of_country("US");
        assert!(us.has_12_hours && us.is_month_first && us.is_fahrenheit);
        assert_eq!((us.units, us.first_day), (Units::Us, Weekday::Sunday));
        assert_eq!(Formats::of_country(""), PLAIN);
        assert_eq!(Formats::of_country("GB").units, Units::Uk);
    }

    #[test]
    fn lengths() {
        let all = [0, 65, 3599, 3600, 90_061].map(clock);
        assert_eq!(all, ["0:00", "1:05", "59:59", "1:00:00", "25:01:01"]);
        assert_eq!(
            [0, 1, 2].map(|n| count(n, "key")),
            ["0 keys", "1 key", "2 keys"]
        );
    }

    #[test]
    fn how_long_ago() {
        let all = [
            (-5, "just now"),
            (59, "just now"),
            (60, "1 minute ago"),
            (7300, "2 hours ago"),
            (47 * 3600, "1 day ago"),
            (40 * 86_400, "1 month ago"),
            (364 * 86_400, "12 months ago"),
            (800 * 86_400, "2 years ago"),
        ];
        for (seconds, text) in all {
            assert_eq!(ago(1_700_000_000, 1_700_000_000 - seconds), text);
        }
        assert_eq!(ago(i64::MIN, i64::MAX), "just now");
        assert!(ago(i64::MAX, i64::MIN).ends_with(" years ago"));
        assert_eq!(capital("just now"), "Just now");
        assert_eq!(capital("über 5"), "Über 5");
        assert_eq!(capital(""), "");
    }

    #[test]
    fn names_of_people() {
        let some = |count: usize| names(&["a", "b", "c", "d", "e"][..count], 3);
        let all = [0, 1, 2, 4, 5].map(some);
        assert_eq!(
            all,
            ["", "a", "a and b", "a, b, c and d", "a, b, c and 2 more"]
        );
        let all = ["Ana Maria Silva", "ben", "(Zoë) “X”", "élise 2"].map(initials);
        assert_eq!(all, ["AS", "B", "ZX", "É2"].map(|t| Some(t.to_owned())));
        assert_eq!([initials("…"), initials("")], [None, None]);
    }

    #[test]
    fn sizes() {
        let all = [
            (0, "0 bytes"),
            (1, "1 byte"),
            (999, "999 bytes"),
            (1000, "1.0 KB"),
            (1500, "1.5 KB"),
            (99_960, "100 KB"),
            (999_400, "999 KB"),
            (999_600, "1.0 MB"),
            (1_234_567, "1.2 MB"),
            (456_000_000_000, "456 GB"),
            (2_000_000_000_000_000_000, "2000 PB"),
        ];
        for (number, text) in all {
            assert_eq!(bytes(number), text);
        }
        assert_eq!(part(3_100_000_000, 16_000_000_000), "3.1 of 16.0 GB");
        assert_eq!(part(3_100_000, 16_000_000_000), "3.1 MB of 16.0 GB");
        // `1 byte` isn't the same unit as `10 bytes`.
        assert_eq!(part(1, 10), "1 byte of 10 bytes");
    }

    #[test]
    fn what_is_left() {
        let is = |seconds, text: &str| assert_eq!(left(seconds).as_deref(), Some(text));
        is(2.0, "a few seconds remaining");
        is(31.0, "35 seconds remaining");
        is(57.0, "1 minute remaining");
        is(160.0, "3 minutes remaining");
        is(3600.0, "1 hour remaining");
        is(5000.0, "1 h 25 min remaining");
        is(2e5, "2 days remaining");
        assert_eq!(left(f64::INFINITY), None);
        assert_eq!(left(f64::NAN), None);
    }

    #[test]
    fn formats_for_dates_and_times() {
        let time = date(2026, 12, 7).at(14, 5, 9, 0);
        let us = Formats::of_country("US");
        let both = |usual: &str| [PLAIN, us].map(|f| time.strftime(&f.apply(usual)).to_string());
        assert_eq!(both("%H:%M"), ["14:05", "2:05 PM"]);
        assert_eq!(both("%H:%M:%S"), ["14:05:09", "2:05:09 PM"]);
        assert_eq!(
            both("%A, %-d %B %Y at %H:%M"),
            [
                "Monday, 7 December 2026 at 14:05",
                "Monday, December 7, 2026 at 2:05 PM"
            ]
        );
        assert_eq!(both("%a, %-d %b"), ["Mon, 7 Dec", "Mon, Dec 7"]);
        assert_eq!(both("%B %Y"), ["December 2026", "December 2026"]);
    }

    #[test]
    fn what_people_choose() {
        let system = System {
            locale: "en_US.UTF-8".into(),
            has_12_hours: Some(false),
        };
        let (country, all) = Formats::choose(&[], &system);
        assert!(country == "US" && !all.has_12_hours && all.is_fahrenheit);
        assert_eq!(Formats::read(&all.props(&country)), all);
        // The clock of the system is for its own country.
        let chosen = [
            val("locale", "en_AU"),
            val("units", "uk"),
            val("date", "month-first"),
        ];
        let (country, all) = Formats::choose(&chosen, &system);
        assert!(country == "AU" && all.has_12_hours && !all.is_fahrenheit && all.is_month_first);
        assert_eq!(all.units, Units::Uk);
        assert_eq!(Formats::read(&all.props(&country)), all);
    }

    /// The only test that changes what [`now`] says, and in the end it is as before.
    #[test]
    fn listening() {
        let hear = |text: &str| hear(&byo::parser::parse(text).unwrap());
        assert!(!hear("+region other:region clock=12"));
        assert!(heard().is_none());
        assert!(hear(
            "+region settings:region clock=24 date=day-first first-day=monday"
        ));
        assert!(!hear("@region settings:region units=metric"));
        assert_eq!((heard(), shown("%H:%M").as_str()), (Some(PLAIN), "%H:%M"));
    }
}
