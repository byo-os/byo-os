//! A bar at the top of the screen, with tray icons, what is playing, the time, and
//! notifications below it. It is an ordinary client that observes the objects of
//! `services/DESKTOP.md`. Any other program can do the same, instead of this one or as well.

mod apart;
mod calendar;
mod controls;
mod draw;
mod live;
mod menus;
mod parts;
mod phone;
mod screens;
mod system;
mod taskbar;
mod tasks;
mod tray;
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
use byo::tree::ObjectTree;
use byo::{Prop, byo_write};
use byo_kit::objects::{Object, is, text};
use byo_kit::opening::{asked_by, new_token};

use draw::{LOOK, Part};

/// How long notifications are shown that don't say it.
const TIMEOUT: Duration = Duration::from_secs(6);

/// How far one has to scroll for one step of a wheel, in pixels.
const STEP: f64 = 30.0;

const OBSERVED: [&str; 29] = [
    "device-use",
    "reserve",
    "status-area",
    "screen",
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
    "camera-use",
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

/// What there is on the monitors, or on one phone. See `parts.rs`.
struct Panel<W: Write> {
    out: W,
    tree: ObjectTree,
    /// The screen of the phone that this one is for, unless it is the first part
    own: Option<String>,
    role: apart::Role,
    /// Someone uses the screen of another part, where notifications come then.
    is_unused: bool,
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
    /// The next sequence number of each kind of event
    seqs: apart::Counts,
    scrolled: f64,
    /// What is on the screen: each part with its ID.
    drawn: Vec<(String, Vec<Part>)>,
    time: String,
    clock: Clock,
    system: system::System,
    controls: controls::Controls,
    calendar: calendar::Calendar,
    forecast: weather::Forecast,
    windows: windows::Windows,
    screens: screens::Screens,
    tray: tray::Tray,
    floating: menus::Floating,
    phone: phone::Phone,
    /// The logo has its colors, instead of that of the text.
    is_colorful: bool,
}

impl<W: Write> Panel<W> {
    fn new(out: W) -> Self {
        Self {
            out,
            tree: ObjectTree::new(),
            own: None,
            role: apart::Role::default(),
            is_unused: false,
            numbers: HashMap::new(),
            last: 0,
            popups: HashMap::new(),
            is_list_open: false,
            are_tasks_open: false,
            paces: HashMap::new(),
            menu: None,
            popup: None,
            open: None,
            seqs: apart::Counts::default(),
            scrolled: 0.0,
            drawn: Vec::new(),
            time: String::new(),
            clock: Clock::default(),
            system: system::System::default(),
            controls: controls::Controls::default(),
            calendar: calendar::Calendar::default(),
            forecast: weather::Forecast::default(),
            windows: windows::Windows::default(),
            screens: screens::Screens::default(),
            tray: tray::Tray::default(),
            floating: menus::Floating::default(),
            phone: phone::Phone::default(),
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
        byo_kit::formats::begin();
        self.batch(|em| {
            em.observe_many(&OBSERVED)?;
            em.observe(byo_kit::formats::OBSERVED)?;
            em.upsert(
                "reserve",
                "space",
                &[Prop::val("top", draw::HEIGHT.to_string())],
            )?;
            // Apps don't have to show theirs themselves then.
            em.upsert("menu-bar", "menu-bar", &[])?;
            // Others can have its items, too.
            em.raw(system::menu().as_bytes())?;
            let keys = [Prop::val("keys", "Meta+F10 Ctrl+F2 GamepadNorth")];
            em.upsert("shortcut", "menu-key", &keys)?;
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
            let keyboard = [
                Prop::val("domain", "keyboard"),
                Prop::val("key", "show"),
                Prop::val("default", "auto"),
            ];
            em.upsert("setting", "keyboard", &keyboard)?;
            let controller = [
                Prop::val("domain", "controllers"),
                Prop::val("key", "show"),
                Prop::val("default", "auto"),
            ];
            em.upsert("setting", "controller", &controller)?;
            let first = [
                Prop::val("domain", "calendar"),
                Prop::val("key", "week-starts-on"),
                Prop::val("default", "auto"),
            ];
            em.upsert("setting", "first-day", &first)?;
            for (key, default) in [
                ("clock-weekday", "true"),
                ("clock-date", "true"),
                ("clock-seconds", "false"),
            ] {
                let props = [
                    Prop::val("domain", "panel"),
                    Prop::val("key", key),
                    Prop::val("default", default),
                ];
                em.upsert("setting", key, &props)?;
            }
            for (key, props) in tray::settings() {
                em.upsert("setting", key, &props)?;
            }
            em.raw(draw::BAR.as_bytes())?;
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
        let number = self.seqs.next(kind);
        let mut props = props.to_vec();
        props.extend(seat.map(|seat| Prop::val("seat", seat)));
        self.batch(|em| em.event(kind, number, target, &props));
    }

    /// Someone has pressed what an object of a program is shown as, so a window that it opens comes out of that. `by` is the event
    /// for it. Our services only pass on the place, as the window is that of an app.
    fn activate(&mut self, id: &str, by: &[Prop]) {
        let mut props = asked_by(by);
        let client = id.split(':').next().unwrap_or_default();
        let is_app = client.starts_with("app-");
        let place = props.iter().position(|p| p.key() == "from");
        if let Some(place) = place.filter(|_| is_app || client == "dbus") {
            let mut opens = vec![props.remove(place)];
            let manager = self.manager().map(|m| m.id.clone());
            let token = manager.zip(new_token());
            if let Some((manager, token)) = token {
                let token = Prop::val("token", token);
                props.push(token.clone());
                opens.push(token);
                opens.extend(is_app.then(|| Prop::val("client", client.to_owned())));
                self.batch(|em| em.message("opens", &manager, &opens));
            }
        }
        self.tell("activate", id, None, &props);
    }

    fn update(&mut self, commands: Vec<Command>, now: Instant) {
        let mut objects = Vec::new();
        self.notice_lost(&commands);
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let name = kind.as_str().to_owned();
                    let is_left = prop(&props, "button").unwrap_or("0") == "0";
                    let view = id.rsplit(':').next().unwrap_or_default();
                    // What is pressed may be dragged, together with the slot that it is in.
                    let is_slot = name == "pointerdown" && view.starts_with("slot-");
                    let is_icon = name == "pointerdown" && view.starts_with("tray-");
                    let goes_on = is_icon && is_left || is_slot && !is_left;
                    let handled = !goes_on && !matches!(kind, EventKind::Scroll);
                    let handled = handled.to_string();
                    let is_grip = name == "pointerdown" && self.phone.captures(view);
                    let captures = (is_slot || is_grip) && is_left;
                    self.batch(|em| {
                        byo_write!(em, !ack {&name} {seq} handled={handled}
                            if captures { capture="true" })
                    });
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
                    self.choose_system(name, &props);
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
        // Someone uses another of their devices, which shows them, too.
        let uses = self.tree.objects_of_type("device-use");
        let is_elsewhere = uses.iter().any(|u| is(u, "elsewhere"));
        for command in &objects {
            if let Command::Upsert { kind, id, props } = command {
                self.number(id);
                let is_urgent = prop(props, "urgency") == Some("critical");
                // The others are in the list, or on the screen that someone uses.
                if kind != "notification" || self.is_unused {
                    continue;
                }
                if props.iter().any(|p| p.key() == "quiet") {
                    continue;
                }
                if is_urgent || !(self.controls.is_quiet || is_elsewhere) {
                    self.popups.insert(id.to_string(), Popup::default());
                } else if props.iter().any(|p| p.key() == "transient") {
                    // Those are only for the moment, and nothing else would end them.
                    let reason = [Prop::val("reason", "expired")];
                    self.tell("close", id, None, &reason);
                }
            }
        }
        if byo_kit::formats::is_new(&objects) {
            // All else is drawn again anyway.
            self.batch(|em| em.raw(system::menu().as_bytes()));
        }
        let has = |tree: &ObjectTree, kind| !tree.objects_of_type(kind).is_empty();
        let had = ["task", "notification"].map(|kind| has(&self.tree, kind));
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
                if is_over && self.is_unused {
                    continue;
                }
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

        if let Some((id, _)) = &self.open
            && id != system::ID
            && !self.has_title(id)
        {
            // This needs the number of what may be gone.
            self.open_title(None, None);
        }
        let tree = &self.tree;
        self.numbers.retain(|id, _| tree.get(id).is_some());
        self.popups.retain(|id, _| tree.get(id).is_some());
        self.paces.retain(|id, _| tree.get(id).is_some());
        // Nobody has to close the list once the last one is gone. An empty one was opened to have a look.
        let is_over = |kind, had| had && !has(tree, kind);
        self.are_tasks_open &= !is_over("task", had[0]);
        self.is_list_open &= !is_over("notification", had[1]);
        self.menu = self.menu.take().filter(|(id, _)| tree.get(id).is_some());
    }

    /// Someone has seen what popped up.
    fn see_popups(&mut self) {
        // Those that are only for the moment still have to end.
        let tree = &self.tree;
        (self.popups).retain(|id, _| tree.get(id).is_some_and(|o| is(o, "transient")));
    }

    /// The object that one of our views is for, such as `note-3`.
    fn object_of(&self, view: &str) -> Option<String> {
        let number: u32 = view.rsplit_once('-')?.1.parse().ok()?;
        if number == system::NUMBER {
            return Some(system::ID.to_owned());
        }
        if number == menus::NUMBER {
            return Some(menus::ID.to_owned());
        }
        let found = self.numbers.iter().find(|(_, n)| **n == number);
        found.map(|(id, _)| id.clone())
    }

    fn event(&mut self, kind: &str, view: &str, props: &[Prop], now: Instant) {
        // It may be qualified.
        let view = view.rsplit(':').next().unwrap_or(view);
        let seat = prop(props, "seat");
        let button = prop(props, "button").unwrap_or("0");
        if self.phone_event(kind, view, props, now) {
            return;
        }
        if kind == "pointerdown" && matches!(view, "behind" | "bar") {
            self.close_menu(seat);
            return self.close_cards();
        }
        if self.screens_event(kind, view, props) || self.tray_event(kind, view, props, now) {
            return;
        }
        if self.windows_event(kind, view, props, now) || self.floating_event(kind, view, props) {
            return;
        }
        if self.live_event(kind, view) {
            return;
        }
        if self.calendar_event(kind, view, props) {
            return;
        }
        if self.weather_event(kind, view, props) {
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
            ("activate", "menu-key") => return self.open_first(seat),
            ("change", "logo") => {
                self.is_colorful = prop(props, "value") == Some("color");
                return;
            }
            ("change", "quiet") => {
                self.controls.is_quiet = prop(props, "value") == Some("true");
                return;
            }
            ("change", "keyboard") => {
                let value = prop(props, "value").unwrap_or("auto");
                return self.controls.hear_keyboard(value);
            }
            ("change", "controller") => {
                let value = prop(props, "value").unwrap_or("auto");
                return self.controls.hear_controller(value);
            }
            ("change", "first-day") => {
                let value = prop(props, "value").unwrap_or_default();
                return self.calendar.set_first(value);
            }
            ("change", part @ ("clock-weekday" | "clock-date" | "clock-seconds")) => {
                let value = prop(props, "value").unwrap_or_default();
                return self.clock.set(part, value);
            }
            ("close", "menu") => {
                // Something was chosen, so the other icons aren't of use any more.
                self.tray.is_open &= prop(props, "reason") != Some("done");
                return self.close_menu(seat);
            }
            ("activate", "ask" | "force") => {
                let seat = seat.map(|s| Prop::val("seat", s.to_owned()));
                let body = format!("{view}-body");
                return self.batch(|em| em.message("focus", &body, seat.as_slice()));
            }
            ("activate", "force-key") => return self.choose_system("force", props),
            _ => {}
        }
        if kind == "activate"
            && let Some(name) = view.strip_prefix("sys-")
        {
            return self.choose_system(name, props);
        }
        // Enter could still be held from what has opened the question.
        if kind == "keydown" && view == "ask-body" && byo_kit::props::has(props, "repeat") {
            return;
        }
        if self.system_event(kind, view, prop(props, "key").unwrap_or_default()) {
            return;
        }
        if kind == "press" && view == "tasks-app" {
            self.are_tasks_open = false;
            return self.show_tasks(props);
        }
        if kind == "click" && button == "0" {
            match view {
                "bell" => {
                    let was_open = self.is_list_open;
                    self.close_cards();
                    self.is_list_open = !was_open;
                    // They have been seen now.
                    self.see_popups();
                    return;
                }
                "tasks" => {
                    let was_open = self.are_tasks_open;
                    self.close_cards();
                    self.are_tasks_open = !was_open;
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
                    self.activate(&id, props);
                }
            }
            ("task", "click", "0") => {
                if self.tree.get(&id).is_some_and(|o| is(o, "default")) {
                    self.activate(&id, props);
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
            ("action", "click", "0") => self.activate(&id, props),
            ("close", "click", "0") => {
                self.tell("close", &id, seat, &[Prop::val("reason", "dismissed")]);
            }
            ("raise", "click", "0") => self.activate(&id, props),
            ("play" | "next" | "previous", "click", "0") => {
                let event = match part {
                    "play" => "play-pause",
                    other => other,
                };
                self.tell(event, &id, seat, &[]);
            }
            ("tray", "click", "0") => {
                let is_menu = self.tree.get(&id).is_some_and(|o| is(o, "menu-only"));
                let was_open = self.menu.as_ref().is_some_and(|(m, _)| *m == id);
                self.close_menu(seat);
                if !self.is_in_rest(view) {
                    self.close_cards();
                }
                if is_menu && !was_open {
                    self.open_menu(id, seat);
                } else if !is_menu {
                    // Some have nothing but a menu to show then.
                    self.menu = Some((id.clone(), seat.map(str::to_owned)));
                    self.activate(&id, props);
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
        let seq = self.next_request();
        let props = self.calendar.ask(seq);
        self.request_as(seq, "events", "calendar:all", &props);
    }

    /// The clock, and what it opens. Returns whether it was about that.
    fn calendar_event(&mut self, kind: &str, view: &str, by: &[Prop]) -> bool {
        let is_press = matches!(kind, "click" | "press");
        if view == "time" && is_press {
            let was_open = self.calendar.is_open;
            self.close_cards();
            if !was_open {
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
            props.extend(asked_by(by));
            self.calendar.is_open = false;
            self.ask("open", "apps:opener", &props);
        } else if is_press && self.calendar.turn(view) {
            self.ask_events();
        }
        true
    }

    /// Say whether the weather can be seen, as nobody asks for it otherwise, and get the newest one.
    pub fn follow_weather(&mut self) {
        // It isn't in the status bar of a phone.
        let is_needed = !self.phone.is_on && self.forecast.is_needed(&self.tree);
        if self.forecast.is_viewed != is_needed {
            self.forecast.is_viewed = is_needed;
            self.batch(|em| match is_needed {
                true => em.upsert("weather-viewer", "weather-viewer", &[]),
                false => em.destroy("weather-viewer", "weather-viewer"),
            });
        }
        if !is_needed {
            self.forecast.close();
        } else if self.forecast.is_open {
            self.ask_forecast();
        }
    }

    fn ask_forecast(&mut self) {
        let seq = self.next_request();
        self.forecast.ask(seq);
        self.request_as(seq, "forecast", byo_kit::weather::SERVICE, &[]);
    }

    /// The weather, and what it opens. Returns whether it was about that.
    fn weather_event(&mut self, kind: &str, view: &str, by: &[Prop]) -> bool {
        if view == "weather" && kind == "click" {
            let was_open = self.forecast.is_open;
            self.close_cards();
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
            props.extend(asked_by(by));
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
                let mut players = self.all("media-player");
                // Those of other devices only if there is nothing here
                if players.iter().any(|p| text(p, "from-device").is_empty()) {
                    players.retain(|p| text(p, "from-device").is_empty());
                }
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
                    let was_open = self.controls.is_open;
                    self.close_cards();
                    self.controls.is_open = !was_open;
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
            self.choose_system("settings", props);
            Vec::new()
        } else if view == "ctl-quiet" {
            let is_quiet = prop(props, "checked") == Some("true");
            self.controls.is_quiet = is_quiet;
            let value = [Prop::val("value", is_quiet.to_string())];
            self.batch(|em| em.message("set", "quiet", &value));
            Vec::new()
        } else if view == "ctl-keyboard" {
            let is_pinned = prop(props, "checked") == Some("true");
            let value = [Prop::val("value", self.controls.pin_keyboard(is_pinned))];
            self.batch(|em| em.message("set", "keyboard", &value));
            Vec::new()
        } else if view == "ctl-controller" {
            let is_shown = prop(props, "checked") == Some("true");
            let value = [Prop::val("value", self.controls.show_controller(is_shown))];
            self.batch(|em| em.message("set", "controller", &value));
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
            if id.as_deref() != Some(system::ID) {
                self.use_window(seat);
            }
        }
        let old = self.open.take();
        let number = |id: &String| match id.as_str() {
            system::ID => Some(system::NUMBER),
            menus::ID => Some(menus::NUMBER),
            id => self.numbers.get(id).copied(),
        };
        let gone = old.and_then(|(id, _)| number(&id));
        let titles = self.titles();
        let new = id.and_then(|id| Some((number(&id)?, id)));
        let all: Vec<_> = match self.has_menus_button() {
            true => titles.first().map(|_| menus::NUMBER).into_iter().collect(),
            false => titles.iter().filter_map(|t| number(&t.id)).collect(),
        };
        let all = std::iter::once(system::NUMBER).chain(all);
        let all: Vec<_> = all.map(|n| format!("title-{n}")).collect();
        let window = self.menu_window();
        // Without a bar, they open in the corner.
        let place = self.menu_corner().map(|(x, y)| {
            let at = |name: &str, at: f64| Prop::val(name, at.to_string());
            vec![at("x", x), at("y", y)]
        });
        let every = self.all_menus("all-");
        self.batch(|em| {
            if let Some(gone) = gone {
                em.destroy("popup", &format!("drop-{gone}"))?;
            }
            if let Some((number, id)) = &new {
                let is_system = id == system::ID;
                let mut props = place.unwrap_or_else(|| {
                    vec![
                        Prop::val("at", format!("title-{number}")),
                        Prop::val("bar", all.join(" ")),
                    ]
                });
                props.extend(window.filter(|_| !is_system));
                props.extend(seat.map(|s| Prop::val("seat", s)));
                let popup = format!("drop-{number}");
                if id == menus::ID {
                    em.upsert_with("popup", &popup, &props, |em| em.raw(every.as_bytes()))?;
                } else {
                    let menu = if is_system { system::MENU } else { id.as_str() };
                    props.insert(0, Prop::val("menu", menu.to_owned()));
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
        self.tray.settle(now);
        self.move_bar(now);
        self.phone.settle(now);
        self.paces.values_mut().for_each(|p| p.look(now));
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
        let others = [
            self.controls.next_expiry(),
            self.next_move(),
            self.tray.next_move(),
            self.phone.next_move(),
        ];
        let paces = self.paces.values().filter_map(tasks::Pace::next_change);
        popups
            .chain(paces)
            .chain(others.into_iter().flatten())
            .min()
    }

    /// Send what is different from what is on the screen.
    fn draw(&mut self) {
        self.follow_phone();
        if self.phone.is_on {
            return self.draw_phone();
        }
        self.follow_taskbar();
        self.show_menu();
        self.draw_programs(false);
        self.place_screens();
        self.place_bar();
        self.place_menus();
        let entries = self.arrange_tray();
        let new = draw::all(self, &entries, &LOOK);
        let commands = draw::difference(&self.drawn, &new);
        self.drawn = new;
        if !commands.is_empty() {
            self.batch(|em| em.raw(commands.as_bytes()));
        }
        self.end_tray_drag();
        self.hold_taskbar();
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

/// What the clock in the bar has besides hours and minutes
struct Clock {
    has_weekday: bool,
    has_date: bool,
    has_seconds: bool,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            has_weekday: true,
            has_date: true,
            has_seconds: false,
        }
    }
}

impl Clock {
    /// One of its settings, by its key
    fn set(&mut self, key: &str, value: &str) {
        match key {
            "clock-weekday" => self.has_weekday = value != "false",
            "clock-date" => self.has_date = value != "false",
            _ => self.has_seconds = value == "true",
        }
    }

    fn show(&self, time: &jiff::Zoned) -> String {
        let day = match (self.has_weekday, self.has_date) {
            (true, true) => "%a %-d %b  ",
            (true, false) => "%a  ",
            (false, true) => "%-d %b  ",
            (false, false) => "",
        };
        let clock = if self.has_seconds {
            "%H:%M:%S"
        } else {
            "%H:%M"
        };
        byo_kit::formats::time(time, &format!("{day}{clock}"))
    }

    /// How long until it shows something else
    fn left(&self, time: &jiff::Zoned) -> Duration {
        match self.has_seconds {
            true => {
                let part = time.subsec_nanosecond().clamp(0, 999_999_999) as u64;
                Duration::from_nanos(1_000_000_000 - part)
            }
            false => Duration::from_secs(60 - time.second().clamp(0, 59) as u64),
        }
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
            Ok(commands) => {
                byo_kit::formats::hear(&commands);
                let _ = self.0.send(commands);
            }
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
    let mut panels = parts::Panels::new(io::stdout());
    panels.start();

    let (sender, commands) = mpsc::channel();
    std::thread::spawn(move || read(sender));
    loop {
        let time = jiff::Zoned::now();
        panels.show_time(&time);
        panels.expire(Instant::now());
        panels.draw();
        let minute = panels.left(&time);
        let expiry = panels.next_expiry();
        let expiry = expiry.map(|e| e.saturating_duration_since(Instant::now()));
        match commands.recv_timeout(expiry.map_or(minute, |e| e.min(minute))) {
            Ok(first) => {
                panels.update(first, Instant::now());
                // Whatever else there is, too, before it is drawn
                while let Ok(more) = commands.try_recv() {
                    panels.update(more, Instant::now());
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;
