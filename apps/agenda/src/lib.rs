//! Shows calendars, and changes what is in them.
//!
//! What is in them comes from `byo-calendar`, see `CALENDAR.md`. This only says which days there are to
//! see, and what someone wants to be different. It draws everything in places that it has worked
//! out itself (`layout.rs`), so it also knows what is where the pointer is.

mod draw;
mod layout;
mod settings;
mod words;

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use byo::pipes::Io;
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::dates::{first_day, read_time};
use byo_kit::mirror;
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::tr;
use byo_kit::{context, device, routes, share};
use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::{ToSpan, Zoned};
use layout::{Event, HOUR, after, days_between, minutes, plus};

const APP: &str = "org.byo.Agenda";

/// What they are called in addresses
const MODES: [(&str, Mode); 3] = [
    ("day", Mode::Day),
    ("week", Mode::Week),
    ("month", Mode::Month),
];

/// Everything is at a quarter of an hour, unless someone writes something else.
const STEP: i32 = 15;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Day,
    Week,
    Month,
}

#[derive(Debug, Clone, PartialEq)]
struct Calendar {
    /// The object, and its name in what the service says
    object: String,
    id: String,
    label: String,
    color: String,
    order: f64,
    is_hidden: bool,
    is_read_only: bool,
}

/// The rest about the event that is chosen
#[derive(Debug, Clone, Default, PartialEq)]
struct Details {
    notes: String,
    url: String,
    repeat: String,
    remind: String,
}

/// What someone does with the pointer
#[derive(Debug, Clone, PartialEq)]
enum Drag {
    /// Something new, from a time on
    New { from: DateTime, to: DateTime },
    /// An event, and by how many minutes or days it would be moved
    Move { event: Event, grabbed: i32, by: i32 },
    /// Its end
    Stretch { event: Event, by: i32 },
}

/// What was asked for
enum Asked {
    Events,
    Results,
    Details,
    /// A change of an event, and whether it is new
    Change(bool),
    /// A new calendar
    Calendar,
    Other,
}

struct Agenda {
    out: SharedOut,
    is_open: bool,
    is_full: bool,
    mode: Mode,
    /// The day that everything is about
    day: Date,
    now: DateTime,
    first: Weekday,
    /// The service, once it is there, and the version of what it knows
    service: Option<(String, String)>,
    tree: ObjectTree,
    calendars: Vec<Calendar>,
    events: Vec<Event>,
    /// What is searched for, and what was found
    text: String,
    results: Vec<Event>,
    chosen: Option<Event>,
    details: Option<Details>,
    /// Which ones are changed, if there are several
    scope: &'static str,
    drag: Option<Drag>,
    settings: Settings,
    /// Sizes of the place for days, and of the window
    space: (f64, f64),
    width: f64,
    /// Whether the calendars are there instead of the days, if there is only space for one
    is_side_shown: bool,
    /// Where a finger was put on the days, while it isn't clear what it does
    touched: Option<(f64, f64)>,
    /// How wide the hours of a week are, without the scroll bar next to them
    hours: f64,
    asked: HashMap<u64, Asked>,
    next: u64,
    /// The calendar whose name is being changed
    renaming: Option<String>,
    /// The calendar for new events, if it is still there
    last: String,
    /// The one with an open menu
    menu: Option<String>,
    /// Whether the hours have to go to the morning
    is_new: bool,
    bar: Parts,
    side: Parts,
    stage: Parts,
    grid: Parts,
    above: Parts,
    titles: Parts,
}

/// `2026-12-24` or `2026-12-24T18:00`
fn write_time(time: DateTime, is_all_day: bool) -> String {
    let format = if is_all_day {
        "%Y-%m-%d"
    } else {
        "%Y-%m-%dT%H:%M"
    };
    time.strftime(format).to_string()
}

impl Agenda {
    fn new(out: SharedOut, now: DateTime) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["calendars", "calendar"])?;
            em.upsert("app", "main", &[val("app-id", APP)])?;
            // The calendar that was chosen last
            let last = [val("domain", "calendar"), val("key", "last-used")];
            em.upsert("setting", "last", &last)
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Calendar"),
            &settings::CARDS,
        );
        settings.start(&out);
        Self {
            out,
            is_open: false,
            is_full: false,
            mode: Mode::Month,
            day: now.date(),
            now,
            first: first_day(),
            service: None,
            tree: ObjectTree::new(),
            calendars: Vec::new(),
            events: Vec::new(),
            text: String::new(),
            results: Vec::new(),
            chosen: None,
            details: None,
            scope: "one",
            drag: None,
            settings,
            space: (0.0, 0.0),
            hours: 0.0,
            width: 0.0,
            is_side_shown: false,
            touched: None,
            asked: HashMap::new(),
            next: 0,
            renaming: None,
            last: String::new(),
            menu: None,
            is_new: true,
            bar: Parts::default(),
            side: Parts::default(),
            stage: Parts::default(),
            grid: Parts::default(),
            above: Parts::default(),
            titles: Parts::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.load();
        self.draw();
    }

    fn close(&mut self) {
        self.settings.close(&self.out);
        self.is_open = false;
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        for parts in [
            &mut self.bar,
            &mut self.side,
            &mut self.stage,
            &mut self.grid,
            &mut self.above,
            &mut self.titles,
        ] {
            parts.clear();
        }
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
            if self.mode != Mode::Month && self.text.is_empty() && std::mem::take(&mut self.is_new)
            {
                // The day begins at about 7, but it is good to see what is now.
                let hour = f64::from(self.now.hour()).clamp(9.0, 18.0) - 2.0;
                let to = [val("y", format!("{}", hour * HOUR))];
                self.page(|page| page.message("scroll-to", "hours", &to));
            }
        }
    }

    fn calendar(&self, id: &str) -> Option<&Calendar> {
        self.calendars.iter().find(|c| c.id == id)
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// Whether there is only space for the numbers of a month, and not for its events
    fn is_small(&self) -> bool {
        self.is_narrow() && self.mode == Mode::Month
    }

    /// The events below a small month
    fn on_day(&self) -> Vec<&Event> {
        layout::on_day(&self.events, self.day)
    }

    /// The days that are shown, with the one after the last
    fn range(&self) -> (Date, Date) {
        let (from, days) = match self.mode {
            Mode::Day => (self.day, 1),
            // As many as there is space for
            Mode::Week if self.is_narrow() => (self.day, if self.width < 330.0 { 1 } else { 3 }),
            Mode::Week => (layout::week_of(self.day, self.first), 7),
            Mode::Month => (layout::month_of(self.day, self.first), 42),
        };
        (from, plus(from, days))
    }

    fn days(&self) -> i32 {
        let (from, to) = self.range();
        days_between(from, to)
    }

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) {
        let Some((service, _)) = self.service.clone() else {
            return;
        };
        self.next += 1;
        self.asked.insert(self.next, asked);
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, &service, props));
    }

    /// Ask for all that is shown.
    fn load(&mut self) {
        let (from, to) = self.range();
        let range = [val("from", from.to_string()), val("to", to.to_string())];
        self.ask("events", &range, Asked::Events);
        if !self.text.is_empty() {
            let text = [val("text", &*self.text), val("limit", "200")];
            self.ask("events", &text, Asked::Results);
        }
        self.load_details();
    }

    fn load_details(&mut self) {
        if let Some(event) = &self.chosen {
            let which = [
                val("id", &*event.id),
                val("at", &*event.at),
                val("from", &*event.calendar),
            ];
            self.ask("event", &which, Asked::Details);
        }
    }

    fn choose(&mut self, event: Option<Event>) {
        let is_same = self
            .chosen
            .as_ref()
            .zip(event.as_ref())
            .is_some_and(|(a, b)| a.is(b));
        if !is_same {
            self.details = None;
            self.scope = "one";
        }
        self.chosen = event;
        self.load_details();
        self.draw();
    }

    fn go(&mut self, day: Date) {
        let before = self.range();
        self.day = day;
        if self.range() != before {
            self.load();
        }
        self.draw();
    }

    fn step(&mut self, by: i32) {
        let day = match self.mode {
            Mode::Day => plus(self.day, by),
            Mode::Week => plus(self.day, self.days() * by),
            Mode::Month => self.day.checked_add(by.months()).unwrap_or(self.day),
        };
        self.go(day);
    }

    /// The days that are shown. An event isn't in it, as only the calendar here knows it.
    fn route(&self) -> String {
        let (mode, _) = MODES.iter().find(|m| m.1 == self.mode).unwrap_or(&MODES[0]);
        routes::of([*mode, &self.day.to_string()])
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let parts = routes::parts(route).unwrap_or_default();
        let (mode, day) = match parts.as_slice() {
            [] if route.starts_with('/') => (self.mode, self.now.date()),
            [name, day] => {
                let mode = MODES.iter().find(|(m, _)| m == name);
                let (Some((_, mode)), Ok(day)) = (mode, day.parse()) else {
                    return false;
                };
                (*mode, day)
            }
            _ => return false,
        };
        self.day = day;
        self.is_side_shown = false;
        self.choose(None);
        self.show(mode);
        true
    }

    fn show(&mut self, mode: Mode) {
        self.is_new = self.mode == Mode::Month;
        self.mode = mode;
        self.text.clear();
        self.load();
        self.draw();
    }

    /// Have an event be different.
    fn change(&mut self, event: &Event, props: &[Prop]) {
        let mut all = vec![
            val("id", &*event.id),
            val("at", &*event.at),
            val("from", &*event.calendar),
            val("scope", self.scope),
        ];
        all.extend(props.iter().cloned());
        self.ask("put", &all, Asked::Change(false));
    }

    fn change_time(&mut self, event: &Event, start: DateTime, end: DateTime, is_all_day: bool) {
        let props = [
            val("start", write_time(start, is_all_day)),
            val("end", write_time(end, is_all_day)),
        ];
        // Until the answer is there, it is already where it was put.
        let is_it = |e: &&mut Event| e.is(event);
        for event in self.events.iter_mut().chain(&mut self.chosen).filter(is_it) {
            (event.start, event.end, event.is_all_day) = (start, end, is_all_day);
        }
        self.change(event, &props);
    }

    fn create(&mut self, start: DateTime, end: DateTime, is_all_day: bool) {
        let mut props = vec![
            val("title", tr!("New Event")),
            val("start", write_time(start, is_all_day)),
            val("end", write_time(end, is_all_day)),
        ];
        // Not in one that can't be seen
        let all = self.calendars.iter();
        let mut all = all.filter(|c| !c.is_hidden && !c.is_read_only);
        let last = all.clone().find(|c| c.id == self.last);
        let calendar = last.or_else(|| all.next());
        props.extend(calendar.map(|c| val("calendar", &*c.id)));
        let remind = self.settings.get("remind");
        if !is_all_day && remind.parse::<u32>().is_ok() {
            props.push(val("remind", remind));
        }
        self.ask("put", &props, Asked::Change(true));
    }

    /// How long new events are, in minutes, if nobody has drawn them
    fn length(&self) -> i32 {
        self.settings.number("length").clamp(1.0, 1440.0) as i32
    }

    /// Something is set to another value.
    fn set(&mut self, key: &str, is_first: bool) {
        let value = self.settings.get(key);
        match key {
            "view" if is_first => {
                let mode = match value {
                    "day" => Mode::Day,
                    "week" => Mode::Week,
                    _ => Mode::Month,
                };
                if mode != self.mode {
                    self.show(mode);
                }
            }
            "week-starts-on" => {
                self.first = match value {
                    "monday" => Weekday::Monday,
                    "sunday" => Weekday::Sunday,
                    "saturday" => Weekday::Saturday,
                    _ => first_day(),
                };
                self.load();
                self.draw();
            }
            _ => {}
        }
    }

    /// The next whole hour of a day
    fn some_time(&self, day: Date) -> DateTime {
        let hour = match day == self.now.date() {
            true => i32::from(self.now.hour()) + 1,
            false => 9,
        };
        after(day, hour.min(23) * 60)
    }

    fn remove(&mut self) {
        let Some(event) = self.chosen.take() else {
            return;
        };
        let which = [
            val("id", &*event.id),
            val("at", &*event.at),
            val("from", &*event.calendar),
            val(
                "scope",
                if event.at.is_empty() {
                    "all"
                } else {
                    self.scope
                },
            ),
        ];
        self.ask("remove", &which, Asked::Other);
        self.draw();
    }

    /// The event that is chosen, as text. Returns whether there is one.
    fn share(&self, seat: &str) -> bool {
        let Some(event) = &self.chosen else {
            return false;
        };
        let details = self.details.as_ref();
        let when = words::span(event.start, event.end, event.is_all_day);
        let notes = details.map_or("", |d| d.notes.trim());
        let lines = [event.title.as_str(), &when, &event.place, notes];
        let lines: Vec<_> = lines.into_iter().filter(|l| !l.is_empty()).collect();
        let mut props = vec![
            val("parent", "w"),
            val("title", &*event.title),
            val("text", lines.join("\n")),
        ];
        let url = details.map(|d| &*d.url).filter(|u| !u.is_empty());
        props.extend(url.map(|u| val("url", u)));
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.put("share", "share", &props));
        true
    }

    /// Something from the menu, the toolbar or a key
    fn act(&mut self, name: &str, seat: &str) -> bool {
        match name {
            "new" => {
                let start = self.some_time(self.day);
                let end = minutes(start.date(), start) + self.length();
                self.create(start, after(start.date(), end), false);
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]))
            }
            "calendar" | "calendar-new" => {
                let label = [val("label", tr!("New Calendar"))];
                self.ask("create", &label, Asked::Calendar);
            }
            "import" => {
                let props = [
                    val("mode", "open"),
                    val("parent", "w"),
                    val(
                        "filters",
                        format!("{}:*.ics;{}:*", tr!("Calendars"), tr!("All")),
                    ),
                ];
                self.page(|page| page.put("file-dialog", "ask", &props));
            }
            "place" => {
                let title = val("title", tr!("Location"));
                let props = [title, val("parent", "w"), flag("modal")];
                self.page(|page| page.put("location-dialog", "where", &props));
            }
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.close(),
            "undo" | "redo" => self.ask(name, &[], Asked::Other),
            "delete" => self.remove(),
            "share" => return self.share(seat),
            "previous" => self.step(-1),
            "next" => self.step(1),
            "today" => {
                self.text.clear();
                self.is_new = true;
                self.go(self.now.date());
            }
            "day" => self.show(Mode::Day),
            "week" => self.show(Mode::Week),
            "month" => self.show(Mode::Month),
            "full" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            "find" => self.page(|page| page.focus("find", seat)),
            "calendars" => {
                self.chosen = None;
                self.is_side_shown = true;
                self.draw();
            }
            "back" => {
                self.is_side_shown = false;
                self.choose(None);
            }
            _ => return false,
        }
        true
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
                }
            }
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                if kind.as_str() == "quit" && id == "main" {
                    return false;
                }
                return self.is_open;
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        if byo_kit::formats::is_new(&commands) && self.is_open {
            let title = [val("title", tr!("Calendar"))];
            self.page(|page| page.patch("app-window", "w", &title));
            self.draw();
        }
        let is_ours = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => kind == "calendars" || kind == "calendar",
            _ => false,
        };
        if commands.iter().any(is_ours) {
            let objects =
                |c: &Command| is_ours(c) || matches!(c, Command::Push { .. } | Command::Pop);
            let objects: Vec<_> = commands.iter().filter(|c| objects(c)).cloned().collect();
            self.tree.apply(&objects, str::to_owned, |_, _| ());
            self.learn();
        }
        commands.into_iter().all(|c| self.command(c))
    }

    fn show_or_hide(&self, calendar: &Calendar) {
        let hidden = [val("hidden", (!calendar.is_hidden).to_string())];
        self.page(|page| page.message("set", &calendar.object, &hidden));
    }

    /// Look at what the service says about calendars.
    fn learn(&mut self) {
        let service = self.tree.objects_of_type("calendars").pop();
        let service = service.map(|s| (s.id.clone(), text(s, "version").to_owned()));
        let calendars = self.tree.objects_of_type("calendar").into_iter();
        let calendars = calendars.map(|c| Calendar {
            object: c.id.clone(),
            id: c.id.rsplit(':').next().unwrap_or_default().to_owned(),
            label: text(c, "label").to_owned(),
            color: text(c, "color").to_owned(),
            order: text(c, "order").parse().unwrap_or(0.0),
            is_hidden: is(c, "hidden"),
            is_read_only: is(c, "read-only"),
        });
        self.calendars = calendars.collect();
        self.calendars.sort_by(|a, b| a.order.total_cmp(&b.order));
        if service != self.service {
            self.service = service;
            self.load();
        }
        self.draw();
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        if let Some(error) = get(props, "error") {
            let is_gone = matches!(asked, Asked::Details);
            tracing::warn!("the calendar says: {error}");
            if is_gone {
                (self.chosen, self.details) = (None, None);
                self.draw();
            } else if !matches!(asked, Asked::Events | Asked::Results) {
                let error = match error {
                    // Nobody has answered.
                    "unhandled" => {
                        tr!(
                            "The calendar service isn’t running, or Calendar isn’t allowed to use it."
                        )
                    }
                    "permission denied" => {
                        tr!("You don’t have permission to change this calendar.")
                    }
                    error => error,
                };
                let note = [
                    val("app", tr!("Calendar")),
                    val("app-id", APP),
                    val("summary", tr!("The action couldn’t be completed")),
                    val("body", error),
                    flag("transient"),
                ];
                self.page(|page| page.put("notification", "error", &note));
                self.load();
            }
            return;
        }
        match asked {
            Asked::Events => {
                self.events = Event::read_all(props);
                if let Some(chosen) = &mut self.chosen
                    && let Some(new) = self.events.iter().find(|e| e.is(chosen))
                {
                    *chosen = new.clone();
                }
            }
            Asked::Results => self.results = Event::read_all(props),
            Asked::Details => {
                let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
                let times = read_time(&text("start")).zip(read_time(&text("end")));
                if let (Some(((start, is_all_day), (end, _))), Some(chosen)) =
                    (times, &mut self.chosen)
                {
                    if text("id") != chosen.id {
                        return;
                    }
                    *chosen = Event {
                        id: text("id"),
                        at: text("at"),
                        calendar: text("calendar"),
                        title: text("title"),
                        place: text("place"),
                        start,
                        end,
                        is_all_day,
                    };
                    self.details = Some(Details {
                        notes: text("notes"),
                        url: text("url"),
                        repeat: text("repeat"),
                        remind: text("remind"),
                    });
                }
            }
            Asked::Change(is_new) => {
                let id = get(props, "id").unwrap_or_default().to_owned();
                if is_new {
                    let nothing = Event {
                        id,
                        at: String::new(),
                        calendar: String::new(),
                        title: String::new(),
                        place: String::new(),
                        start: self.now,
                        end: self.now,
                        is_all_day: false,
                    };
                    self.choose(Some(nothing));
                    // The name comes first.
                    self.page(|page| {
                        page.focus("in-title", "");
                        page.message("select", "in-title", &[val("by", "all")]);
                    });
                    return;
                }
                if let Some(chosen) = self.chosen.as_mut().filter(|c| c.id != id) {
                    // From one on, they are something else now.
                    chosen.id = id;
                    self.scope = "following";
                    self.load_details();
                }
            }
            Asked::Calendar => {
                self.renaming = get(props, "id").map(str::to_owned);
                self.draw();
                self.page(|page| {
                    page.focus("cal-name", "");
                    page.message("select", "cal-name", &[val("by", "all")]);
                });
                return;
            }
            Asked::Other => {}
        }
        self.draw();
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        // The first day is at the right in Arabic and Hebrew, and everything here is measured from there.
        let props = &*mirror::event(props);
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, is_first } => {
                self.set(key, is_first);
                return true;
            }
        }
        match (id, kind) {
            ("main", "open") => {
                self.open();
                for path in get(props, "paths").unwrap_or_default().lines() {
                    self.ask("import", &[val("path", path)], Asked::Other);
                }
                if let Some(day) = get(props, "url").and_then(day_of) {
                    self.go(day);
                }
            }
            ("main", "activate") => self.open(),
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.open();
                return self.act("settings", seat);
            }
            ("main", _) => return false,
            ("last", "change") => value.clone_into(&mut self.last),
            ("error", "close") => self.page(|page| page.remove("notification", "error")),
            ("w", "close") => self.close(),
            ("w", "configure") => {
                device::configured("w", props);
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => self.page(|page| page.focus("body", seat)),
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => return self.go_to(get(props, "route").unwrap_or_default()),
            ("split", "back") => return self.act("back", seat),
            ("body", "resize") => {
                let before = self.range();
                self.width = number(props, "width").unwrap_or(0.0);
                if self.range() != before {
                    self.load();
                }
                self.draw();
            }
            ("stage", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                self.space = (side("width"), side("height"));
                self.draw();
            }
            ("hours", "resize") => {
                let bar = self.bar_width();
                self.hours = number(props, "width").unwrap_or(0.0);
                if self.bar_width() != bar {
                    self.draw();
                }
            }
            ("ask", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "ask"));
                for path in get(props, "paths").unwrap_or_default().lines() {
                    self.ask("import", &[val("path", path)], Asked::Other);
                }
            }
            ("where", "select" | "close") => {
                self.page(|page| page.remove("location-dialog", "where"));
                if kind == "select" {
                    return self.edit("place", &[val("value", words::place(props))]);
                }
            }
            ("find", "input") => {
                value.trim().clone_into(&mut self.text);
                self.results.clear();
                self.load();
                self.draw();
            }
            ("grid" | "days" | "above", _) => return self.pointer(id, kind, props, seat),
            ("mini", "pointerdown") => {
                let at = |name| number(props, name).unwrap_or(0.0);
                let column = (at("x") / (at("width").max(1.0) / 7.0)).clamp(0.0, 6.0) as i32;
                let row = (at("y") / (at("height").max(1.0) / 6.0)).clamp(0.0, 5.0) as i32;
                let from = layout::month_of(self.day, self.first);
                self.go(plus(from, row * 7 + column));
            }
            // Enter in the list, below its heading
            ("calendars", "open") => {
                let at = number(props, "index").unwrap_or(0.0) as usize;
                let calendar = at.checked_sub(1).and_then(|i| self.calendars.get(i));
                if let Some(calendar) = calendar.cloned() {
                    self.show_or_hide(&calendar);
                }
            }
            ("cal-name", "change") => {
                if let Some(id) = self.renaming.take()
                    && let Some(object) = self.calendar(&id).map(|c| c.object.clone())
                    && !value.trim().is_empty()
                {
                    let label = [val("label", value.trim())];
                    self.page(|page| page.message("set", &object, &label));
                }
                self.draw();
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("cal-menu", "close") => self.page(|page| page.remove("popup", "cal-menu")),
            _ if id.starts_with("in-") => return self.edit(&id[3..], props),
            _ => match (id.split_once('-'), kind) {
                (Some(("do", name)), "press" | "activate") => return self.act(name, seat),
                (Some(("menu" | "pop", name)), "activate") => {
                    let name = name.to_owned();
                    return self.act(&name, seat);
                }
                (Some(("at", day)), "click") => {
                    let i = day.strip_prefix("day-").and_then(|i| i.parse().ok());
                    let event = i.and_then(|i: usize| self.on_day().get(i).copied());
                    if let Some(event) = event.cloned() {
                        self.choose(Some(event));
                    }
                }
                (Some(("result", i)), "click") => {
                    let event = i.parse().ok().and_then(|i: usize| self.results.get(i));
                    if let Some(event) = event.cloned() {
                        self.day = event.start.date();
                        self.choose(Some(event));
                        self.load();
                    }
                }
                (Some(("cal", i)), "pointerdown") => {
                    let calendar = i.parse().ok().and_then(|i: usize| self.calendars.get(i));
                    let Some(calendar) = calendar.cloned() else {
                        return false;
                    };
                    if number(props, "button") == Some(2.0) {
                        self.menu = Some(calendar.id.clone());
                        self.page(|page| draw::calendar_menu(&calendar, props, page));
                        return true;
                    }
                    self.show_or_hide(&calendar);
                }
                (Some(("color", color)), "activate") => {
                    let menu = self.menu.clone().unwrap_or_default();
                    if let Some(object) = self.calendar(&menu).map(|c| c.object.clone()) {
                        let color = [val("color", format!("#{color}"))];
                        self.page(|page| page.message("set", &object, &color));
                    }
                }
                (Some(("cal", "rename")), "activate") => {
                    self.renaming = self.menu.clone();
                    self.draw();
                    self.page(|page| page.focus("cal-name", seat));
                }
                _ => return false,
            },
        }
        true
    }

    /// The day that was meant with `more`, and what is at a point. `days` is a month, `above` what is
    /// above the hours, and `grid` the hours.
    fn at(&self, view: &str, x: f64, y: f64) -> (DateTime, Option<Event>, bool) {
        let (from, to) = self.range();
        let days = days_between(from, to);
        let width = self.grid_width();
        let day = |width: f64, days: i32| {
            let column = width.max(1.0) / f64::from(days);
            ((x / column).floor() as i32).clamp(0, days - 1)
        };
        let start = |day: i32| after(from, day * 1440);
        let event = |i: usize| self.events.get(i).cloned();
        match view {
            "grid" => {
                let minute = (y / HOUR * 60.0).clamp(0.0, 1439.0) as i32;
                let shown = layout::hours(&self.events, from, days, width);
                let found = shown.iter().rev().find(|s| s.has(x, y));
                let is_end = found.is_some_and(|s| y > s.y + s.height - 7.0 && s.height > 16.0);
                let time = after(from, day(width, days) * 1440 + minute);
                (time, found.and_then(|s| event(s.event)), is_end)
            }
            "above" => {
                let (shown, _) = layout::bars(&self.events, from, days, width);
                let found = shown.iter().find(|s| s.has(x, y));
                (
                    start(day(width, days)),
                    found.and_then(|s| event(s.event)),
                    false,
                )
            }
            _ if self.is_small() => {
                let row = (y / draw::small_week(self.space.1)).floor() as i32;
                let day = row.clamp(0, 5) * 7 + day(self.space.0, 7);
                (start(day), None, false)
            }
            _ => {
                let (height, rows) = draw::week_size(self.space.1);
                let row = ((y / height).floor() as i32).clamp(0, 5);
                let first = plus(from, row * 7);
                let day = day(self.space.0, 7);
                let (shown, more) = layout::week(&self.events, first, self.space.0, rows);
                let y = y - f64::from(row) * height - draw::NUMBER;
                let found = shown.iter().find(|s| s.has(x, y));
                let is_more = more[day as usize] > 0 && y >= (rows - 1) as f64 * layout::LINE;
                (
                    start(row * 7 + day),
                    found.and_then(|s| event(s.event)),
                    is_more,
                )
            }
        }
    }

    fn grid_width(&self) -> f64 {
        (self.space.0 - self.bar_width() - draw::GUTTER).max(1.0)
    }

    /// How wide the scroll bar next to the hours is, if it has its own space
    fn bar_width(&self) -> f64 {
        let bar = self.space.0 - self.hours;
        // While the window changes, one of both sizes may still be the old one.
        if (1.0..40.0).contains(&bar) { bar } else { 0.0 }
    }

    /// A finger was lifted from the days again, without having scrolled. Going to the side turns the page.
    fn touched(&mut self, view: &str, start: (f64, f64), (x, y): (f64, f64)) {
        let (dx, dy) = (x - start.0, y - start.1);
        if dx.abs() > 60.0 && dx.abs() > 2.0 * dy.abs() {
            return self.step(if dx < 0.0 { 1 } else { -1 });
        }
        if dx.hypot(dy) > 10.0 {
            return;
        }
        let (time, event, is_more) = self.at(view, x, y);
        if self.is_small() {
            return self.go(time.date());
        }
        if view == "days" && event.is_none() {
            self.day = time.date();
            if is_more {
                return self.show(Mode::Day);
            }
        }
        self.choose(event);
    }

    fn pointer(&mut self, view: &str, kind: &str, props: &[Prop], seat: &str) -> bool {
        let at = |name| number(props, name).unwrap_or(0.0);
        let (x, y) = (at("x"), at("y"));
        let is_hours = view == "grid";
        match kind {
            // Fingers scroll and swipe there, so they don't draw or move events.
            "pointerdown"
                if at("button") == 0.0 && (device::is_finger("w", props) || self.is_small()) =>
            {
                self.touched = Some((x, y));
                self.page(|page| page.focus("body", seat));
            }
            "pointerup" if self.touched.is_some() => {
                if let Some(start) = self.touched.take() {
                    self.touched(view, start, (x, y));
                }
            }
            "pointerdown" if at("button") == 0.0 => {
                let (time, event, is_special) = self.at(view, x, y);
                self.page(|page| {
                    page.focus("body", seat);
                    page.message("capture", view, &[]);
                });
                if view == "days" && is_special {
                    self.day = time.date();
                    self.show(Mode::Day);
                    return true;
                }
                let can_change = event.as_ref().and_then(|e| self.calendar(&e.calendar));
                let can_change = can_change.is_some_and(|c| !c.is_read_only);
                self.drag = match &event {
                    Some(event) if can_change && is_hours && is_special => Some(Drag::Stretch {
                        event: event.clone(),
                        by: 0,
                    }),
                    Some(event) if can_change => Some(Drag::Move {
                        event: event.clone(),
                        grabbed: minutes(self.range().0, time),
                        by: 0,
                    }),
                    Some(_) => None,
                    None if is_hours => {
                        let from = self.range().0;
                        let start = after(from, minutes(from, time) / STEP * STEP);
                        Some(Drag::New {
                            from: start,
                            to: start,
                        })
                    }
                    None => None,
                };
                if event.is_none() && view == "days" {
                    self.day = time.date();
                }
                self.choose(event);
            }
            "pointerdown" if at("button") == 2.0 => {
                let (time, event, _) = self.at(view, x, y);
                // It was held.
                if self.touched.take().is_some() && event.is_none() {
                    self.day = time.date();
                }
                let has_one = event.is_some();
                self.choose(event);
                let items = [
                    ("new", tr!("New Event"), true),
                    ("-", "", true),
                    ("share", share::LABEL, has_one),
                    ("-", "", true),
                    ("delete", tr!("Delete"), has_one),
                ];
                self.page(|page| context::open("popup", props, &items, page));
            }
            "pointermove" => {
                let (from, _) = self.range();
                if self.drag.is_none() {
                    return false;
                }
                let time = self.at(view, x, y).0;
                let old = self.drag.clone();
                match &mut self.drag {
                    Some(Drag::New { from: start, to }) => {
                        // It stays on its day.
                        let end = minutes(start.date(), time).clamp(0, 1439);
                        *to = after(start.date(), (end + STEP - 1) / STEP * STEP);
                    }
                    Some(Drag::Move { grabbed, by, .. }) => {
                        let step = if is_hours { STEP } else { 1440 };
                        let moved = f64::from(minutes(from, time) - *grabbed);
                        *by = (moved / f64::from(step)).round() as i32 * step;
                    }
                    Some(Drag::Stretch { event, by }) => {
                        let end = minutes(event.start.date(), time) + STEP / 2;
                        let end = (end / STEP * STEP)
                            .max(minutes(event.start.date(), event.start) + STEP);
                        *by = end - minutes(event.start.date(), event.end);
                    }
                    None => {}
                }
                if old != self.drag {
                    self.draw();
                }
            }
            "pointerup" => match self.drag.take() {
                Some(Drag::New { from, to }) if from != to => {
                    self.create(from.min(to), from.max(to), false);
                }
                Some(Drag::Move { event, by, .. }) if by != 0 => {
                    let day = event.start.date();
                    let start = after(day, minutes(day, event.start) + by);
                    let end = after(day, minutes(day, event.end) + by);
                    self.change_time(&event, start, end, event.is_all_day);
                    self.draw();
                }
                Some(Drag::Stretch { event, by }) if by != 0 => {
                    let day = event.start.date();
                    let end = after(day, minutes(day, event.end) + by);
                    self.change_time(&event, event.start, end, false);
                    self.draw();
                }
                _ => {}
            },
            "pointercancel" => {
                self.touched = None;
                self.drag = None;
                self.draw();
            }
            "dblclick" => {
                let (time, event, _) = self.at(view, x, y);
                if event.is_some() {
                    self.page(|page| page.focus("in-title", seat));
                } else if view == "above" {
                    let end = plus(time.date(), 1).to_datetime(Time::MIN);
                    self.create(time, end, true);
                } else {
                    let from = self.range().0;
                    let start = match is_hours {
                        true => after(from, minutes(from, time) / 30 * 30),
                        false => self.some_time(time.date()),
                    };
                    let end = after(start.date(), minutes(start.date(), start) + self.length());
                    self.create(start, end, false);
                }
            }
            _ => return false,
        }
        true
    }

    /// Something in the form for the chosen event
    fn edit(&mut self, name: &str, props: &[Prop]) -> bool {
        let Some(event) = self.chosen.clone() else {
            return false;
        };
        let value = get(props, "value").unwrap_or_default();
        let details = self.details.clone().unwrap_or_default();
        let (day, last) = (event.start.date(), event.last());
        match name {
            "title" | "place" | "url" | "notes" => {
                let old = match name {
                    "title" => &event.title,
                    "place" => &event.place,
                    "url" => &details.url,
                    _ => &details.notes,
                };
                if old != value {
                    self.change(&event, &[val(name, value)]);
                }
            }
            "scope" => {
                self.scope = match value {
                    "following" => "following",
                    "all" => "all",
                    _ => "one",
                };
            }
            "whole" => {
                let is_all_day = get(props, "checked") == Some("true");
                let (start, end) = match is_all_day {
                    true => (
                        day.to_datetime(Time::MIN),
                        plus(last, 1).to_datetime(Time::MIN),
                    ),
                    false => (after(day, 9 * 60), after(last, 10 * 60)),
                };
                self.change_time(&event, start, end, is_all_day);
            }
            "from-day" => match words::date(value, day) {
                Some(to) => {
                    let by = days_between(day, to) * 1440;
                    let moved = |time| after(day, minutes(day, time) + by);
                    self.change_time(
                        &event,
                        moved(event.start),
                        moved(event.end),
                        event.is_all_day,
                    );
                }
                None => self.forget_text(),
            },
            "to-day" => match words::date(value, last).filter(|to| *to >= day) {
                Some(to) => {
                    let by = days_between(last, to) * 1440;
                    let end = after(day, minutes(day, event.end) + by).max(event.start);
                    self.change_time(&event, event.start, end, event.is_all_day);
                }
                None => self.forget_text(),
            },
            "from-time" => match words::time(value) {
                Some(time) => {
                    let start = day.to_datetime(time);
                    let by = minutes(day, start) - minutes(day, event.start);
                    let end = after(day, minutes(day, event.end) + by);
                    self.change_time(&event, start, end, false);
                }
                None => self.forget_text(),
            },
            "to-time" => match words::time(value) {
                Some(time) => {
                    let mut end = event.end.date().to_datetime(time);
                    if end < event.start {
                        // Such as from 22 to 1
                        end = plus(event.start.date(), 1).to_datetime(time);
                    }
                    self.change_time(&event, event.start, end, false);
                }
                None => self.forget_text(),
            },
            "repeat" | "until" => {
                let (every, end) = words::split_rule(&details.repeat, day);
                // Its number in the list. The one after the last is what there is already.
                let rule = value.parse().ok().and_then(|i: usize| words::RULES.get(i));
                let (every, end) = match name {
                    "repeat" => (rule.map_or(every.as_str(), |r| r.0), end.as_str()),
                    _ => (every.as_str(), value),
                };
                let Some(rule) = words::with_end(every, end, day) else {
                    self.forget_text();
                    return true;
                };
                if rule != details.repeat {
                    // Only all of them can repeat differently.
                    if !event.at.is_empty() && self.scope == "one" {
                        self.scope = "following";
                    }
                    self.change(&event, &[val("repeat", rule)]);
                }
            }
            "calendar" => {
                self.scope = "all";
                value.clone_into(&mut self.last);
                self.page(|page| page.message("set", "last", &[val("value", value)]));
                self.change(&event, &[val("calendar", value)]);
            }
            "remind" => self.change(&event, &[val("remind", value.replace("none", ""))]),
            "delete" => self.remove(),
            _ => return false,
        }
        self.draw();
        true
    }

    /// Someone has written something that can't be, so what was there comes back.
    fn forget_text(&mut self) {
        self.page(|page| page.remove("scroll-view", "event-scroll"));
        self.side.clear();
        self.draw();
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        let is_in_field = get(props, "target").is_some_and(|t| t != "body");
        let is_other = ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m));
        if is_in_field || is_other {
            return false;
        }
        let week = if self.mode == Mode::Month { 7 } else { 0 };
        match get(props, "key").unwrap_or_default() {
            "ArrowLeft" => self.go(plus(self.day, -1)),
            "ArrowRight" => self.go(plus(self.day, 1)),
            "ArrowUp" if week > 0 => self.go(plus(self.day, -week)),
            "ArrowDown" if week > 0 => self.go(plus(self.day, week)),
            "PageUp" => self.step(-1),
            "PageDown" => self.step(1),
            "Home" | "t" => return self.act("today", seat),
            "d" => self.show(Mode::Day),
            "w" => self.show(Mode::Week),
            "m" => self.show(Mode::Month),
            "n" => return self.act("new", seat),
            "Delete" | "Backspace" => self.remove(),
            "Enter" if self.chosen.is_some() => self.page(|page| page.focus("in-title", seat)),
            "Escape" if self.drag.take().is_some() => self.draw(),
            "Escape" if self.chosen.is_some() => self.choose(None),
            _ => return false,
        }
        true
    }
}

/// `byo-calendar:2026-12-24`
fn day_of(url: &str) -> Option<Date> {
    url.strip_prefix("byo-calendar:")?.parse().ok()
}

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let mut agenda = Agenda::new(SharedOut::new(io.output), Zoned::now().datetime());
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| drop(sender.send(commands)))
    });
    let mut files = Vec::new();
    let mut wants_settings = false;
    for arg in args {
        match day_of(&arg) {
            Some(day) => agenda.day = day,
            None if arg == "--settings" => wants_settings = true,
            None => files.extend(std::path::absolute(arg)),
        }
    }
    agenda.open();
    if wants_settings {
        agenda.act("settings", "");
    }
    loop {
        let wait = 60 - Zoned::now().second().clamp(0, 59) as u64;
        match inputs.recv_timeout(Duration::from_secs(wait)) {
            Ok(commands) => {
                if !agenda.commands(commands) {
                    break;
                }
                if agenda.service.is_some() {
                    for file in std::mem::take(&mut files) {
                        let path = [val("path", file.to_string_lossy())];
                        agenda.ask("import", &path, Asked::Other);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                let now = Zoned::now().datetime();
                // Whoever looks at today still does tomorrow.
                if agenda.day == agenda.now.date() && now.date() != agenda.now.date() {
                    agenda.day = now.date();
                    agenda.load();
                }
                agenda.now = now;
                agenda.draw();
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    0
}

#[cfg(test)]
mod tests;
