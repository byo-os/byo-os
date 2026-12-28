//! What the clock opens: a month, and what is next in the calendars.

use std::fmt::Write;

use byo::Prop;
use byo::tree::ObjectTree;
use byo_kit::dates::{self, Event, days_between, plus};
use jiff::civil::{Date, DateTime, Weekday};

use crate::draw::{Look, Part, quote};
use crate::text;

/// How many events there is room for
const MOST: usize = 5;

/// Days of a month, with those around it
const DAYS: i32 = 42;

pub struct Calendar {
    pub is_open: bool,
    pub now: DateTime,
    /// The one whose events are shown, and whose month
    day: Date,
    first: Weekday,
    /// Someone has chosen it, instead of what is usual where they live.
    has_own_first: bool,
    events: Vec<Event>,
    /// The request that wasn't answered yet, as what others say is too old
    asked: Option<u64>,
}

impl Default for Calendar {
    fn default() -> Self {
        Self {
            is_open: false,
            now: DateTime::default(),
            day: Date::default(),
            first: dates::first_day(),
            has_own_first: false,
            events: Vec::new(),
            asked: None,
        }
    }
}

impl Calendar {
    /// Another one with the same settings
    pub fn again(&self) -> Self {
        Self {
            now: self.now,
            first: self.first,
            has_own_first: self.has_own_first,
            ..Self::default()
        }
    }

    pub fn open(&mut self) {
        self.is_open = true;
        self.day = self.now.date();
    }

    fn from(&self) -> Date {
        dates::month_of(self.day, self.first)
    }

    /// What to ask for, with this number
    pub fn ask(&mut self, seq: u64) -> [Prop; 2] {
        self.asked = Some(seq);
        let from = self.from();
        let days = [("from", from), ("to", plus(from, DAYS))];
        days.map(|(name, day)| Prop::val(name, day.to_string()))
    }

    pub fn answer(&mut self, seq: u64, props: &[Prop]) {
        if self.asked == Some(seq) {
            self.asked = None;
            self.events = Event::read_all(props);
        }
    }

    /// What is usual can change, too.
    pub fn follow(&mut self) {
        if !self.has_own_first {
            self.first = dates::first_day();
        }
    }

    pub fn set_first(&mut self, value: &str) {
        self.has_own_first = matches!(value, "monday" | "sunday" | "saturday");
        self.first = match value {
            "monday" => Weekday::Monday,
            "sunday" => Weekday::Sunday,
            "saturday" => Weekday::Saturday,
            _ => dates::first_day(),
        };
    }

    /// Whether there is another month to see now
    pub fn turn(&mut self, view: &str) -> bool {
        let old = self.from();
        let month = |date: Date, months: i32| {
            let first = date.first_of_month();
            let to = first.checked_add(jiff::Span::new().months(months));
            to.unwrap_or(first)
        };
        self.day = match view {
            "cal-back" => month(self.day, -1),
            "cal-next" => month(self.day, 1),
            "cal-today" => self.now.date(),
            _ => match view.strip_prefix("cal-day-").and_then(|n| n.parse().ok()) {
                Some(n) => plus(old, n),
                None => self.day,
            },
        };
        self.from() != old
    }

    /// What the app has to show for a view
    pub fn link(&self, view: &str) -> String {
        let row = view.strip_prefix("cal-row-").and_then(|n| n.parse().ok());
        let shown = self.shown();
        let event = row.and_then(|n: usize| shown.get(n));
        let day = event.map_or(self.day, |e| e.start.date());
        format!("byo-calendar:{day}")
    }

    /// The events of the day, and those after them if it is today
    fn shown(&self) -> Vec<&Event> {
        let is_today = self.day == self.now.date();
        let is_shown = |e: &&Event| match is_today {
            true => e.end > self.now && e.last() >= self.day,
            false => e.start.date() <= self.day && e.last() >= self.day,
        };
        let mut shown: Vec<_> = self.events.iter().filter(is_shown).collect();
        shown.sort_by_key(|e| (e.start.date().max(self.day), !e.is_bar(), e.start));
        shown.truncate(MOST);
        shown
    }
}

fn name_of(day: Date, today: Date) -> String {
    match days_between(today, day) {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        -1 => "Yesterday".to_owned(),
        _ => day
            .strftime(&byo_kit::formats::shown("%A, %-d %B"))
            .to_string(),
    }
}

fn month(calendar: &Calendar, tree: &ObjectTree, look: &Look) -> String {
    let (from, today) = (calendar.from(), calendar.now.date());
    let mut out = String::new();
    let _ = writeln!(
        out,
        "+view cal-head class=\"flex flex-row items-center w-full pl-2\" {{
            +text cal-title content={} class=\"text-sm font-semibold flex-1 min-w-0 {}\"
            +button-group cal-turn {{
                +button cal-back icon=\"sf:chevron.left fd:go-previous\" size=sm events=press
                +button cal-today label=Today size=sm events=press
                +button cal-next icon=\"sf:chevron.right fd:go-next\" size=sm events=press }} }}
         +view cal-names class=\"flex flex-row w-full pt-1\" {{",
        quote(&calendar.day.strftime("%B %Y").to_string()),
        look.text
    );
    for i in 0..7 {
        let _ = writeln!(
            out,
            "+view cal-name-{i} class=\"flex-1 flex justify-center\" {{
                +text cal-name-t-{i} content={} class=\"text-xs {}\" }}",
            plus(from, i).strftime("%a"),
            look.faint
        );
    }
    out += "}\n";
    for week in 0..6 {
        let _ = writeln!(
            out,
            "+view cal-week-{week} class=\"flex flex-row w-full\" {{"
        );
        for n in week * 7..week * 7 + 7 {
            let day = plus(from, n);
            let (back, color) = match day {
                day if day == today => ("bg-accent", "text-on-accent font-semibold"),
                day if day == calendar.day => (look.button, look.text),
                day if day.month() == calendar.day.month() => ("group-hover:bg-hover", look.text),
                _ => ("group-hover:bg-hover", "text-fg-faint"),
            };
            let is_there = |e: &&Event| e.start.date() <= day && e.last() >= day;
            let event = calendar.events.iter().find(is_there);
            let dot = event.map(|e| color_of(e, tree));
            let _ = writeln!(
                out,
                "+view cal-day-{n} events=click class=\"group flex-1 h-[34px] flex flex-col items-center\" {{
                    +view cal-back-{n} class=\"w-7 h-7 rounded-full flex items-center justify-center
                        pointer-events-none {back}\" {{
                        +text cal-text-{n} content={} class=\"text-sm {color}\" }}
                    +view cal-dot-{n} class=\"w-1 h-1 rounded-full rounded-always mt-px pointer-events-none\" {} }}",
                day.day(),
                dot.map_or(String::new(), |c| format!("background-color={}", quote(c)))
            );
        }
        out += "}\n";
    }
    out
}

fn color_of<'a>(event: &Event, tree: &'a ObjectTree) -> &'a str {
    let calendars = tree.objects_of_type("calendar").into_iter();
    let mut colors = calendars
        .filter(|c| c.id.rsplit(':').next() == Some(&event.calendar))
        .map(|c| text(c, "color"));
    colors.next().filter(|c| !c.is_empty()).unwrap_or("#3478f6")
}

/// Only what comes next, if there is anything
pub fn upcoming(calendar: &Calendar, tree: &ObjectTree, look: &Look) -> Option<Part> {
    if calendar.shown().is_empty() {
        return None;
    }
    let commands = format!(
        "+view cal-next-up class=\"flex flex-col w-full p-3 pointer-events-auto {}\" {{ {} }}",
        look.card,
        events(calendar, tree, look)
    );
    Some(Part {
        keeps: true,
        ..Part::new("cal-next-up", commands)
    })
}

/// Always as many rows, as they are changed where they are
fn events(calendar: &Calendar, tree: &ObjectTree, look: &Look) -> String {
    let (shown, today) = (calendar.shown(), calendar.now.date());
    let mut out = String::new();
    let mut last = None;
    for i in 0..MOST {
        let Some(event) = shown.get(i) else {
            let _ = writeln!(
                out,
                "+view cal-of-{i} class=hidden +view cal-row-{i} class=hidden"
            );
            continue;
        };
        let day = event.start.date().max(calendar.day);
        let is_new = last.replace(day) != Some(day);
        let time = match event.is_bar() {
            true => "All day".to_owned(),
            false => event
                .start
                .strftime(&byo_kit::formats::shown("%H:%M"))
                .to_string(),
        };
        let title = match event.title.as_str() {
            "" => "Event",
            title => title,
        };
        let _ = writeln!(
            out,
            "+view cal-of-{i} class=\"{}\" {{
                +text cal-of-t-{i} content={} class=\"text-xs font-semibold {}\" }}
             +view cal-row-{i} events=click class=\"w-full h-8 px-2 rounded-item flex flex-row
                    items-center gap-2.5 hover:bg-hover\" {{
                +view cal-bar-{i} background-color={} class=\"w-1 h-5 rounded-full shrink-0
                    pointer-events-none\"
                +text cal-what-{i} content={} class=\"text-sm truncate flex-1 min-w-0
                    pointer-events-none {}\"
                +text cal-when-{i} content={} class=\"text-xs shrink-0 pointer-events-none {}\" }}",
            if is_new {
                "w-full px-2 pt-1.5 pb-0.5"
            } else {
                "hidden"
            },
            quote(&name_of(day, today)),
            look.faint,
            quote(color_of(event, tree)),
            quote(title),
            look.text,
            quote(&time),
            look.faint
        );
    }
    let _ = writeln!(
        out,
        "+view cal-none class=\"{}\" {{
            +text cal-none-t content=\"No events\" class=\"text-sm {}\" }}",
        if shown.is_empty() {
            "w-full px-2 py-1.5"
        } else {
            "hidden"
        },
        look.faint
    );
    out
}

pub fn card(calendar: &Calendar, tree: &ObjectTree, look: &Look) -> Part {
    let commands = format!(
        "+view cal class=\"flex flex-col p-3 ml-10
                pointer-events-auto {}\" {{
            {}
            +view cal-line class=\"w-full h-px my-1.5 skin-separator\"
            {}
            +view cal-foot class=\"w-full pt-1.5 flex flex-col\" {{
                +button cal-app label=\"Open Calendar\" size=sm variant=ghost events=press }} }}",
        look.card,
        month(calendar, tree, look),
        events(calendar, tree, look)
    );
    Part {
        keeps: true,
        ..Part::new("cal", commands)
    }
}
