//! Which apps run, and what happens if one that runs is to be started. To people, an app is one
//! thing, however many processes and windows it has.
//!
//! An app that was made for BYO/OS has an `app` object, and gets events for it instead of being
//! started again. Others are, and either have another process then, or give what they have got to
//! the one that runs already.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use byo::Prop;
use byo::tree::{ObjectState, PropValue};
use byo_kit::out::{flag, val};
use byo_kit::props::get;

use super::Apps;

/// How long an app may take until it has a window.
pub const PATIENCE: Duration = Duration::from_secs(15);

/// For the window of an app that has given what it got to one that runs already
const HANDOVER: Duration = Duration::from_millis(400);

/// How long an app without windows may take to end after it was told to.
const FAREWELL: Duration = Duration::from_secs(3);

/// Someone may have been asked whether to save something, and not want to end it after all.
const CHANGED_MIND: Duration = Duration::from_secs(60);

/// What someone wants an app to do, and who gets the answer.
#[derive(Debug, Clone)]
pub struct Wish {
    pub kind: String,
    pub seq: u64,
    /// The ID of its object
    pub app: String,
    pub action: Option<String>,
    /// Paths and URLs
    pub items: Vec<String>,
    /// What someone shares with it, as in `!share`, or goes on with, as in `!continue`
    pub share: Vec<Prop>,
    /// A new window, if there is one already
    pub is_new: bool,
    pub seat: Option<String>,
    /// Where the icon of what is opened is on the screen
    pub from: Option<String>,
    /// Which screen the window should be on
    pub screen: Option<String>,
    /// What the window daemon knows about both by, and that the app gets, too
    pub token: Option<String>,
}

impl Wish {
    /// Nobody waits for an answer to this one.
    pub fn ours(app: String) -> Self {
        Self {
            kind: String::new(),
            seq: 0,
            app,
            action: None,
            items: Vec::new(),
            share: Vec::new(),
            is_new: false,
            seat: None,
            from: None,
            screen: None,
            token: None,
        }
    }

    /// Only that it is there, and nothing else
    fn is_plain(&self) -> bool {
        self.action.is_none() && self.items.is_empty() && !self.is_new
    }

    fn seat(&self) -> Vec<Prop> {
        let seat = self.seat.iter();
        seat.map(|s| val("seat", s.as_str())).collect()
    }

    pub fn token(&self) -> Option<Prop> {
        self.token.as_ref().map(|t| val("token", t.as_str()))
    }

    /// The token as a variable, for a program that is started. Others know it by two names.
    pub fn environment(&self, is_native: bool) -> Option<Prop> {
        let token = self.token.as_ref()?;
        let env = match is_native {
            true => format!("BYO_TOKEN={token}"),
            false => format!("XDG_ACTIVATION_TOKEN={token} DESKTOP_STARTUP_ID={token}"),
        };
        Some(val("env", env))
    }
}

/// A process with all that it could belong to: its group, and those that started it. Not what is
/// in another session, as that is what terminals make for their programs.
fn family_of(pid: u32) -> HashSet<u32> {
    let mut family = HashSet::new();
    let mut next = Some(pid);
    let mut session = None;
    while let Some(pid) = next.filter(|p| *p > 1 && family.len() < 64) {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        // The name comes before that, and can have anything in it.
        let rest = stat.rsplit_once(')').map_or("", |(_, rest)| rest);
        let ids: Vec<u32> = rest
            .split_whitespace()
            .skip(1)
            .take(3)
            .filter_map(|n| n.parse().ok())
            .collect();
        let [parent, group, own] = ids[..] else {
            break;
        };
        if *session.get_or_insert(own) != own {
            break;
        }
        family.extend([pid, group]);
        next = Some(parent).filter(|p| !family.contains(p));
    }
    family
}

/// A process that we have started
pub struct Started {
    pub process: String,
    pub app: String,
    pub since: Instant,
    /// There was something to see of it.
    pub has_shown: bool,
}

/// It may tell the one that runs already, and that has to come to the front then.
pub struct Handover {
    pub wish: Wish,
    /// Those that there were before
    pub windows: HashSet<String>,
    /// `None` if it is over with something else than a process
    pub process: Option<String>,
    pub due: Option<Instant>,
    pub until: Instant,
}

/// An app that should end
pub struct Leaving {
    app: String,
    since: Instant,
    /// When its last window was closed
    empty_since: Option<Instant>,
}

/// What everyone sees of an app
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Told {
    pub is_running: bool,
    pub is_starting: bool,
    /// One can see what it writes.
    pub has_console: bool,
    /// A number, or nothing if nobody says how many, see `badges.rs`
    pub badge: Option<String>,
    /// It has a badge at times.
    pub counts: bool,
    /// Those that only we know about
    pub windows: Vec<String>,
}

pub fn text<'a>(object: &'a ObjectState, name: &str) -> &'a str {
    match object.props.get(name) {
        Some(PropValue::Str(value)) => value,
        _ => "",
    }
}

fn client(id: &str) -> &str {
    id.split(':').next().unwrap_or_default()
}

impl Apps {
    /// The app that a window or an `app` object says it belongs to
    fn said_app(&self, object: &ObjectState) -> Option<String> {
        self.named(text(object, "app-id"))
    }

    /// The app that is meant by the name of a `.desktop` file, or what its windows have as `app-id`
    pub fn named(&self, id: &str) -> Option<String> {
        let best = self.shown.iter().filter_map(|(object, shown)| {
            let rank = byo_kit::apps::rank(id, shown.app.window_id(), object)?;
            Some((rank, shown.app.is_hidden, object))
        });
        best.min().map(|(.., object)| object.clone())
    }

    /// The app that we have started the client of a window or an `app` object for
    fn started_app(&self, object: &ObjectState) -> Option<String> {
        let of = match text(object, "window") {
            "" => object.id.as_str(),
            window => window,
        };
        let process = format!("orchestrator:{}", client(of));
        let mut started = self.started.iter();
        let started = started.find(|s| s.process == process)?;
        Some(started.app.clone())
    }

    /// The app that a window or an `app` object belongs to, also if it doesn't say so
    pub fn app_of(&self, object: &ObjectState) -> Option<String> {
        let placed = || self.placed.get(text(object, "window")).cloned();
        let said = self.said_app(object);
        said.or_else(placed).or_else(|| self.started_app(object))
    }

    /// The `window-info` objects of an app, the one in front last. Dialogs aren't windows, and
    /// neither are panels that belong to another app.
    fn windows_of(&self, app: &str) -> Vec<&ObjectState> {
        let mut windows = self.tree.objects_of_type("window-info");
        windows.retain(|w| text(w, "parent").is_empty() && !w.props.contains_key("unlisted"));
        windows.retain(|w| self.app_of(w).as_deref() == Some(app));
        windows.sort_by_key(|w| text(w, "order").parse::<i64>().unwrap_or(0));
        windows
    }

    fn window_ids(&self, app: &str) -> HashSet<String> {
        self.windows_of(app).iter().map(|w| w.id.clone()).collect()
    }

    /// The window of an app that only has some on another kind of device than the screen that is meant, such as on a phone next
    /// to a monitor
    fn window_elsewhere(&self, wish: &Wish) -> Option<String> {
        let phone = |object: &ObjectState| byo::screens::is_phone(text(object, "device"));
        let is_phone = phone(self.tree.get(wish.screen.as_ref()?)?);
        let windows = self.windows_of(&wish.app);
        let is_elsewhere = windows.iter().all(|w| phone(w) != is_phone);
        let last = windows.last().filter(|_| is_elsewhere);
        last.map(|w| text(w, "window").to_owned())
    }

    /// The object of a running app that takes events
    pub fn native(&self, app: &str) -> Option<String> {
        let objects = self.tree.objects_of_type("app");
        let mut own = objects
            .iter()
            .filter(|o| self.app_of(o).as_deref() == Some(app) && !self.is_in_background(&o.id));
        own.next().map(|o| o.id.clone())
    }

    pub fn runs(&self, process: &str) -> bool {
        self.tree.get(&process.to_owned()).is_some()
    }

    /// A process of an app that has nothing to show yet
    fn is_starting(&self, app: &str, now: Instant) -> bool {
        let mut started = self.started.iter().filter(|s| s.app == app);
        started.any(|s| s.since + PATIENCE > now)
            && self.windows_of(app).is_empty()
            && self.native(app).is_none()
    }

    /// Whether someone waits for a process of an app right now, which has no name yet
    pub fn is_asked_for(&self, app: &str) -> bool {
        self.waiting.values().any(|w| w.wish.app == app)
    }

    pub fn wish(&mut self, mut wish: Wish, now: Instant) -> Result<(), String> {
        let app = &self.shown.get(&wish.app).ok_or("not-found")?.app;
        if !app.message.is_empty() {
            return self.tell_windows(&app.message, &wish);
        }
        let (is_native, has_bus) = (app.is_native, app.has_bus);
        if wish.is_plain()
            && let Some(window) = self.window_elsewhere(&wish)
        {
            let mut actions = app.actions.iter();
            let new = actions.find(|a| {
                ["new-window", "NewWindow"].contains(&a.id.as_str()) || a.name == "New Window"
            });
            wish.action = new.map(|a| a.id.clone());
            // One that has only one window brings it along.
            if let (None, Some(screen)) = (&wish.action, &wish.screen) {
                let mut props = vec![val("to", screen.as_str())];
                props.extend(wish.seat());
                self.out
                    .batch(|em| em.message("to-screen", &window, &props));
                self.done(&wish, None);
                return Ok(());
            }
        }
        wish.token = self.tell_origin(&wish);
        let can_share = match wish.kind.as_str() {
            "continue" => {
                let kind = get(&wish.share, "type");
                app.continues.iter().any(|k| Some(k.as_str()) == kind)
            }
            _ => !app.shares.is_empty(),
        };
        if let Some(action) = &wish.action
            && !app.actions.iter().any(|a| a.id == *action)
        {
            return Err("invalid".into());
        }
        if wish.is_new && !is_native && wish.action.is_none() && wish.items.is_empty() {
            // Many only show the window that they have if they are just started again.
            let mut actions = app.actions.iter().map(|a| &a.id);
            let new = actions.find(|a| ["new-window", "NewWindow"].contains(&a.as_str()));
            wish.action = new.cloned();
        }
        if self.stop_waking(&wish.app) {
            // It would start without what is shared, which it only gets as an event.
            if !wish.share.is_empty() {
                if !can_share {
                    return Err("invalid".into());
                }
                self.queue.push(Wish::ours(wish.app.clone()));
            }
            self.queue.push(wish);
            return Ok(());
        }
        let is_starting = self.is_asked_for(&wish.app) || self.is_starting(&wish.app, now);
        if !wish.share.is_empty() {
            if !can_share {
                return Err("invalid".into());
            }
            match self.native(&wish.app) {
                Some(object) => self.tell(&object, wish),
                // It gets the event once it is there, as it can't be told on the command line.
                None => {
                    if !is_starting {
                        self.start(Wish::ours(wish.app.clone()))?;
                    }
                    self.queue.push(wish);
                }
            }
            return Ok(());
        }
        if is_native {
            if let Some(object) = self.native(&wish.app) {
                self.tell(&object, wish);
                return Ok(());
            }
            if is_starting {
                self.queue.push(wish);
                return Ok(());
            }
        }
        if wish.is_plain() {
            if let Some(window) = self.windows_of(&wish.app).last() {
                let window = text(window, "window").to_owned();
                self.show_window(&window, &wish);
                self.done(&wish, None);
                return Ok(());
            }
            if is_starting {
                self.done(&wish, None);
                return Ok(());
            }
        }
        let windows = self.window_ids(&wish.app);
        if has_bus
            && !windows.is_empty()
            && let Some(bus) = self
                .tree
                .objects_of_type("app-bus")
                .first()
                .map(|b| b.id.clone())
        {
            self.tell_bus(&bus, wish);
            return Ok(());
        }
        self.start(wish)
    }

    /// The window daemon gets to know where the window comes from, and which screen it is for. The app doesn't, as it is none of its
    /// business where something is on the screen. It only gets the token that is returned.
    fn tell_origin(&self, wish: &Wish) -> Option<String> {
        let managers = self.tree.objects_of_type("window-manager");
        let manager = managers.first()?;
        if wish.from.is_none() && wish.screen.is_none() {
            return None;
        }
        let token = byo_kit::opening::new_token();
        let paths = wish.items.iter().map(|i| super::desktop::as_path(i));
        let paths = paths.collect::<Vec<_>>().join("\n");
        let mut props = vec![val("app", format!("apps:{}", wish.app))];
        if !paths.is_empty() {
            props.push(val("paths", paths));
        }
        props.extend(wish.from.iter().map(|f| val("from", f.as_str())));
        props.extend(wish.screen.iter().map(|s| val("screen", s.as_str())));
        props.extend(token.iter().map(|t| val("token", t.as_str())));
        self.out
            .batch(|em| em.message("opens", &manager.id, &props));
        token
    }

    /// Have the window daemon do something. Nothing is started, so nothing runs afterwards.
    fn tell_windows(&self, message: &str, wish: &Wish) -> Result<(), String> {
        let managers = self.tree.objects_of_type("window-manager");
        let manager = managers.first().ok_or("unhandled")?;
        self.out
            .batch(|em| em.message(message, &manager.id, &wish.seat()));
        self.done(wish, None);
        Ok(())
    }

    /// Someone who was asked says how it went.
    pub fn done(&self, wish: &Wish, process: Option<&str>) {
        let process = process.map(|p| val("process", p));
        let mut props: Vec<Prop> = process.into_iter().collect();
        props.push(val("app", format!("apps:{}", wish.app)));
        self.answer(&wish.kind, wish.seq, &props);
    }

    pub fn failed(&self, wish: &Wish, error: &str) {
        let props = [
            val("error", error),
            val("app", format!("apps:{}", wish.app)),
        ];
        self.answer(&wish.kind, wish.seq, &props);
    }

    fn show_window(&self, window: &str, wish: &Wish) {
        let mut props = wish.seat();
        props.extend(wish.token());
        self.out.batch(|em| em.message("activate", window, &props));
    }

    /// Have an app that runs do it.
    fn tell(&mut self, object: &str, wish: Wish) {
        let app = &self.shown[&wish.app].app;
        let has_new = app.actions.iter().any(|a| a.id == "new");
        let action = wish.action.as_deref();
        let action = action.or((wish.is_new && has_new).then_some("new"));
        let mut props = Vec::new();
        let kind = if !wish.share.is_empty() {
            props.extend(wish.share.iter().cloned());
            match wish.kind.as_str() {
                "continue" => "continue",
                _ => "share",
            }
        } else if !wish.items.is_empty() {
            let (urls, paths): (Vec<_>, Vec<_>) = wish.items.iter().partition(|i| is_url(i));
            if !paths.is_empty() {
                let paths: Vec<String> = paths.iter().map(|p| super::desktop::as_path(p)).collect();
                props.push(val("paths", paths.join("\n")));
            }
            props.extend(urls.first().map(|u| val("url", u.as_str())));
            "open"
        } else if let Some(action) = action {
            props.push(val("name", action));
            "action"
        } else {
            "activate"
        };
        props.extend(wish.seat());
        props.extend(wish.token());
        let seq = self.event(kind, object, &props);
        self.asked.insert((kind, seq), wish);
    }

    pub fn event(&mut self, kind: &'static str, object: &str, props: &[Prop]) -> u64 {
        let next = self.events.entry(kind).or_default();
        let seq = *next;
        *next += 1;
        self.out.batch(|em| em.event(kind, seq, object, props));
        seq
    }

    pub fn acknowledged(&mut self, kind: &str, seq: u64, is_handled: bool) {
        let key = self.asked.keys().find(|(k, s)| *k == kind && *s == seq);
        let Some(key) = key.copied() else {
            return;
        };
        let wish = self.asked.remove(&key).expect("it was found");
        if matches!(kind, "run" | "console") {
            // This was for the terminal that it is in.
            return match is_handled {
                true => self.done(&wish, None),
                false => self.failed(&wish, "failed"),
            };
        }
        let native = self.native(&wish.app);
        let process = native.map(|o| format!("orchestrator:{}", client(&o)));
        if !is_handled {
            if process.is_none() && wish.share.is_empty() {
                // It ended before it could do it.
                if let Err(e) = self.start(wish.clone()) {
                    self.failed(&wish, &e);
                }
                return;
            }
            // Most don't care which window it is.
            let window = self
                .windows_of(&wish.app)
                .last()
                .map(|w| text(w, "window").to_owned());
            match window.filter(|_| kind == "activate") {
                Some(window) => self.show_window(&window, &wish),
                None => return self.failed(&wish, "unhandled"),
            }
        }
        self.done(&wish, process.as_deref());
    }

    /// Apps with GTK and so on say on D-Bus that they can do this.
    fn tell_bus(&mut self, bus: &str, wish: Wish) {
        let mut props = vec![val("name", self.shown[&wish.app].app.id.as_str())];
        props.extend(wish.action.iter().map(|a| val("action", a.as_str())));
        if !wish.items.is_empty() {
            let urls: Vec<String> = wish
                .items
                .iter()
                .map(|i| super::desktop::as_url(i))
                .collect();
            props.push(val("urls", urls.join("\n")));
        }
        props.extend(wish.token());
        let seq = self.next;
        self.next += 1;
        self.out
            .batch(|em| em.request("tell-app", seq, bus, &props));
        let handover = Handover {
            windows: self.window_ids(&wish.app),
            wish,
            process: None,
            due: None,
            until: Instant::now() + PATIENCE,
        };
        self.on_bus.insert(seq, handover);
    }

    pub fn told_bus(&mut self, seq: u64, has_failed: bool, now: Instant) {
        let Some(mut handover) = self.on_bus.remove(&seq) else {
            return;
        };
        if has_failed {
            if let Err(e) = self.start(handover.wish.clone()) {
                self.failed(&handover.wish, &e);
            }
            return;
        }
        self.done(&handover.wish, None);
        handover.due = Some(now + HANDOVER);
        self.handovers.push(handover);
    }

    /// A process runs now.
    pub fn has_started(&mut self, process: &str, wish: &Wish, now: Instant) {
        let windows = self.window_ids(&wish.app);
        self.started.push(Started {
            process: process.to_owned(),
            app: wish.app.clone(),
            since: now,
            has_shown: false,
        });
        if !windows.is_empty() {
            self.handovers.push(Handover {
                wish: wish.clone(),
                windows,
                process: Some(process.to_owned()),
                due: None,
                until: now + PATIENCE,
            });
        }
    }

    /// Have an app end, with all that it has. `app` is an object, or else a window of it.
    pub fn quit(
        &mut self,
        app: &str,
        window: Option<&str>,
        force: bool,
        now: Instant,
    ) -> Result<(), String> {
        let infos = self.tree.objects_of_type("window-info");
        let info = window.and_then(|w| infos.iter().find(|i| text(i, "window") == w).copied());
        let app = match info {
            Some(info) => self.app_of(info),
            None => Some(app.to_owned()),
        };
        let known = app.filter(|a| self.shown.contains_key(a));
        let windows: Vec<&ObjectState> = match (&known, info) {
            (Some(app), _) => self.windows_of(app),
            // Nobody knows it, but its windows say the same.
            (None, Some(info)) => {
                let same = |w: &&ObjectState| {
                    let is_same = |name| text(w, name) == text(info, name);
                    is_same("app-id") && client(text(w, "window")) == client(text(info, "window"))
                };
                let is_alone = text(info, "app-id").is_empty();
                let own = infos.into_iter().filter(same);
                own.filter(|w| !is_alone || w.id == info.id).collect()
            }
            (None, None) => return Err("not-found".into()),
        };
        let mut processes: Vec<String> = Vec::new();
        if let Some(app) = &known {
            let started = self.started.iter().filter(|s| s.app == *app);
            processes.extend(started.map(|s| s.process.clone()));
        }
        let native = known.as_ref().and_then(|a| self.native(a));
        if force {
            processes.extend(native.map(|o| format!("orchestrator:{}", client(&o))));
            let pids: HashSet<u32> = windows
                .iter()
                .filter_map(|w| text(w, "pid").parse().ok())
                .filter(|p| *p > 1)
                .collect();
            for window in &windows {
                let process = format!("orchestrator:{}", client(text(window, "window")));
                // That of others is for all of their windows.
                if text(window, "pid").is_empty() && process.contains(":app-") {
                    processes.push(process);
                }
            }
            processes.sort();
            processes.dedup();
            for process in &processes {
                self.end(process, true);
            }
            for pid in pids {
                let props = [val("command", format!("kill -9 {pid}")), flag("foreign")];
                let seq = self.next;
                self.next += 1;
                let session = "orchestrator:session";
                self.out
                    .batch(|em| em.request("start", seq, session, &props));
            }
            return Ok(());
        }
        if let Some(object) = native {
            // It may still ask whether to save something.
            self.event("quit", &object, &[]);
            return Ok(());
        }
        let windows: Vec<String> = windows
            .iter()
            .map(|w| text(w, "window").to_owned())
            .collect();
        self.out.batch(|em| {
            let mut windows = windows.iter();
            windows.try_for_each(|w| em.message("close", w, &[] as &[Prop]))
        });
        if let Some(app) = known {
            self.leaving.retain(|l| l.app != app);
            self.leaving.push(Leaving {
                app,
                since: now,
                empty_since: None,
            });
        }
        Ok(())
    }

    /// The process that a window belongs to, by the ID that the system has for it
    fn process_of(&self, info: &ObjectState) -> Option<String> {
        let family = family_of(text(info, "pid").parse().ok()?);
        let processes = self.tree.objects_of_type("process");
        let mut processes = processes.iter();
        let found = processes.find(|p| text(p, "pid").parse().is_ok_and(|p| family.contains(&p)));
        found.map(|p| p.id.clone())
    }

    /// Find those that have started windows which don't say what app they are. That stays, even if
    /// the process only started another one.
    fn place_windows(&mut self) {
        let infos = self.tree.objects_of_type("window-info");
        let there: HashSet<&str> = infos.iter().map(|i| text(i, "window")).collect();
        let mut placed = self.placed.clone();
        placed.retain(|window, _| there.contains(window.as_str()));
        for info in infos.iter().filter(|i| self.said_app(i).is_none()) {
            let window = text(info, "window");
            if placed.contains_key(window) {
                continue;
            }
            if let Some(app) = self.started_app(info) {
                placed.insert(window.to_owned(), app);
                continue;
            }
            let process = self.process_of(info);
            let mut started = self.started.iter();
            if let Some(started) = started.find(|s| process.as_ref() == Some(&s.process)) {
                placed.insert(window.to_owned(), started.app.clone());
            }
        }
        self.placed = placed;
    }

    /// The process of an app with a console, or the one that a window belongs to
    fn console_of(&self, app: &str, window: Option<&str>) -> Option<String> {
        let has_console = |process: &str| {
            let object = self.tree.get(&process.to_owned());
            object.is_some_and(|o| o.props.contains_key("console"))
        };
        if let Some(window) = window {
            let own = format!("orchestrator:{}", client(window));
            if has_console(&own) {
                return Some(own);
            }
            let infos = self.tree.objects_of_type("window-info");
            let info = infos.iter().find(|i| text(i, "window") == window);
            let process = info.and_then(|i| self.process_of(i));
            if let Some(process) = process.filter(|p| has_console(p)) {
                return Some(process);
            }
        }
        let own = self.started.iter().rev().filter(|s| s.app == app);
        let mut own = own.map(|s| &s.process);
        own.find(|p| has_console(p)).cloned()
    }

    /// Show what an app writes, or hide it.
    pub fn toggle_console(
        &mut self,
        app: &str,
        window: Option<&str>,
        mut wish: Wish,
    ) -> Result<(), String> {
        let infos = self.tree.objects_of_type("window-info");
        let info = window.and_then(|w| infos.iter().find(|i| text(i, "window") == w));
        let app = info
            .and_then(|i| self.app_of(i))
            .unwrap_or_else(|| app.to_owned());
        wish.app.clone_from(&app);
        let process = self.console_of(&app, window).ok_or("no-console")?;
        self.show_console(process, wish)
    }

    /// Show that of a process, or of a crash, or hide it.
    pub fn show_console(&mut self, process: String, wish: Wish) -> Result<(), String> {
        let app = wish.app.clone();
        let name = self
            .shown
            .get(&app)
            .map_or("", |s| s.app.name.as_str())
            .to_owned();
        let terminal = self.own_terminal().ok_or("no-terminal")?;
        if let Some(object) = self.native(&terminal) {
            let props = [
                val("process", process),
                val("app", format!("apps:{app}")),
                val("name", name),
            ];
            let seq = self.event("console", &object, &props);
            self.asked.insert(("console", seq), wish);
            return Ok(());
        }
        let words = ["--console".to_owned(), process, format!("apps:{app}"), name];
        let words = shlex::try_join(words.iter().map(String::as_str)).map_err(|e| e.to_string())?;
        self.start_terminal(terminal, &[words], None, wish)
    }

    /// It was told to end.
    pub fn is_leaving(&self, app: &str) -> bool {
        self.leaving.iter().any(|l| l.app == app)
    }

    pub fn end(&mut self, process: &str, force: bool) {
        let mut props = vec![val("process", process)];
        props.extend(force.then(|| flag("force")));
        let seq = self.next;
        self.next += 1;
        let session = "orchestrator:session";
        self.out.batch(|em| em.request("end", seq, session, &props));
    }

    /// Do what it is time for, and tell everyone what runs.
    pub fn refresh(&mut self, now: Instant) {
        self.tell_crashes(now);
        self.place_windows();
        let mut started = std::mem::take(&mut self.started);
        started.retain(|s| self.runs(&s.process));
        self.started = started;
        self.follow_wakes(now);

        for wish in std::mem::take(&mut self.queue) {
            let is_starting = self.is_asked_for(&wish.app)
                || self.is_starting(&wish.app, now)
                || self.wakes.iter().any(|w| w.app() == wish.app);
            if let Some(object) = self.native(&wish.app) {
                self.tell(&object, wish);
            } else if is_starting {
                self.queue.push(wish);
            } else if !wish.share.is_empty() {
                self.failed(&wish, "unhandled");
            } else if let Err(e) = self.start(wish.clone()) {
                // It has no `app` object, so there has to be another process.
                self.failed(&wish, &e);
            }
        }

        for mut handover in std::mem::take(&mut self.handovers) {
            let windows = self.window_ids(&handover.wish.app);
            let is_new = windows.iter().any(|w| !handover.windows.contains(w));
            if is_new || handover.until <= now {
                continue;
            }
            let is_over = handover.process.as_ref().is_some_and(|p| !self.runs(p));
            if is_over && handover.due.is_none() {
                handover.due = Some(now + HANDOVER);
            }
            if handover.due.is_none_or(|due| due > now) {
                self.handovers.push(handover);
            } else if let Some(window) = self.windows_of(&handover.wish.app).last() {
                let window = text(window, "window").to_owned();
                self.show_window(&window, &handover.wish);
            }
        }

        for mut leaving in std::mem::take(&mut self.leaving) {
            if !self.windows_of(&leaving.app).is_empty() {
                leaving.empty_since = None;
                if leaving.since + CHANGED_MIND > now {
                    self.leaving.push(leaving);
                }
                continue;
            }
            let since = *leaving.empty_since.get_or_insert(now);
            if since + FAREWELL > now {
                self.leaving.push(leaving);
                continue;
            }
            // Those that only hide their windows, but not one that someone has opened again since
            let is_old = |s: &&Started| s.app == leaving.app && s.since <= leaving.since;
            let own = self.started.iter().filter(is_old);
            let own: Vec<String> = own.map(|s| s.process.clone()).collect();
            own.iter().for_each(|process| self.end(process, false));
        }

        // It has the consoles of others.
        let terminal = self.own_terminal();
        let mut news = Vec::new();
        let objects = ["window-info", "app"].map(|kind| self.tree.objects_of_type(kind));
        let objects = objects.iter().flatten();
        let there: HashSet<String> = objects
            .filter(|o| !o.props.contains_key("unlisted") && !self.is_in_background(&o.id))
            .filter_map(|o| self.app_of(o))
            .collect();
        // A window may say that it is another app than the one that has started it.
        let is_new = self.started.iter().any(|s| !s.has_shown);
        let infos = self.tree.objects_of_type("window-info");
        let infos = infos.iter().filter(|_| is_new);
        let shows: HashSet<String> = infos.filter_map(|i| self.process_of(i)).collect();
        for started in &mut self.started {
            started.has_shown |= there.contains(&started.app) || shows.contains(&started.process);
        }
        let badges = self.follow_badges();
        for (id, shown) in &self.shown {
            let is_there = there.contains(id);
            let mut own = self.started.iter().filter(|s| s.app == *id).peekable();
            let has_process = own.peek().is_some();
            let is_starting = !is_there && own.any(|s| s.since + PATIENCE > now);
            let placed = self.placed.iter().filter(|(_, app)| *app == id);
            let mut windows: Vec<String> = placed.map(|(window, _)| window.clone()).collect();
            windows.sort();
            let told = Told {
                windows,
                is_running: is_there || (has_process && !is_starting),
                is_starting,
                badge: badges.badges.get(id).cloned(),
                counts: badges.counts.contains(id),
                has_console: terminal.as_ref() != Some(id) && self.console_of(id, None).is_some(),
            };
            if told != shown.told {
                news.push((id.clone(), told));
            }
        }
        if news.is_empty() {
            return;
        }
        self.out.batch(|em| {
            for (id, told) in &news {
                let set = |name: &'static str, is_on| match is_on {
                    true => flag(name),
                    false => Prop::remove(name),
                };
                let mut props = vec![
                    set("running", told.is_running),
                    set("starting", told.is_starting),
                ];
                if told.has_console != self.shown[id].told.has_console {
                    props.push(set("console", told.has_console));
                }
                if told.badge != self.shown[id].told.badge {
                    props.push(match told.badge.as_deref() {
                        None => Prop::remove("badge"),
                        Some("") => flag("badge"),
                        Some(badge) => val("badge", badge),
                    });
                }
                if told.counts != self.shown[id].told.counts {
                    props.push(set("counts", told.counts));
                }
                if told.windows != self.shown[id].told.windows {
                    props.push(match told.windows.is_empty() {
                        true => Prop::remove("windows"),
                        false => val("windows", told.windows.join(" ")),
                    });
                }
                em.patch("application", id, &props)?;
            }
            Ok(())
        });
        for (id, told) in news {
            if let Some(shown) = self.shown.get_mut(&id) {
                shown.told = told;
            }
        }
    }

    /// When to call `refresh` even if nothing happens
    pub fn next_refresh(&self, now: Instant) -> Option<Instant> {
        let started = self.started.iter().map(|s| s.since + PATIENCE);
        let handovers = self.handovers.iter().map(|h| h.due.unwrap_or(h.until));
        let leaving = self.leaving.iter();
        let leaving = leaving.map(|l| {
            l.empty_since
                .map_or(l.since + CHANGED_MIND, |s| s + FAREWELL)
        });
        started
            .chain(handovers)
            .chain(leaving)
            .chain(self.next_wake(now))
            .filter(|t| *t > now)
            .min()
    }
}

fn is_url(item: &str) -> bool {
    !item.starts_with('/') && !item.starts_with("file://") && item.contains(':')
}
