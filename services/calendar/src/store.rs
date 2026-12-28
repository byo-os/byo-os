//! The calendars, and what is in them.
//!
//! Each is a folder with a file per event, as `vdirsyncer`, `khal` and others have them, or a single
//! file with all of them.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use byo_kit::files::write;
use jiff::civil::{Date, DateTime};
use jiff::tz::{Offset, TimeZone};
use jiff::{Span, Timestamp, ToSpan, Zoned};

use crate::ics::{self, Component, Line};
use crate::repeat::Rule;

#[path = "todo.rs"]
pub mod todo;

/// More of one event than this in a range are too many to be of use.
const MOST: usize = 4000;

/// Files that are larger aren't calendars.
const LARGEST: u64 = 64 << 20;

/// For calendars without a color of their own
const COLORS: [&str; 7] = [
    "#3478f6", "#34a853", "#f2994a", "#a259d9", "#e5484d", "#12a5b8", "#c08a1e",
];

/// What a time is meant to be
#[derive(Debug, Clone, PartialEq)]
enum Clock {
    /// A whole day, wherever one is
    Day,
    /// The time wherever one is
    Anywhere,
    In(TimeZone),
}

/// A time as it is in a file
#[derive(Debug, Clone, PartialEq)]
struct Time {
    at: DateTime,
    clock: Clock,
}

/// Names that Windows has for time zones, for calendars from Outlook
const WINDOWS: [(&str, &str); 37] = [
    ("UTC", "UTC"),
    ("GMT Standard Time", "Europe/London"),
    ("Greenwich Standard Time", "Atlantic/Reykjavik"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("Romance Standard Time", "Europe/Paris"),
    ("E. Europe Standard Time", "Europe/Chisinau"),
    ("FLE Standard Time", "Europe/Kyiv"),
    ("GTB Standard Time", "Europe/Bucharest"),
    ("Turkey Standard Time", "Europe/Istanbul"),
    ("Israel Standard Time", "Asia/Jerusalem"),
    ("Egypt Standard Time", "Africa/Cairo"),
    ("South Africa Standard Time", "Africa/Johannesburg"),
    ("Russian Standard Time", "Europe/Moscow"),
    ("Arab Standard Time", "Asia/Riyadh"),
    ("Arabian Standard Time", "Asia/Dubai"),
    ("Pakistan Standard Time", "Asia/Karachi"),
    ("India Standard Time", "Asia/Kolkata"),
    ("SE Asia Standard Time", "Asia/Bangkok"),
    ("China Standard Time", "Asia/Shanghai"),
    ("Singapore Standard Time", "Asia/Singapore"),
    ("Taipei Standard Time", "Asia/Taipei"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("Korea Standard Time", "Asia/Seoul"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
    ("E. Australia Standard Time", "Australia/Brisbane"),
    ("W. Australia Standard Time", "Australia/Perth"),
    ("New Zealand Standard Time", "Pacific/Auckland"),
    ("Atlantic Standard Time", "America/Halifax"),
    ("Eastern Standard Time", "America/New_York"),
    ("Central Standard Time", "America/Chicago"),
    ("Mountain Standard Time", "America/Denver"),
    ("US Mountain Standard Time", "America/Phoenix"),
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("E. South America Standard Time", "America/Sao_Paulo"),
    ("Argentina Standard Time", "America/Buenos_Aires"),
];

fn zone(name: &str) -> Option<TimeZone> {
    let windows = WINDOWS.iter().find(|w| w.0 == name).map(|w| w.1);
    if let Ok(zone) = TimeZone::get(windows.unwrap_or(name)) {
        return Some(zone);
    }
    // Such as /freeassociation.sourceforge.net/Europe/Berlin
    let parts: Vec<_> = name.split('/').collect();
    let mut ends = (1..parts.len()).map(|i| parts[i..].join("/"));
    ends.find_map(|name| TimeZone::get(&name).ok())
}

fn compact(at: DateTime) -> String {
    at.strftime("%Y%m%dT%H%M%S").to_string()
}

impl Time {
    /// As the end of a rule
    fn until(&self) -> String {
        match &self.clock {
            Clock::Day | Clock::Anywhere => self.line("UNTIL").value,
            Clock::In(_) => {
                let utc = self.zoned().with_time_zone(TimeZone::UTC);
                compact(utc.datetime()) + "Z"
            }
        }
    }

    fn parse(line: &Line) -> Option<Self> {
        let value = line.value.trim();
        if value.len() == 8 {
            let at = Date::strptime("%Y%m%d", value)
                .ok()?
                .to_datetime(jiff::civil::Time::MIN);
            let clock = Clock::Day;
            return Some(Self { at, clock });
        }
        let at = DateTime::strptime("%Y%m%dT%H%M%S", value.trim_end_matches('Z')).ok()?;
        let clock = match line.param("TZID") {
            _ if value.ends_with('Z') => Clock::In(TimeZone::UTC),
            Some(name) => zone(name).map_or(Clock::Anywhere, Clock::In),
            None => Clock::Anywhere,
        };
        Some(Self { at, clock })
    }

    /// The same moment for something with another clock
    fn on(&self, clock: &Clock) -> DateTime {
        match (&self.clock, clock) {
            (Clock::Day | Clock::Anywhere, _) => self.at,
            (_, Clock::Day) => self.at,
            (_, Clock::Anywhere) => self.zoned().datetime(),
            (_, Clock::In(zone)) => self.zoned().with_time_zone(zone.clone()).datetime(),
        }
    }

    fn zoned(&self) -> Zoned {
        let zone = match &self.clock {
            Clock::In(zone) => zone.clone(),
            _ => TimeZone::system(),
        };
        // Only the first and last days of the calendar can't be.
        let zoned = self.at.to_zoned(zone);
        let zoned = zoned.unwrap_or_else(|_| Timestamp::UNIX_EPOCH.to_zoned(TimeZone::UTC));
        zoned.with_time_zone(TimeZone::system())
    }

    fn line(&self, name: &str) -> Line {
        let time = compact(self.at);
        match &self.clock {
            Clock::Day => Line::new(name, &time[..8]).with("VALUE", "DATE"),
            Clock::Anywhere => Line::new(name, time),
            Clock::In(zone) => match zone.iana_name() {
                Some("UTC") => Line::new(name, time + "Z"),
                Some(id) => Line::new(name, time).with("TZID", id),
                None => {
                    let utc = self.zoned().with_time_zone(TimeZone::UTC);
                    Line::new(name, compact(utc.datetime()) + "Z")
                }
            },
        }
    }
}

/// Describe a time zone for apps that don't know it by its name.
fn describe(id: &str, zone: &TimeZone, at: Timestamp) -> Component {
    let mut all = Component::new("VTIMEZONE");
    all.lines.push(Line::new("TZID", id));
    let offset = |o: Offset| {
        let (sign, s) = (if o.seconds() < 0 { '-' } else { '+' }, o.seconds().abs());
        format!("{sign}{:02}{:02}", s / 3600, s / 60 % 60)
    };
    let part = |to: Timestamp, from: Offset, start: DateTime, repeats: bool| {
        let info = zone.to_offset_info(to);
        let kind = if info.dst().is_dst() {
            "DAYLIGHT"
        } else {
            "STANDARD"
        };
        let mut part = Component::new(kind);
        part.lines = vec![
            Line::new("DTSTART", compact(start)),
            Line::new("TZOFFSETFROM", offset(from)),
            Line::new("TZOFFSETTO", offset(info.offset())),
            Line::text("TZNAME", info.abbreviation()),
        ];
        if repeats {
            let day = start.date();
            let is_last = day.day() + 7 > day.days_in_month();
            let nth = if is_last { -1 } else { (day.day() - 1) / 7 + 1 };
            let name = day.strftime("%a").to_string().to_uppercase();
            let rule = format!(
                "FREQ=YEARLY;BYMONTH={};BYDAY={nth}{}",
                day.month(),
                &name[..2]
            );
            part.lines.push(Line::new("RRULE", rule));
        }
        part
    };
    let changes: Vec<_> = zone.preceding(at).take(2).collect();
    let is_recent = |t: Timestamp| at.duration_since(t).as_hours() < 24 * 370;
    match changes[..] {
        [ref second, ref first] if is_recent(first.timestamp()) => {
            for change in [first, second] {
                let before = change.timestamp() - 1.second();
                let from = zone.to_offset(before);
                let start = from.to_datetime(change.timestamp());
                all.children
                    .push(part(change.timestamp(), from, start, true));
            }
        }
        _ => {
            let start = jiff::civil::date(1970, 1, 1).at(0, 0, 0, 0);
            all.children
                .push(part(at, zone.to_offset(at), start, false));
        }
    }
    all
}

/// Something that happens at a time. What repeats has many of them.
#[derive(Debug, Clone, PartialEq)]
pub struct Moment {
    pub id: String,
    /// Which one it is, if there are several
    pub at: String,
    pub calendar: String,
    pub title: String,
    pub place: String,
    pub start: Zoned,
    pub end: Zoned,
    pub is_all_day: bool,
    /// How long before the start one wants to know
    pub reminders: Vec<Zoned>,
}

/// All about an event
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Details {
    pub notes: String,
    pub url: String,
    pub repeat: String,
    pub zone: String,
    /// In minutes before the start
    pub remind: Vec<i64>,
}

/// What to change. Whatever isn't mentioned stays.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub title: Option<String>,
    pub place: Option<String>,
    pub notes: Option<String>,
    pub url: Option<String>,
    /// On the clock of whoever says it, both, and only days for whole ones
    pub time: Option<(DateTime, DateTime, bool)>,
    pub repeat: Option<String>,
    pub remind: Option<Vec<i64>>,
    pub calendar: Option<String>,
}

/// Which of those that repeat
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scope {
    One,
    Following,
    All,
}

/// An event in a file, with those of its times that are different
struct Event<'a> {
    main: &'a Component,
    others: Vec<&'a Component>,
}

fn span(text: &str) -> Option<Span> {
    text.trim().parse().ok()
}

fn is_event(component: &Component) -> bool {
    component.name == "VEVENT"
}

/// Before the start or end. One that is afterwards is less than nothing before it.
fn trigger(minutes: i64) -> String {
    let sign = if minutes > 0 { "-" } else { "" };
    format!("{sign}PT{}M", minutes.abs())
}

/// How long it is: in days for whole ones, and otherwise in seconds
fn length(event: &Component) -> i64 {
    let Some(start) = event.line("DTSTART").and_then(Time::parse) else {
        return 0;
    };
    let end = event.line("DTEND").and_then(Time::parse);
    let span = event.line("DURATION").and_then(|l| span(&l.value));
    match start.clock {
        Clock::Day => {
            let end = end.map(|e| e.at.date()).or_else(|| {
                let end = start.at.checked_add(span?).ok()?;
                Some(end.date())
            });
            let days = end.map_or(1, |end| (end - start.at.date()).get_days());
            i64::from(days.max(1))
        }
        _ => {
            let from = start.zoned();
            let end = end.map(|e| e.zoned());
            let end = end.or_else(|| from.checked_add(span?).ok());
            end.map_or(0, |end| end.duration_since(&from).as_secs())
                .max(0)
        }
    }
}

fn end_of(start: &Time, length: i64) -> Time {
    let at = match &start.clock {
        Clock::Day => start.at.checked_add(length.days()).ok(),
        clock => {
            let end = start.zoned().checked_add(length.seconds()).ok();
            end.map(|end| match clock {
                Clock::In(zone) => end.with_time_zone(zone.clone()).datetime(),
                _ => end.datetime(),
            })
        }
    };
    Time {
        at: at.unwrap_or(start.at),
        clock: start.clock.clone(),
    }
}

/// The times of alarms that are shown, from the start and end of an event
fn reminders(event: &Component, start: &Zoned, end: &Zoned) -> Vec<Zoned> {
    let alarms = event.children.iter().filter(|c| c.name == "VALARM");
    let shown = alarms.filter(|a| !a.text("ACTION").eq_ignore_ascii_case("EMAIL"));
    let times = shown.filter_map(|alarm| {
        let trigger = alarm.line("TRIGGER")?;
        if let Some(span) = span(&trigger.value) {
            let from = match trigger.param("RELATED") {
                Some("END") => end,
                _ => start,
            };
            return from.checked_add(span).ok();
        }
        Some(Time::parse(trigger)?.zoned())
    });
    times.collect()
}

fn rule_of(event: &Component, clock: &Clock) -> Option<Rule> {
    let rule = event.line("RRULE")?;
    let until = |text: &str| {
        let time = Time::parse(&Line::new("UNTIL", text))?;
        Some(match time.clock {
            // With all of that day
            Clock::Day => time.at.date().at(23, 59, 59, 0),
            _ => time.on(clock),
        })
    };
    Rule::parse(&rule.value, until)
}

/// The times in lines such as `EXDATE`, which have several each
fn times(event: &Component, name: &str, clock: &Clock) -> Vec<DateTime> {
    let mut found = Vec::new();
    for line in event.all(name) {
        for value in line.value.split(',') {
            // Periods have an end, too.
            let value = value.split('/').next().unwrap_or(value).to_owned();
            let line = Line {
                value,
                ..line.clone()
            };
            found.extend(Time::parse(&line).map(|t| t.on(clock)));
        }
    }
    found
}

/// Events by what identifies them, in the order in which they are there
fn events(roots: &[Component]) -> Vec<(String, Event<'_>)> {
    let mut all: Vec<(String, Vec<&Component>)> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    for event in roots
        .iter()
        .flat_map(|r| &r.children)
        .filter(|c| is_event(c))
    {
        let id = event.text("UID");
        let at = *places.entry(id.clone()).or_insert_with(|| {
            all.push((id, Vec::new()));
            all.len() - 1
        });
        all[at].1.push(event);
    }
    let events = all.into_iter().filter_map(|(id, all)| {
        let is_main = |e: &&&Component| e.line("RECURRENCE-ID").is_none();
        // An invitation to only one of many has no main one.
        let main = *all.iter().find(is_main).or(all.first())?;
        let others = all
            .into_iter()
            .filter(|e| e.line("RECURRENCE-ID").is_some());
        let others = others.filter(|e| !std::ptr::eq(*e, main)).collect();
        Some((id, Event { main, others }))
    });
    events.collect()
}

impl Event<'_> {
    /// Which one it is, and when, for those that may be in a range
    fn starts(&self, from: &Zoned, to: &Zoned) -> Vec<(DateTime, &Component, Time)> {
        let Some(start) = self.main.line("DTSTART").and_then(Time::parse) else {
            return Vec::new();
        };
        let clock = &start.clock;
        let length = length(self.main);
        let on = |time: &Zoned| match clock {
            Clock::In(zone) => time.with_time_zone(zone.clone()).datetime(),
            _ => time.datetime(),
        };
        let back = match clock {
            Clock::Day => (length + 1).days(),
            _ => Span::new().seconds(length),
        };
        let first = on(from).checked_sub(back).unwrap_or(DateTime::MIN);
        let last = on(to);
        let mut all = match rule_of(self.main, clock) {
            Some(rule) => rule.times(start.at, first, last, MOST),
            None => vec![start.at],
        };
        all.extend(times(self.main, "RDATE", clock));
        let without = times(self.main, "EXDATE", clock);
        let others = self.others.iter().filter_map(|other| {
            let at = Time::parse(other.line("RECURRENCE-ID")?)?.on(clock);
            Some((at, *other, Time::parse(other.line("DTSTART")?)?))
        });
        let others: Vec<_> = others.collect();
        all.retain(|t| !without.contains(t) && !others.iter().any(|o| o.0 == *t));
        all.sort_unstable();
        all.dedup();
        let clock = || start.clock.clone();
        let own = all
            .into_iter()
            .map(|at| (at, self.main, Time { at, clock: clock() }));
        own.chain(others).collect()
    }

    fn repeats(&self) -> bool {
        self.main.line("RRULE").is_some() || self.main.line("RDATE").is_some()
    }

    fn moments(&self, id: &str, calendar: &str, from: &Zoned, to: &Zoned) -> Vec<Moment> {
        let mut found = Vec::new();
        for (at, event, start) in self.starts(from, to) {
            if event.text("STATUS").eq_ignore_ascii_case("CANCELLED") {
                continue;
            }
            let end = end_of(&start, length(event)).zoned();
            let begin = start.zoned();
            // One without a length is at its time, too.
            let is_in = begin < *to && (end > *from || (begin == end && begin >= *from));
            if !is_in {
                continue;
            }
            found.push(Moment {
                id: id.to_owned(),
                at: if self.repeats() {
                    compact(at)
                } else {
                    String::new()
                },
                calendar: calendar.to_owned(),
                title: event.text("SUMMARY"),
                place: event.text("LOCATION"),
                is_all_day: start.clock == Clock::Day,
                reminders: reminders(event, &begin, &end),
                start: begin,
                end,
            });
        }
        found
    }
}

/// A file as it was last read
struct File {
    changed: Option<SystemTime>,
    size: u64,
    roots: Vec<Component>,
}

impl File {
    fn read(path: &Path) -> Option<Self> {
        let info = path
            .metadata()
            .ok()
            .filter(|i| i.is_file() && i.len() <= LARGEST)?;
        let text = std::fs::read(path).ok()?;
        Some(Self {
            changed: info.modified().ok(),
            size: info.len(),
            roots: ics::parse(&ics::decode(&text)),
        })
    }

    fn is_current(&self, path: &Path) -> bool {
        let info = path.metadata();
        info.is_ok_and(|i| i.modified().ok() == self.changed && i.len() == self.size)
    }
}

pub struct Calendar {
    pub id: String,
    /// A folder, or a file
    pub path: PathBuf,
    pub label: String,
    pub color: String,
    pub is_hidden: bool,
    pub is_read_only: bool,
    /// The name of an icon, for lists of reminders
    pub symbol: String,
    /// Where someone has put a list, among the others
    pub place: Option<i64>,
    /// It was made for reminders, and has no events.
    is_for_todos: bool,
    files: HashMap<PathBuf, File>,
}

/// In the folder of a calendar that isn't shown
const HIDDEN: &str = ".hidden";

/// In the folder of a list of reminders
const FOR_TODOS: &str = ".reminders";

const SYMBOL: &str = "symbol";

/// As in the specification of such folders
const ORDER: &str = "order";

pub use byo_kit::undo::Before;

pub struct Store {
    root: PathBuf,
    /// Before what was changed since it was last taken
    pub before: Before,
    pub calendars: Vec<Calendar>,
}

fn write_all(path: &Path, roots: &[Component]) -> io::Result<()> {
    write(path, roots.iter().map(Component::write).collect::<String>())
}

/// An ID for something that nobody else has made
fn new_id() -> String {
    let mut bytes = [0; 16];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| {
        use std::io::Read;
        f.read_exact(&mut bytes)
    });
    if read.is_err() {
        bytes = Timestamp::now().as_nanosecond().to_le_bytes();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn invalid(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, why)
}

fn not_found(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("The {what} doesn’t exist."),
    )
}

fn is_ics(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ics"))
}

fn is_hidden_name(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().starts_with('.')
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<_> = all
        .map(|e| e.path())
        .filter(|p| !is_hidden_name(p))
        .collect();
    all.sort();
    all
}

impl Calendar {
    fn is_folder(&self) -> bool {
        !is_ics(&self.path)
    }

    /// Read what has changed.
    fn update(&mut self) {
        let paths = match self.is_folder() {
            true => entries(&self.path)
                .into_iter()
                .filter(|p| is_ics(p))
                .collect(),
            false => vec![self.path.clone()],
        };
        self.files.retain(|path, _| paths.contains(path));
        for path in paths {
            if !self.files.get(&path).is_some_and(|f| f.is_current(&path))
                && let Some(file) = File::read(&path)
            {
                self.files.insert(path, file);
            }
        }
        if self.is_folder() {
            let text = |name: &str| {
                let text = std::fs::read_to_string(self.path.join(name)).unwrap_or_default();
                Some(text.trim().to_owned()).filter(|t| !t.is_empty())
            };
            (self.label, self.color) = (
                text("displayname").unwrap_or(std::mem::take(&mut self.label)),
                text("color").unwrap_or(std::mem::take(&mut self.color)),
            );
            self.is_hidden = self.path.join(HIDDEN).exists();
            self.is_for_todos = self.path.join(FOR_TODOS).exists();
            self.symbol = text(SYMBOL).unwrap_or_default();
            self.place = text(ORDER).and_then(|o| o.parse().ok());
        } else if let Some(root) = self.files.get(&self.path).and_then(|f| f.roots.first()) {
            let or = |name: &str, old: &str| {
                let text = root.text(name);
                if text.is_empty() {
                    old.to_owned()
                } else {
                    text
                }
            };
            self.label = or("X-WR-CALNAME", &self.label);
            self.color = or("X-APPLE-CALENDAR-COLOR", &self.color);
            self.is_hidden = root.text("X-BYO-HIDDEN") == "TRUE";
            self.symbol = root.text("X-BYO-SYMBOL");
            self.place = root.text("X-APPLE-CALENDAR-ORDER").parse().ok();
        }
        // Some have how opaque it is at the end.
        let is_color = |c: &str| {
            c.strip_prefix('#').is_some_and(|c| {
                matches!(c.len(), 6 | 8) && c.bytes().all(|b| b.is_ascii_hexdigit())
            })
        };
        match is_color(&self.color) {
            true => self.color.truncate(7),
            false => COLORS[0].clone_into(&mut self.color),
        }
        let meta = self.path.metadata();
        self.is_read_only = meta.is_ok_and(|m| m.permissions().readonly());
    }

    fn has(&self, kind: &str) -> bool {
        let roots = self.files.values().flat_map(|f| &f.roots);
        let mut all = roots.flat_map(|r| &r.children);
        all.any(|c| c.name == kind)
    }

    /// Whether it is shown as one. A folder of reminders isn't, unless there are events in it, too.
    pub fn is_calendar(&self) -> bool {
        self.has("VEVENT") || !self.is_list()
    }

    /// Whether it is a list of reminders. It can be both, as those of Nextcloud often are.
    pub fn is_list(&self) -> bool {
        self.is_for_todos || self.has("VTODO")
    }

    fn find(&self, id: &str) -> Option<&PathBuf> {
        let has = |f: &File| {
            let mut events = f
                .roots
                .iter()
                .flat_map(|r| &r.children)
                .filter(|c| is_event(c));
            events.any(|e| e.text("UID") == id)
        };
        self.files
            .iter()
            .find(|(_, f)| has(f))
            .map(|(path, _)| path)
    }
}

/// How far something was moved, on a clock
fn shift(time: DateTime, from: DateTime, to: DateTime) -> DateTime {
    let by = to.duration_since(from);
    time.checked_add(by).unwrap_or(time)
}

/// Have the start and end of an event be this, on its own clock.
fn set_time(event: &mut Component, start: &Time, end: &Time) {
    event.set(start.line("DTSTART"));
    event.remove("DURATION");
    event.set(end.line("DTEND"));
}

fn touch(event: &mut Component) {
    let now = compact(Timestamp::now().to_zoned(TimeZone::UTC).datetime()) + "Z";
    event.set(Line::new("DTSTAMP", &*now));
    event.set(Line::new("LAST-MODIFIED", now));
    let sequence: u32 = event.text("SEQUENCE").parse().unwrap_or(0);
    event.set(Line::new("SEQUENCE", (sequence + 1).to_string()));
}

/// Everything in a change that has nothing to do with when it is
fn set_texts(event: &mut Component, change: &Change) {
    for (name, text) in [
        ("SUMMARY", &change.title),
        ("LOCATION", &change.place),
        ("DESCRIPTION", &change.notes),
        ("URL", &change.url),
    ] {
        if let Some(text) = text {
            event.set_text(name, text);
        }
    }
    if let Some(remind) = &change.remind {
        // Mails that a server sends aren't ours.
        let is_mail = |c: &Component| c.text("ACTION").eq_ignore_ascii_case("EMAIL");
        event.children.retain(|c| c.name != "VALARM" || is_mail(c));
        for minutes in remind {
            let mut alarm = Component::new("VALARM");
            alarm.lines = vec![
                Line::new("ACTION", "DISPLAY"),
                Line::text("DESCRIPTION", &event.text("SUMMARY")),
                Line::new("TRIGGER", trigger(*minutes)),
            ];
            event.children.push(alarm);
        }
    }
}

/// Replace a part of a rule, or remove it.
fn set_part(rule: &str, name: &str, value: Option<&str>) -> String {
    let is_it = |p: &&str| {
        p.split_once('=')
            .is_some_and(|p| p.0.eq_ignore_ascii_case(name))
    };
    let mut parts: Vec<_> = rule
        .split(';')
        .filter(|p| !is_it(p))
        .map(str::to_owned)
        .collect();
    parts.extend(value.map(|v| format!("{name}={v}")));
    parts.join(";")
}

fn part<'a>(rule: &'a str, name: &str) -> Option<&'a str> {
    let mut parts = rule.split(';').filter_map(|p| p.split_once('='));
    parts.find(|p| p.0.eq_ignore_ascii_case(name)).map(|p| p.1)
}

fn day_name(date: Date) -> String {
    date.strftime("%a").to_string().to_uppercase()[..2].to_owned()
}

/// A rule that said the day itself goes with it.
fn move_rule(rule: &str, from: Date, to: Date) -> String {
    if part(rule, "BYDAY") == Some(&day_name(from)) {
        return set_part(rule, "BYDAY", Some(&day_name(to)));
    }
    if part(rule, "BYMONTHDAY") == Some(&from.day().to_string()) {
        let rule = set_part(rule, "BYMONTHDAY", Some(&to.day().to_string()));
        return match part(&rule, "BYMONTH") == Some(&from.month().to_string()) {
            true => set_part(&rule, "BYMONTH", Some(&to.month().to_string())),
            false => rule,
        };
    }
    rule.to_owned()
}

/// Everything about an event that someone changes: the main one, and those that are different
struct Series {
    main: Component,
    others: Vec<Component>,
}

impl Series {
    fn start(&self) -> io::Result<Time> {
        let start = self.main.line("DTSTART").and_then(Time::parse);
        start.ok_or_else(|| invalid("The event has no start time."))
    }

    /// Change all of it. `at` is the one that someone sees.
    fn change(&mut self, at: DateTime, change: &Change) -> io::Result<()> {
        let old = self.start()?;
        if let Some((start, end, is_all_day)) = change.time {
            let clock = match (&old.clock, is_all_day) {
                (_, true) => Clock::Day,
                (Clock::Day, false) => Clock::In(TimeZone::system()),
                (clock, false) => clock.clone(),
            };
            let on = |at: DateTime| {
                Time {
                    at,
                    clock: here(is_all_day),
                }
                .on(&clock)
            };
            let to = Time {
                at: shift(old.at, at, on(start)),
                clock: clock.clone(),
            };
            let long = Time {
                at: shift(to.at, on(start), on(end)),
                clock: clock.clone(),
            };
            if to != old {
                let until = rule_of(&self.main, &old.clock).and_then(|r| r.until);
                let rule = self.main.line("RRULE").map(|l| l.value.clone());
                if let Some(rule) = rule {
                    let mut rule = move_rule(&rule, old.at.date(), to.at.date());
                    if let Some(until) = until {
                        let until = Time {
                            at: shift(until, old.at, to.at),
                            clock: clock.clone(),
                        };
                        rule = set_part(&rule, "UNTIL", Some(&until.until()));
                    }
                    self.main.set(Line::new("RRULE", rule));
                }
                let moved = |t: DateTime| Time {
                    at: shift(t, old.at, to.at),
                    clock: clock.clone(),
                };
                for name in ["EXDATE", "RDATE"] {
                    let all = times(&self.main, name, &old.clock);
                    self.main.remove(name);
                    let all = all.into_iter().map(|t| moved(t).line(name));
                    self.main.lines.extend(all);
                }
                for other in &mut self.others {
                    let id = other.line("RECURRENCE-ID").and_then(Time::parse);
                    if let Some(id) = id {
                        other.set(moved(id.on(&old.clock)).line("RECURRENCE-ID"));
                    }
                }
            }
            set_time(&mut self.main, &to, &long);
        }
        if let Some(rule) = &change.repeat {
            match rule.is_empty() {
                true => {
                    ["RRULE", "RDATE", "EXDATE"]
                        .iter()
                        .for_each(|n| self.main.remove(n));
                    self.others.clear();
                }
                false => self.main.set(Line::new("RRULE", &**rule)),
            }
        }
        set_texts(&mut self.main, change);
        for other in &mut self.others {
            // What was different stays so, but a new title is for all.
            let texts = Change {
                time: None,
                repeat: None,
                ..change.clone()
            };
            set_texts(other, &texts);
        }
        touch(&mut self.main);
        Ok(())
    }

    /// Change only the one that would be at a time.
    fn change_one(&mut self, at: DateTime, change: &Change) -> io::Result<()> {
        let clock = self.start()?.clock;
        let id = |c: &Component| Some(Time::parse(c.line("RECURRENCE-ID")?)?.on(&clock));
        let place = match self.others.iter().position(|o| id(o) == Some(at)) {
            Some(place) => place,
            None => {
                let mut one = self.main.clone();
                let start = Time {
                    at,
                    clock: clock.clone(),
                };
                let end = end_of(&start, length(&self.main));
                ["RRULE", "RDATE", "EXDATE"]
                    .iter()
                    .for_each(|n| one.remove(n));
                one.set(start.line("RECURRENCE-ID"));
                set_time(&mut one, &start, &end);
                self.others.push(one);
                self.others.len() - 1
            }
        };
        let other = &mut self.others[place];
        if let Some((start, end, is_all_day)) = change.time {
            let own = other.line("DTSTART").and_then(Time::parse);
            let own = own.map_or(clock, |t| t.clock);
            let clock = match (own, is_all_day) {
                (_, true) => Clock::Day,
                (Clock::Day, false) => Clock::In(TimeZone::system()),
                (clock, false) => clock,
            };
            let on = |at: DateTime| Time {
                at: Time {
                    at,
                    clock: here(is_all_day),
                }
                .on(&clock),
                clock: clock.clone(),
            };
            set_time(other, &on(start), &on(end));
        }
        set_texts(other, change);
        touch(other);
        Ok(())
    }

    /// Without all from this one on
    fn end_before(&mut self, at: DateTime) -> io::Result<()> {
        let clock = self.start()?.clock;
        let last = Time {
            at: match clock {
                Clock::Day => at.checked_sub(1.day()),
                _ => at.checked_sub(1.second()),
            }
            .unwrap_or(at),
            clock: clock.clone(),
        };
        let until = last.until();
        if let Some(rule) = self.main.line("RRULE").map(|l| l.value.clone()) {
            let rule = set_part(&rule, "COUNT", None);
            let rule = set_part(&rule, "UNTIL", Some(&until));
            self.main.set(Line::new("RRULE", rule));
        }
        let more = times(&self.main, "RDATE", &clock);
        self.main.remove("RDATE");
        let more = more.into_iter().filter(|t| *t < at);
        let more = more.map(|at| {
            Time {
                at,
                clock: clock.clone(),
            }
            .line("RDATE")
        });
        self.main.lines.extend(more.collect::<Vec<_>>());
        self.others.retain(|o| {
            let id = o.line("RECURRENCE-ID").and_then(Time::parse);
            id.is_some_and(|id| id.on(&clock) < at)
        });
        touch(&mut self.main);
        Ok(())
    }

    /// Those from this one on, as an event of its own
    fn split(&mut self, at: DateTime) -> io::Result<Self> {
        let start = self.start()?;
        let id = new_id();
        let mut new = Self {
            main: self.main.clone(),
            others: self.others.clone(),
        };
        let first = Time {
            at,
            clock: start.clock.clone(),
        };
        let end = end_of(&first, length(&self.main));
        set_time(&mut new.main, &first, &end);
        let is_later = |t: &DateTime| *t >= at;
        for name in ["EXDATE", "RDATE"] {
            let all = times(&self.main, name, &start.clock);
            new.main.remove(name);
            let all = all.into_iter().filter(is_later);
            let all = all.map(|at| {
                Time {
                    at,
                    clock: start.clock.clone(),
                }
                .line(name)
            });
            new.main.lines.extend(all);
        }
        if let Some(rule) = self.main.line("RRULE").map(|l| l.value.clone())
            && let Some(parsed) = rule_of(&self.main, &start.clock)
            && let Some(count) = parsed.count
        {
            let before = parsed.times(start.at, start.at, at, usize::MAX).len();
            let left = count.saturating_sub(before).max(1).to_string();
            new.main
                .set(Line::new("RRULE", set_part(&rule, "COUNT", Some(&left))));
        }
        new.others.retain(|o| {
            let id = o.line("RECURRENCE-ID").and_then(Time::parse);
            id.is_some_and(|id| is_later(&id.on(&start.clock)))
        });
        for event in std::iter::once(&mut new.main).chain(&mut new.others) {
            event.set(Line::text("UID", &id));
        }
        self.end_before(at)?;
        Ok(new)
    }

    fn all(self) -> impl Iterator<Item = Component> {
        std::iter::once(self.main).chain(self.others)
    }
}

/// What someone means who says a time here
fn here(is_all_day: bool) -> Clock {
    match is_all_day {
        true => Clock::Day,
        false => Clock::In(TimeZone::system()),
    }
}

fn new_root() -> Component {
    let mut root = Component::new("VCALENDAR");
    root.lines = vec![
        Line::new("VERSION", "2.0"),
        Line::new("PRODID", "-//BYO/OS//Calendar//EN"),
    ];
    root
}

/// Describe all time zones that something in a calendar is in.
fn add_zones(root: &mut Component) {
    let mut wanted: Vec<(String, Timestamp)> = Vec::new();
    for line in root
        .children
        .iter()
        .filter(|c| c.name != "VTIMEZONE")
        .flat_map(|c| &c.lines)
    {
        if let Some(id) = line.param("TZID")
            && !wanted.iter().any(|w| w.0 == id)
        {
            let at = Time::parse(line).map(|t| t.zoned().timestamp());
            wanted.push((id.to_owned(), at.unwrap_or_else(Timestamp::now)));
        }
    }
    for (id, at) in wanted.into_iter().rev() {
        let is_it = |c: &Component| c.name == "VTIMEZONE" && c.text("TZID") == id;
        if !root.children.iter().any(is_it)
            && let Some(zone) = zone(&id)
        {
            root.children.insert(0, describe(&id, &zone, at));
        }
    }
}

impl Store {
    /// Where calendars are: where other programs that use such folders have them, if that is
    /// there
    pub fn folder() -> PathBuf {
        let common = byo_kit::folders::home().join(".calendars");
        if common.is_dir() {
            return common;
        }
        byo_kit::folders::data().join("calendars")
    }

    pub fn new(root: PathBuf) -> Self {
        let mut store = Self {
            root,
            before: Vec::new(),
            calendars: Vec::new(),
        };
        store.update();
        store
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Everything that may be a calendar: folders in the folder, or one deeper, as
    /// `vdirsyncer` has them by account, and files
    fn find(&self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for path in entries(&self.root) {
            if !path.is_dir() {
                found.extend(is_ics(&path).then_some(path));
                continue;
            }
            let inside = entries(&path);
            let folders: Vec<_> = inside.iter().filter(|p| p.is_dir()).cloned().collect();
            let is_account = !folders.is_empty() && !inside.iter().any(|p| is_ics(p));
            match is_account {
                true => found.extend(folders),
                false => found.push(path),
            }
        }
        if found.is_empty() {
            // It is made once there is something in it.
            found.push(self.root.join("personal"));
        }
        found
    }

    /// Read what has changed.
    pub fn update(&mut self) {
        let paths = self.find();
        self.calendars.retain(|c| paths.contains(&c.path));
        paths.into_iter().for_each(|path| self.include(path));
        self.calendars.iter_mut().for_each(Calendar::update);
        if !self.calendars.iter().any(Calendar::is_calendar) {
            // There are only reminders. This is for events, once there is one.
            let names = ["personal", "calendar", "events"].map(|n| self.root.join(n));
            if let Some(path) = names.into_iter().find(|p| !p.exists()) {
                self.include(path);
                if let Some(new) = self.calendars.last_mut() {
                    COLORS[0].clone_into(&mut new.color);
                }
                self.calendars.iter_mut().for_each(Calendar::update);
            }
        }
    }

    fn include(&mut self, path: PathBuf) {
        if self.calendars.iter().any(|c| c.path == path) {
            return;
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        let plain: String = name
            .chars()
            .map(|c| if is_plain(c) { c } else { '-' })
            .collect();
        let is_new = |id: &String| !self.calendars.iter().any(|c| c.id == *id);
        let ids = (1..).map(|n| match n {
            1 => format!("in-{plain}"),
            n => format!("in-{plain}-{n}"),
        });
        let mut label: Vec<char> = name.chars().collect();
        if let Some(first) = label.first_mut() {
            *first = first.to_ascii_uppercase();
        }
        self.calendars.push(Calendar {
            id: ids.into_iter().find(is_new).unwrap_or_default(),
            label: label.into_iter().collect(),
            color: COLORS[self.calendars.len() % COLORS.len()].to_owned(),
            is_hidden: false,
            is_read_only: false,
            symbol: String::new(),
            place: None,
            is_for_todos: false,
            files: HashMap::new(),
            path,
        });
    }

    /// Everything from one time to another, in order. Calendars that aren't shown are left out.
    pub fn moments(&self, from: &Zoned, to: &Zoned) -> Vec<Moment> {
        let mut found = Vec::new();
        for calendar in self.calendars.iter().filter(|c| !c.is_hidden) {
            for file in calendar.files.values() {
                for (id, event) in events(&file.roots) {
                    found.extend(event.moments(&id, &calendar.id, from, to));
                }
            }
        }
        // Whole days first, and what takes longer before what is in it
        found.sort_by(|a, b| {
            let key = |m: &Moment| (m.start.clone(), !m.is_all_day);
            key(a)
                .cmp(&key(b))
                .then(b.end.cmp(&a.end))
                .then_with(|| (&a.title, &a.id).cmp(&(&b.title, &b.id)))
        });
        found
    }

    /// The text of an event, for searching in it
    pub fn notes(&self, moment: &Moment) -> String {
        self.details(&moment.id, Some(&moment.calendar), &moment.at)
            .map(|d| d.1.notes)
            .unwrap_or_default()
    }

    /// The calendar with an event. The same one can be in several, so `from` says which is meant.
    fn place_of(&self, id: &str, from: Option<&str>) -> io::Result<usize> {
        let has = |c: &Calendar| c.find(id).is_some();
        let all = &self.calendars;
        let own = all.iter().position(|c| Some(&*c.id) == from && has(c));
        let place = own.or_else(|| all.iter().position(has));
        place.ok_or_else(|| not_found("event"))
    }

    pub fn details(&self, id: &str, from: Option<&str>, at: &str) -> Option<(Moment, Details)> {
        let calendar = &self.calendars[self.place_of(id, from).ok()?];
        let file = calendar.files.get(calendar.find(id)?)?;
        let (_, event) = events(&file.roots).into_iter().find(|e| e.0 == id)?;
        let start = Time::parse(event.main.line("DTSTART")?)?;
        let time = DateTime::strptime("%Y%m%dT%H%M%S", at).unwrap_or(start.at);
        let near = Time {
            at: time,
            clock: start.clock.clone(),
        }
        .zoned();
        let starts = event.starts(&near, &near.checked_add(1.second()).ok()?);
        let (_, component, begin) = starts.into_iter().find(|s| s.0 == time)?;
        let (from, to) = (begin.zoned(), end_of(&begin, length(component)).zoned());
        let remind = reminders(component, &from, &to).into_iter();
        let remind = remind.map(|t| from.duration_since(&t).as_mins());
        let details = Details {
            notes: component.text("DESCRIPTION"),
            url: component.text("URL"),
            repeat: event
                .main
                .line("RRULE")
                .map(|l| l.value.clone())
                .unwrap_or_default(),
            zone: match &begin.clock {
                Clock::In(zone) => zone.iana_name().unwrap_or_default().to_owned(),
                _ => String::new(),
            },
            remind: remind.collect(),
        };
        let moment = Moment {
            id: id.to_owned(),
            at: if event.repeats() {
                compact(time)
            } else {
                String::new()
            },
            calendar: calendar.id.clone(),
            title: component.text("SUMMARY"),
            place: component.text("LOCATION"),
            is_all_day: begin.clock == Clock::Day,
            reminders: reminders(component, &from, &to),
            start: from,
            end: to,
        };
        Some((moment, details))
    }

    /// Those that can be changed, by ID, or the first one
    fn writable(&self, id: Option<&str>) -> io::Result<usize> {
        let mut all = self.calendars.iter();
        let is_it = |c: &Calendar| id.map_or_else(|| c.is_calendar(), |id| c.id == id);
        let found = all.position(|c| !c.is_read_only && is_it(c));
        found.ok_or_else(|| invalid("There’s no calendar that can be changed."))
    }

    /// Put events into a calendar, instead of those with the same IDs.
    fn insert(&mut self, calendar: usize, new: Vec<Component>) -> io::Result<()> {
        let calendar = &mut self.calendars[calendar];
        let id = new.first().map(|e| e.text("UID")).unwrap_or_default();
        let path = calendar.find(&id).cloned();
        let path = path.unwrap_or_else(|| match calendar.is_folder() {
            true => {
                let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_.@".contains(c);
                let is_name = id.len() < 200 && id.chars().all(is_plain) && !id.starts_with('.');
                let name = if is_name && !id.is_empty() {
                    id.clone()
                } else {
                    new_id()
                };
                calendar.path.join(name + ".ics")
            }
            false => calendar.path.clone(),
        });
        let old = calendar.files.get(&path).map(|f| f.roots.clone());
        let mut roots = old.unwrap_or_default();
        if roots.is_empty() {
            roots.push(new_root());
        }
        let at = roots
            .iter()
            .position(|r| r.children.iter().any(|c| c.text("UID") == id));
        for root in &mut roots {
            root.children
                .retain(|c| !is_event(c) || c.text("UID") != id);
        }
        let root = &mut roots[at.unwrap_or(0)];
        root.children.extend(new);
        add_zones(root);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        self.before.push((path.clone(), std::fs::read(&path).ok()));
        write_all(&path, &roots)?;
        calendar.update();
        Ok(())
    }

    /// Have files be as they were. Returns what they were like until now.
    pub fn restore(&mut self, before: Before) -> io::Result<Before> {
        let mut now = Vec::new();
        for (path, content) in before.into_iter().rev() {
            now.push((path.clone(), std::fs::read(&path).ok()));
            match content {
                Some(content) => {
                    if let Some(folder) = path.parent() {
                        std::fs::create_dir_all(folder)?;
                    }
                    write(&path, content)?;
                }
                None if path.exists() => std::fs::remove_file(&path)?,
                None => {}
            }
        }
        self.update();
        Ok(now)
    }

    fn delete(&mut self, place: usize, id: &str) -> io::Result<()> {
        let calendar = &mut self.calendars[place];
        let path = calendar.find(id).cloned().unwrap_or_default();
        let mut roots = calendar
            .files
            .get(&path)
            .map(|f| f.roots.clone())
            .unwrap_or_default();
        for root in &mut roots {
            root.children
                .retain(|c| !is_event(c) || c.text("UID") != id);
        }
        self.before.push((path.clone(), std::fs::read(&path).ok()));
        let is_empty = |r: &Component| r.children.iter().all(|c| c.name == "VTIMEZONE");
        match calendar.is_folder() && roots.iter().all(is_empty) {
            true => std::fs::remove_file(&path)?,
            false => write_all(&path, &roots)?,
        }
        calendar.update();
        Ok(())
    }

    fn series(&self, id: &str, from: Option<&str>) -> io::Result<(usize, Series)> {
        let missing = || not_found("event");
        let place = self.place_of(id, from)?;
        let calendar = &self.calendars[place];
        let file = calendar.find(id).and_then(|p| calendar.files.get(p));
        let file = file.ok_or_else(missing)?;
        let (_, event) = events(&file.roots)
            .into_iter()
            .find(|e| e.0 == id)
            .ok_or_else(missing)?;
        let series = Series {
            main: event.main.clone(),
            others: event.others.into_iter().cloned().collect(),
        };
        match self.calendars[place].is_read_only {
            true => Err(io::ErrorKind::PermissionDenied.into()),
            false => Ok((place, series)),
        }
    }

    /// Make a new event. Returns its ID.
    pub fn add(&mut self, change: &Change) -> io::Result<String> {
        let (start, end, is_all_day) = change
            .time
            .ok_or_else(|| invalid("The event has no start time."))?;
        let calendar = self.writable(change.calendar.as_deref())?;
        let id = new_id();
        let mut event = Component::new("VEVENT");
        event.set(Line::new("UID", &*id));
        let time = |at| Time {
            at,
            clock: here(is_all_day),
        };
        set_time(&mut event, &time(start), &time(end));
        if let Some(rule) = change.repeat.as_ref().filter(|r| !r.is_empty()) {
            event.set(Line::new("RRULE", &**rule));
        }
        set_texts(&mut event, change);
        touch(&mut event);
        self.insert(calendar, vec![event])?;
        Ok(id)
    }

    /// Change an event, or some of those that it is. Returns the ID of what was changed.
    pub fn change(
        &mut self,
        id: &str,
        from: Option<&str>,
        at: &str,
        scope: Scope,
        change: &Change,
    ) -> io::Result<String> {
        let (place, mut series) = self.series(id, from)?;
        let first = series.start()?.at;
        let at = DateTime::strptime("%Y%m%dT%H%M%S", at).unwrap_or(first);
        let is_single = series.main.line("RRULE").is_none() && series.main.line("RDATE").is_none();
        let scope = match scope {
            _ if is_single => Scope::All,
            Scope::Following if at <= first => Scope::All,
            scope => scope,
        };
        match scope {
            Scope::One => series.change_one(at, change)?,
            Scope::Following => {
                let mut new = series.split(at)?;
                new.change(at, change)?;
                let id = new.main.text("UID");
                self.insert(place, new.all().collect())?;
                self.insert(place, series.all().collect())?;
                return Ok(id);
            }
            Scope::All => series.change(at, change)?,
        }
        let to = change.calendar.as_deref().filter(|_| scope == Scope::All);
        let to = to.map(|to| self.writable(Some(to))).transpose()?;
        match to.filter(|to| *to != place) {
            Some(to) => {
                // First there, so that it is never nowhere
                self.insert(to, series.all().collect())?;
                self.delete(place, id)?;
            }
            None => self.insert(place, series.all().collect())?,
        }
        Ok(id.to_owned())
    }

    pub fn remove(
        &mut self,
        id: &str,
        from: Option<&str>,
        at: &str,
        scope: Scope,
    ) -> io::Result<()> {
        let (place, mut series) = self.series(id, from)?;
        let start = series.start()?;
        let at = DateTime::strptime("%Y%m%dT%H%M%S", at);
        let (Ok(at), true) = (at, scope != Scope::All) else {
            return self.delete(place, id);
        };
        match scope {
            Scope::Following if at <= start.at => return self.delete(place, id),
            Scope::Following => series.end_before(at)?,
            _ => {
                let clock = start.clock;
                series.others.retain(|o| {
                    let id = o.line("RECURRENCE-ID").and_then(Time::parse);
                    id.is_none_or(|id| id.on(&clock) != at)
                });
                series.main.lines.push(Time { at, clock }.line("EXDATE"));
                touch(&mut series.main);
            }
        }
        self.insert(place, series.all().collect())
    }

    /// Copy what is in a file into a calendar. Returns how many events there were.
    pub fn import(&mut self, path: &Path, calendar: Option<&str>) -> io::Result<usize> {
        let place = self.writable(calendar)?;
        let file = File::read(path).ok_or_else(|| invalid("The file couldn’t be read."))?;
        let all = events(&file.roots);
        let count = all.len();
        for (id, event) in all {
            let mut series: Vec<_> = std::iter::once(event.main)
                .chain(event.others)
                .cloned()
                .collect();
            let id = if id.is_empty() { new_id() } else { id };
            series
                .iter_mut()
                .for_each(|e| e.set(Line::text("UID", &id)));
            // One that is there already is changed, wherever that is.
            let is_there = |c: &Calendar| !c.is_read_only && c.find(&id).is_some();
            let place = self.calendars.iter().position(is_there).unwrap_or(place);
            // Descriptions of zones that we don't know are lost, but not of those that we do.
            self.insert(place, series)?;
        }
        Ok(count)
    }

    /// Make a new calendar. Returns its ID.
    pub fn create(&mut self, label: &str) -> io::Result<String> {
        self.make(label, false)
    }

    /// The same for a list of reminders
    pub fn create_list(&mut self, label: &str) -> io::Result<String> {
        self.make(label, true)
    }

    fn make(&mut self, label: &str, is_list: bool) -> io::Result<String> {
        let is_plain = |c: char| c.is_ascii_alphanumeric();
        let name: String = label
            .to_lowercase()
            .chars()
            .map(|c| if is_plain(c) { c } else { '-' })
            .collect();
        let name = match name.trim_matches('-') {
            "" => "calendar",
            name => name,
        };
        let paths = (1..).map(|n| match n {
            1 => self.root.join(name),
            n => self.root.join(format!("{name}-{n}")),
        });
        let path = paths.into_iter().find(|p| !p.exists()).unwrap_or_default();
        // The one that was only there because there were none stays.
        let mut all = self.calendars.iter();
        let first = all.find(|c| !is_list && c.is_folder() && !c.path.exists());
        if let Some(first) = first.map(|c| c.path.clone()).filter(|f| *f != path) {
            std::fs::create_dir_all(first)?;
        }
        std::fs::create_dir_all(&path)?;
        if is_list {
            write(&path.join(FOR_TODOS), "")?;
        }
        write(&path.join("displayname"), label)?;
        let color = COLORS[self.calendars.len() % COLORS.len()];
        write(&path.join("color"), color)?;
        self.update();
        let made = self.calendars.iter().find(|c| c.path == path);
        Ok(made.map(|c| c.id.clone()).unwrap_or_default())
    }

    /// Change the name or color of a calendar, or whether it is shown.
    pub fn set(&mut self, id: &str, name: &str, value: &str) -> io::Result<()> {
        let mut all = self.calendars.iter_mut();
        let calendar = all
            .find(|c| c.id == id)
            .ok_or_else(|| not_found("calendar"))?;
        if calendar.is_folder() {
            std::fs::create_dir_all(&calendar.path)?;
            match name {
                "label" => write(&calendar.path.join("displayname"), value)?,
                "color" => write(&calendar.path.join("color"), value)?,
                "icon" => write(&calendar.path.join(SYMBOL), value)?,
                "order" => write(&calendar.path.join(ORDER), value)?,
                "hidden" if value == "true" => write(&calendar.path.join(HIDDEN), "")?,
                "hidden" if calendar.path.join(HIDDEN).exists() => {
                    std::fs::remove_file(calendar.path.join(HIDDEN))?;
                }
                _ => {}
            }
        } else {
            let Some(mut roots) = calendar.files.get(&calendar.path).map(|f| f.roots.clone())
            else {
                return Err(not_found("file"));
            };
            let line = match name {
                "label" => Line::text("X-WR-CALNAME", value),
                "color" => Line::text("X-APPLE-CALENDAR-COLOR", value),
                "hidden" => Line::new("X-BYO-HIDDEN", value.to_uppercase()),
                "icon" => Line::text("X-BYO-SYMBOL", value),
                "order" => Line::text("X-APPLE-CALENDAR-ORDER", value),
                _ => return Ok(()),
            };
            if let Some(root) = roots.first_mut() {
                root.set(line);
            }
            write_all(&calendar.path, &roots)?;
        }
        calendar.update();
        Ok(())
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
