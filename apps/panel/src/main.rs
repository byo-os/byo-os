//! A bar at the top of the screen, with tray icons, what is playing, the time, and
//! notifications below it. It is an ordinary client that observes the objects of
//! `services/DESKTOP.md`. Any other program can do the same, instead of this one or as well.

mod calendar;
mod controls;
mod draw;
mod system;
mod tasks;
mod weather;
mod windows;

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::parser::parse;
use byo::protocol::{Command, EventKind};
use byo::scanner::{Handler, Scanner};
use byo::tree::{ObjectState, ObjectTree, PropValue};
use byo::{Prop, byo_write};
use byo_kit::bar;

use draw::{LOOK, Part};

/// How long notifications are shown that don't say it.
const TIMEOUT: Duration = Duration::from_secs(6);

/// How far one has to scroll for one step of a wheel, in pixels.
const STEP: f64 = 30.0;

const OBSERVED: [&str; 24] = [
    "window-manager",
    "space",
    "locker",
    "process",
    "application",
    "window-info",
    "notification",
    "action",
    "tray-item",
    "menu",
    "menu-item",
    "media-player",
    "appearance",
    "task",
    "audio-device",
    "radio",
    "network",
    "bluetooth-device",
    "battery",
    "backlight",
    "power-profile",
    "calendars",
    "calendar",
    "weather",
];

type Object = ObjectState;

/// The value of a prop, or nothing.
fn text<'a>(object: &'a Object, name: &str) -> &'a str {
    match object.props.get(name) {
        Some(PropValue::Str(value)) => value,
        _ => "",
    }
}

fn is(object: &Object, name: &str) -> bool {
    object.props.contains_key(name)
}

fn prop<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

/// A notification that is shown by itself, not only in the list.
#[derive(Debug, Default)]
struct Popup {
    /// When its time is over, and how much there is left while someone looks at it.
    until: Option<Instant>,
    left: Option<Duration>,
}

struct Panel<W: Write> {
    out: W,
    tree: ObjectTree,
    /// Numbers for objects, as our own IDs can't have those of others in them. The newest are
    /// last.
    numbers: HashMap<String, u32>,
    last: u32,
    popups: HashMap<String, Popup>,
    /// All notifications are shown.
    is_list_open: bool,
    /// So are all tasks.
    are_tasks_open: bool,
    paces: HashMap<String, tasks::Pace>,
    /// The item whose menu we asked for, and who wants to see it.
    menu: Option<(String, Option<String>)>,
    /// The menu that `byo-popups` shows for us
    popup: Option<String>,
    /// The item of the menu bar whose menu is open, and for whom
    open: Option<(String, Option<String>)>,
    /// The next sequence number of each kind of event.
    seqs: HashMap<String, u64>,
    /// The next sequence number of requests
    requests: u64,
    scrolled: f64,
    /// What is on the screen: each part with its ID.
    drawn: Vec<(&'static str, Vec<Part>)>,
    time: String,
    system: system::System,
    controls: controls::Controls,
    calendar: calendar::Calendar,
    forecast: weather::Forecast,
    windows: windows::Windows,
    /// The logo has its colors, instead of that of the text.
    is_colorful: bool,
}

impl<W: Write> Panel<W> {
    fn new(out: W) -> Self {
        Self {
            out,
            tree: ObjectTree::new(),
            numbers: HashMap::new(),
            last: 0,
            popups: HashMap::new(),
            is_list_open: false,
            are_tasks_open: false,
            paces: HashMap::new(),
            menu: None,
            popup: None,
            open: None,
            seqs: HashMap::new(),
            requests: 0,
            scrolled: 0.0,
            drawn: Vec::new(),
            time: String::new(),
            system: system::System::default(),
            controls: controls::Controls::default(),
            calendar: calendar::Calendar::default(),
            forecast: weather::Forecast::default(),
            windows: windows::Windows::default(),
            is_colorful: false,
        }
    }

    fn batch(&mut self, write: impl FnOnce(&mut Emitter<&mut W>) -> io::Result<()>) {
        let mut em = Emitter::new(&mut self.out);
        if let Err(e) = em.frame(write) {
            tracing::error!("can't write to stdout: {e}");
        }
    }

    fn start(&mut self) {
        self.batch(|em| {
            em.observe_many(&OBSERVED)?;
            em.upsert(
                "reserve",
                "space",
                &[Prop::val("top", draw::HEIGHT.to_string())],
            )?;
            // Apps don't have to show theirs themselves then.
            em.upsert("menu-bar", "menus", &[])?;
            // Others can have its items, too.
            em.upsert("system-menu", system::ID, &[])?;
            em.upsert("shortcut", "menu-key", &[Prop::val("keys", "Meta+F10")])?;
            let keys = "Meta+Alt+Escape Ctrl+Alt+Escape";
            em.upsert("shortcut", "force-key", &[Prop::val("keys", keys)])?;
            for (name, key) in controls::KEYS {
                em.upsert(
                    "shortcut",
                    &format!("key-{name}"),
                    &[Prop::val("keys", key), Prop::flag("while-locked")],
                )?;
            }
            let logo = [Prop::val("key", "logo"), Prop::val("domain", "panel")];
            em.upsert("setting", "logo", &logo)?;
            let hide = [
                Prop::val("domain", "panel"),
                Prop::val("key", "hide"),
                Prop::val("default", "fullscreen"),
            ];
            em.upsert("setting", "hide", &hide)?;
            let quiet = [
                Prop::val("domain", "panel"),
                Prop::val("key", "do-not-disturb"),
                Prop::val("default", "false"),
            ];
            em.upsert("setting", "quiet", &quiet)?;
            let first = [
                Prop::val("domain", "calendar"),
                Prop::val("key", "week-starts-on"),
                Prop::val("default", "auto"),
            ];
            em.upsert("setting", "first-day", &first)?;
            let weather = [
                Prop::val("domain", "panel"),
                Prop::val("key", "weather"),
                Prop::val("default", "true"),
            ];
            em.upsert("setting", weather::SETTING, &weather)?;
            em.raw(draw::FRAME.as_bytes())
        });
        for (i, logo) in draw::LOGOS.iter().enumerate() {
            let logo = format!("\x1b_Ga=t,f=100,i={},q=2;{}\x1b\\", i + 1, logo.trim());
            if let Err(e) = self.out.write_all(logo.as_bytes()) {
                tracing::error!("can't write to stdout: {e}");
            }
        }
    }

    fn number(&mut self, id: &str) -> u32 {
        if let Some(number) = self.numbers.get(id) {
            return *number;
        }
        self.last += 1;
        self.numbers.insert(id.to_owned(), self.last);
        self.last
    }

    /// All of a type, in the order in which they came.
    fn all(&self, kind: &str) -> Vec<&Object> {
        let mut all = self.tree.objects_of_type(kind);
        all.sort_by_key(|o| self.numbers.get(&o.id));
        all
    }

    /// Tell the owner of an object what someone did with it.
    fn tell(&mut self, kind: &str, target: &str, seat: Option<&str>, props: &[Prop]) {
        let seq = self.seqs.entry(kind.to_owned()).or_default();
        let number = *seq;
        *seq += 1;
        let mut props = props.to_vec();
        props.extend(seat.map(|seat| Prop::val("seat", seat)));
        self.batch(|em| em.event(kind, number, target, &props));
    }

    fn update(&mut self, commands: Vec<Command>, now: Instant) {
        let mut objects = Vec::new();
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let handled = !matches!(kind, EventKind::Scroll);
                    let handled = handled.to_string();
                    let name = kind.as_str().to_owned();
                    self.batch(|em| byo_write!(em, !ack {&name} {seq} handled={handled}));
                    self.event(&name, &id, &props, now);
                }
                Command::Upsert { .. }
                | Command::Patch { .. }
                | Command::Destroy { .. }
                | Command::Push { .. }
                | Command::Pop => objects.push(command),
                Command::Message {
                    kind,
                    target,
                    props,
                    ..
                } if kind.as_str() == "choose" && target.ends_with(system::ID) => {
                    let name = prop(&props, "name").unwrap_or_default();
                    self.choose_system(name, prop(&props, "seat"));
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "events" => self.calendar.answer(seq, &props),
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "forecast" => self.forecast.answer(seq, &props),
                Command::Response { props, .. } => {
                    if let Some(error) = prop(&props, "error") {
                        tracing::warn!("the orchestrator says {error}");
                    }
                }
                _ => {}
            }
        }
        for command in &objects {
            if let Command::Upsert { kind, id, props } = command {
                self.number(id);
                let is_urgent = prop(props, "urgency") == Some("critical");
                // The others are in the list.
                if kind == "notification" && (is_urgent || !self.controls.is_quiet) {
                    self.popups.insert(id.to_string(), Popup::default());
                } else if kind == "notification" && props.iter().any(|p| p.key() == "transient") {
                    // Those are only for the moment, and nothing else would end them.
                    let reason = [Prop::val("reason", "expired")];
                    self.tell("close", id, None, &reason);
                }
            }
        }
        self.tree.apply(&objects, str::to_owned, |_, _| ());
        let is_calendars = |c: &Command| {
            matches!(c, Command::Upsert { kind, .. } | Command::Patch { kind, .. }
                if kind == "calendars" || kind == "calendar")
        };
        if self.calendar.is_open && objects.iter().any(is_calendars) {
            self.ask_events();
        }
        let is_weather = |c: &Command| {
            matches!(c, Command::Upsert { kind, .. } | Command::Patch { kind, .. }
                | Command::Destroy { kind, .. } if kind == "weather")
        };
        if objects.iter().any(is_weather) {
            self.follow_weather();
        }
        for command in &objects {
            if let Command::Upsert { kind, id, .. } | Command::Patch { kind, id, .. } = command
                && kind == "task"
                && let Some(task) = self.tree.get(&id.to_string())
            {
                let pace = self.paces.entry(id.to_string()).or_default();
                pace.learn(task, now);
                // Whoever waits for it may not look at it.
                let is_over = matches!(text(task, "state"), "done" | "failed");
                if is_over && !self.are_tasks_open && !self.controls.is_quiet {
                    self.popups.entry(id.to_string()).or_default();
                } else if !is_over {
                    self.popups.remove(&id.to_string());
                }
            }
        }
        for (id, popup) in &mut self.popups {
            if let Some(object) = self.tree.get(id)
                && popup.until.is_none()
                && popup.left.is_none()
            {
                popup.until = timeout(object).map(|t| now + t);
            }
        }

        let tree = &self.tree;
        self.numbers.retain(|id, _| tree.get(id).is_some());
        self.popups.retain(|id, _| tree.get(id).is_some());
        self.paces.retain(|id, _| tree.get(id).is_some());
        self.are_tasks_open &= !tree.objects_of_type("task").is_empty();
        self.menu = self.menu.take().filter(|(id, _)| tree.get(id).is_some());
        if let Some((id, _)) = &self.open
            && id != system::ID
            && !bar::titles(tree).iter().any(|t| t.id == *id)
        {
            self.open_title(None, None);
        }
        let tree = &self.tree;
        self.is_list_open &= !tree.objects_of_type("notification").is_empty();
    }

    /// The object that one of our views is for, such as `note-3`.
    fn object_of(&self, view: &str) -> Option<String> {
        let number: u32 = view.rsplit_once('-')?.1.parse().ok()?;
        if number == system::NUMBER {
            return Some(system::ID.to_owned());
        }
        let found = self.numbers.iter().find(|(_, n)| **n == number);
        found.map(|(id, _)| id.clone())
    }

    fn event(&mut self, kind: &str, view: &str, props: &[Prop], now: Instant) {
        // It may be qualified.
        let view = view.rsplit(':').next().unwrap_or(view);
        let seat = prop(props, "seat");
        let button = prop(props, "button").unwrap_or("0");
        if kind == "pointerdown" && matches!(view, "behind" | "bar") {
            self.close_menu(seat);
            self.is_list_open = false;
            self.are_tasks_open = false;
            self.controls.is_open = false;
            self.calendar.is_open = false;
            self.forecast.close();
            return;
        }
        if self.windows_event(kind, view, props, now) {
            return;
        }
        if self.calendar_event(kind, view, seat) {
            return;
        }
        if self.weather_event(kind, view, seat) {
            return;
        }
        if self.control_event(kind, view, props, now) {
            return;
        }
        if let Some(at) = view.strip_prefix("title-") {
            if kind == "pointerdown" && button == "0" {
                let title = self.object_of(&format!("title-{at}"));
                self.open_title(title, seat);
            }
            return;
        }
        if view.starts_with("drop-") {
            // One that has been replaced may still say something.
            let is_it = self.object_of(view) == self.open.as_ref().map(|(id, _)| id.clone());
            if is_it && kind == "close" {
                self.open_title(None, None);
            } else if is_it && kind == "switch" {
                let to = prop(props, "to").unwrap_or_default();
                let title = self.object_of(to.rsplit(':').next().unwrap_or(to));
                self.open_title(title, seat);
            }
            return;
        }
        match (kind, view) {
            ("activate", "menu-key") => {
                let first = bar::titles(&self.tree).first().map(|t| t.id.clone());
                return self.open_title(first.or(Some(system::ID.to_owned())), seat);
            }
            ("change", "logo") => {
                self.is_colorful = prop(props, "value") == Some("color");
                return;
            }
            ("change", "quiet") => {
                self.controls.is_quiet = prop(props, "value") == Some("true");
                return;
            }
            ("change", "first-day") => {
                let value = prop(props, "value").unwrap_or_default();
                return self.calendar.set_first(value);
            }
            ("change", weather::SETTING) => {
                self.forecast.is_wanted = prop(props, "value") != Some("false");
                return self.follow_weather();
            }
            ("close", "menu") => return self.close_menu(seat),
            ("activate", "ask" | "force") => {
                let seat = seat.map(|s| Prop::val("seat", s.to_owned()));
                let body = format!("{view}-body");
                return self.batch(|em| em.message("focus", &body, seat.as_slice()));
            }
            ("activate", "force-key") => return self.choose_system("force", seat),
            _ => {}
        }
        if kind == "activate"
            && let Some(name) = view.strip_prefix("sys-")
        {
            return self.choose_system(name, seat);
        }
        if self.system_event(kind, view, prop(props, "key").unwrap_or_default()) {
            return;
        }
        if kind == "press" && view == "tasks-app" {
            self.are_tasks_open = false;
            return self.show_tasks(seat);
        }
        if kind == "click" && button == "0" {
            match view {
                "bell" => {
                    self.is_list_open = !self.is_list_open;
                    self.controls.is_open = false;
                    self.calendar.is_open = false;
                    self.forecast.close();
                    self.are_tasks_open = false;
                    // They have been seen now.
                    self.popups.clear();
                    return;
                }
                "tasks" => {
                    self.are_tasks_open = !self.are_tasks_open;
                    self.controls.is_open = false;
                    self.calendar.is_open = false;
                    self.forecast.close();
                    self.is_list_open = false;
                    self.popups.retain(|id, _| !self.paces.contains_key(id));
                    return;
                }
                "scheme" => return self.toggle_scheme(),
                _ => {}
            }
        }
        let Some(id) = self.object_of(view) else {
            return;
        };
        let part = view.split('-').next().unwrap_or(view);
        match (part, kind, button) {
            ("note", "pointerenter", _) => {
                if let Some(popup) = self.popups.get_mut(&id)
                    && let Some(until) = popup.until.take()
                {
                    // It shouldn't go the moment that someone has read it.
                    let left = until.saturating_duration_since(now);
                    popup.left = Some(left.max(Duration::from_secs(1)));
                }
            }
            ("note", "pointerleave", _) => {
                if let Some(popup) = self.popups.get_mut(&id)
                    && let Some(left) = popup.left.take()
                {
                    popup.until = Some(now + left);
                }
            }
            ("note", "click", "0") => {
                if self.tree.get(&id).is_some_and(|o| is(o, "default")) {
                    self.tell("activate", &id, seat, &[]);
                }
            }
            ("task", "click", "0") => {
                if self.tree.get(&id).is_some_and(|o| is(o, "default")) {
                    self.tell("activate", &id, seat, &[]);
                }
            }
            ("hold" | "end", "click", "0") => {
                let state = self.tree.get(&id).map_or("", |o| text(o, "state"));
                let event = match (part, state) {
                    ("hold", "paused") => "resume",
                    ("hold", _) => "pause",
                    (_, "done" | "failed") => "close",
                    _ => "cancel",
                };
                self.tell(event, &id, seat, &[]);
            }
            ("action", "click", "0") => self.tell("activate", &id, seat, &[]),
            ("close", "click", "0") => {
                self.tell("close", &id, seat, &[Prop::val("reason", "dismissed")]);
            }
            ("play" | "next" | "previous" | "raise", "click", "0") => {
                let event = match part {
                    "play" => "play-pause",
                    "raise" => "activate",
                    other => other,
                };
                self.tell(event, &id, seat, &[]);
            }
            ("tray", "click", "0") => {
                let is_menu = self.tree.get(&id).is_some_and(|o| is(o, "menu-only"));
                let was_open = self.menu.as_ref().is_some_and(|(m, _)| *m == id);
                self.close_menu(seat);
                if is_menu && !was_open {
                    self.open_menu(id, seat);
                } else if !is_menu {
                    // Some have nothing but a menu to show then.
                    self.menu = Some((id.clone(), seat.map(str::to_owned)));
                    self.tell("activate", &id, seat, &[]);
                }
            }
            ("tray", "pointerdown", "1") => self.tell("activate-secondary", &id, seat, &[]),
            ("tray", "pointerdown", "2") => {
                self.close_menu(seat);
                self.open_menu(id, seat);
            }
            ("tray", "scroll", _) if prop(props, "phase") != Some("momentum") => {
                let delta = prop(props, "delta-y").and_then(|d| d.parse::<f64>().ok());
                self.scrolled += delta.unwrap_or(0.0);
                let steps = (self.scrolled / STEP).trunc();
                if steps != 0.0 {
                    self.scrolled -= steps * STEP;
                    self.tell(
                        "scroll",
                        &id,
                        seat,
                        &[Prop::val("delta-y", steps.to_string())],
                    );
                }
            }
            _ => {}
        }
    }

    fn ask_events(&mut self) {
        let props = self.calendar.ask(self.requests);
        self.ask("events", "calendar:all", &props);
    }

    /// The clock, and what it opens. Returns whether it was about that.
    fn calendar_event(&mut self, kind: &str, view: &str, seat: Option<&str>) -> bool {
        let is_press = matches!(kind, "click" | "press");
        if view == "time" && is_press {
            self.is_list_open = false;
            self.are_tasks_open = false;
            self.controls.is_open = false;
            self.forecast.close();
            if self.calendar.is_open {
                self.calendar.is_open = false;
            } else {
                self.calendar.open();
                self.ask_events();
            }
            return true;
        }
        if !view.starts_with("cal-") {
            return false;
        }
        if is_press && (view == "cal-app" || view.starts_with("cal-row-")) {
            let mut props = vec![Prop::val("url", self.calendar.link(view))];
            props.extend(seat.map(|seat| Prop::val("seat", seat)));
            self.calendar.is_open = false;
            self.ask("open", "apps:opener", &props);
        } else if is_press && self.calendar.turn(view) {
            self.ask_events();
        }
        true
    }

    /// Say whether the weather can be seen, as nobody asks for it otherwise, and get the newest one.
    fn follow_weather(&mut self) {
        let has_place = self.forecast.has_place(&self.tree);
        if self.forecast.is_viewed != has_place {
            self.forecast.is_viewed = has_place;
            self.batch(|em| match has_place {
                true => em.upsert("weather-viewer", "weather-viewer", &[]),
                false => em.destroy("weather-viewer", "weather-viewer"),
            });
        }
        if !has_place {
            self.forecast.close();
        } else if self.forecast.is_open {
            self.ask_forecast();
        }
    }

    fn ask_forecast(&mut self) {
        self.forecast.ask(self.requests);
        self.ask("forecast", byo_kit::weather::SERVICE, &[]);
    }

    /// The weather, and what it opens. Returns whether it was about that.
    fn weather_event(&mut self, kind: &str, view: &str, seat: Option<&str>) -> bool {
        if view == "weather" && kind == "click" {
            let was_open = self.forecast.is_open;
            self.is_list_open = false;
            self.are_tasks_open = false;
            self.controls.is_open = false;
            self.calendar.is_open = false;
            self.forecast.close();
            if !was_open {
                self.forecast.is_open = true;
                self.ask_forecast();
            }
            return true;
        }
        if !view.starts_with("wx-") {
            return false;
        }
        if view == "wx-app" && kind == "press" {
            let mut props = vec![Prop::val("url", self.forecast.link())];
            props.extend(seat.map(|seat| Prop::val("seat", seat)));
            self.forecast.close();
            self.ask("open", "apps:opener", &props);
        }
        true
    }

    /// Volume, networks and so on. Returns whether it was about that.
    fn control_event(&mut self, kind: &str, view: &str, props: &[Prop], now: Instant) -> bool {
        let seat = prop(props, "seat").map(str::to_owned);
        let orders = if let Some(key) = view.strip_prefix("key-") {
            if matches!(key, "play-pause" | "next" | "previous") {
                let players = self.all("media-player");
                let playing = players.iter().rfind(|p| text(p, "status") == "playing");
                let player = playing.or(players.last()).map(|p| p.id.clone());
                if let Some(player) = player {
                    self.tell(key, &player, seat.as_deref(), &[]);
                }
                return true;
            }
            self.controls.key(key, &self.tree, now)
        } else if view == "controls" {
            match kind {
                "click" => {
                    self.controls.is_open = !self.controls.is_open;
                    self.calendar.is_open = false;
                    self.forecast.close();
                    self.is_list_open = false;
                    self.are_tasks_open = false;
                    Vec::new()
                }
                // As a wheel over the volume does it elsewhere
                _ => {
                    let delta = prop(props, "delta-y").and_then(|d| d.parse::<f64>().ok());
                    self.scrolled += delta.unwrap_or(0.0);
                    if self.scrolled.abs() < STEP {
                        return true;
                    }
                    let key = if self.scrolled < 0.0 {
                        "louder"
                    } else {
                        "quieter"
                    };
                    self.scrolled = 0.0;
                    self.controls.key(key, &self.tree, now)
                }
            }
        } else if view == "ctl-settings" {
            self.controls.is_open = false;
            self.choose_system("settings", seat.as_deref());
            Vec::new()
        } else if view == "ctl-quiet" {
            let is_quiet = prop(props, "checked") == Some("true");
            self.controls.is_quiet = is_quiet;
            let value = [Prop::val("value", is_quiet.to_string())];
            self.batch(|em| em.message("set", "quiet", &value));
            Vec::new()
        } else if view.starts_with("ctl-") {
            self.controls.event(kind, view, props, &self.tree, now)
        } else {
            return false;
        };
        self.batch(|em| {
            let mut orders = orders.iter();
            orders.try_for_each(|o| em.message(o.kind, &o.target, &o.props))
        });
        true
    }

    fn open_menu(&mut self, id: String, seat: Option<&str>) {
        self.tell("open-menu", &id, seat, &[]);
        self.menu = Some((id, seat.map(str::to_owned)));
    }

    fn close_menu(&mut self, seat: Option<&str>) {
        if let Some((id, _)) = self.menu.take() {
            self.tell("close-menu", &id, seat, &[]);
        }
    }

    /// Open one of the menus in the bar, instead of the one that is open.
    fn open_title(&mut self, id: Option<String>, seat: Option<&str>) {
        if id.is_some() {
            self.reveal_bar();
        }
        let old = self.open.take();
        let number = |id: &String| match id.as_str() {
            system::ID => Some(system::NUMBER),
            id => self.numbers.get(id).copied(),
        };
        let gone = old.and_then(|(id, _)| number(&id));
        let titles = bar::titles(&self.tree);
        let new = id.and_then(|id| Some((number(&id)?, id)));
        let all = titles.iter().filter_map(|t| number(&t.id));
        let all: Vec<_> = std::iter::once(system::NUMBER).chain(all).collect();
        let all: Vec<_> = all.iter().map(|n| format!("title-{n}")).collect();
        self.batch(|em| {
            if let Some(gone) = gone {
                em.destroy("popup", &format!("drop-{gone}"))?;
            }
            if let Some((number, id)) = &new {
                let is_system = id == system::ID;
                let mut props = vec![
                    Prop::val("at", format!("title-{number}")),
                    Prop::val("bar", all.join(" ")),
                ];
                props.extend(seat.map(|s| Prop::val("seat", s)));
                let popup = format!("drop-{number}");
                if is_system {
                    em.upsert_with("popup", &popup, &props, |em| {
                        em.raw(system::items().as_bytes())
                    })?;
                } else {
                    props.insert(0, Prop::val("menu", id.clone()));
                    em.upsert("popup", &popup, &props)?;
                }
            }
            Ok(())
        });
        self.open = new.map(|(_, id)| (id, seat.map(str::to_owned)));
    }

    /// Have the menu shown once it is there, for as long as it is.
    fn show_menu(&mut self) {
        let found = self.menu.as_ref().and_then(|(id, seat)| {
            let children = self.tree.get(id)?.children.iter();
            let mut objects = children.filter_map(|c| self.tree.get(c));
            let menu = objects.find(|o| o.kind.as_type() == Some("menu"))?;
            Some((menu.id.clone(), self.numbers.get(id)?, seat.clone()))
        });
        let menu = found.as_ref().map(|(menu, ..)| menu.clone());
        if self.popup == menu {
            return;
        }
        self.popup = menu;
        let Some((menu, number, seat)) = found else {
            return self.batch(|em| em.destroy("popup", "menu"));
        };
        let mut props = vec![
            Prop::val("menu", menu),
            Prop::val("at", format!("tray-{number}")),
        ];
        props.extend(seat.map(|s| Prop::val("seat", s)));
        self.batch(|em| em.upsert("popup", "menu", &props));
    }

    /// The colors of everything, which whoever has the settings knows
    fn look(&self) -> Option<&Object> {
        self.tree.objects_of_type("appearance").pop()
    }

    fn is_dark(&self) -> bool {
        self.look()
            .is_none_or(|l| text(l, "color-scheme") != "light")
    }

    fn toggle_scheme(&mut self) {
        let scheme = if self.is_dark() { "light" } else { "dark" };
        if let Some(id) = self.look().map(|l| l.id.clone()) {
            self.batch(|em| em.message("set", &id, &[Prop::val("color-scheme", scheme)]));
        }
    }

    /// Those whose time is over are only in the list any more, if they are worth it.
    fn expire(&mut self, now: Instant) {
        self.controls.expire(now);
        self.move_bar(now);
        let is_over = |p: &Popup| p.until.is_some_and(|until| until <= now);
        let over = self.popups.iter().filter(|(_, p)| is_over(p));
        let over: Vec<_> = over.map(|(id, _)| id.clone()).collect();
        for id in over {
            self.popups.remove(&id);
            if self
                .tree
                .get(&id)
                .is_some_and(|o| is(o, "transient") || text(o, "state") == "done")
            {
                self.tell("close", &id, None, &[Prop::val("reason", "expired")]);
            }
        }
    }

    fn next_expiry(&self) -> Option<Instant> {
        let popups = self.popups.values().filter_map(|p| p.until);
        let others = [self.controls.next_expiry(), self.next_move()];
        popups.chain(others.into_iter().flatten()).min()
    }

    /// Send what is different from what is on the screen.
    fn draw(&mut self) {
        self.show_menu();
        self.draw_programs(false);
        self.place_bar();
        let new = draw::all(self, &LOOK);
        let mut commands = String::new();
        for (place, parts) in &new {
            let old = self.drawn.iter().find(|(p, _)| p == place);
            let old = old.map(|(_, parts)| parts.as_slice()).unwrap_or_default();
            draw::difference(place, old, parts, &mut commands);
        }
        self.drawn = new;
        if !commands.is_empty() {
            self.batch(|em| em.raw(commands.as_bytes()));
        }
    }
}

fn timeout(notification: &Object) -> Option<Duration> {
    match text(notification, "timeout").parse::<u64>() {
        Ok(0) => None,
        // Nobody can read anything faster.
        Ok(ms) => Some(Duration::from_millis(ms.max(1000))),
        Err(_) if text(notification, "urgency") == "critical" => None,
        Err(_) => Some(TIMEOUT),
    }
}

/// Reads what the orchestrator says.
struct Input(mpsc::Sender<Vec<Command>>);

impl Handler for Input {
    fn on_byo(&mut self, payload: &[u8]) {
        let commands = std::str::from_utf8(payload)
            .map_err(|e| e.to_string())
            .and_then(|p| parse(p).map_err(|e| e.to_string()));
        match commands {
            // Nobody listens any more if everything ends.
            Ok(commands) => drop(self.0.send(commands)),
            Err(e) => tracing::warn!("can't parse: {e}"),
        }
    }
}

fn read(commands: mpsc::Sender<Vec<Command>>) {
    let mut scanner = Scanner::new();
    let mut input = Input(commands);
    let mut buffer = vec![0; 65536];
    loop {
        match io::stdin().read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => scanner.feed(&buffer[..count], &mut input),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                tracing::error!("can't read stdin: {e}");
                break;
            }
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mut panel = Panel::new(io::stdout());
    panel.start();

    let (sender, commands) = mpsc::channel();
    std::thread::spawn(move || read(sender));
    loop {
        let time = jiff::Zoned::now();
        panel.calendar.now = time.datetime();
        panel.time = time.strftime("%a %-d %b  %H:%M").to_string();
        panel.expire(Instant::now());
        panel.draw();
        let minute = Duration::from_secs(60 - time.second().clamp(0, 59) as u64);
        let expiry = panel.next_expiry();
        let expiry = expiry.map(|e| e.saturating_duration_since(Instant::now()));
        match commands.recv_timeout(expiry.map_or(minute, |e| e.min(minute))) {
            Ok(first) => {
                panel.update(first, Instant::now());
                // Whatever else there is, too, before it is drawn
                while let Ok(more) = commands.try_recv() {
                    panel.update(more, Instant::now());
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;
