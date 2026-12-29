//! Puts all parts together. Commands and what others have done go in, commands and [`Work`](crate::cx::Work) come out, so
//! that tests can have several devices without a network or files.

use std::collections::BTreeMap;

use byo::{Command, Prop};
use byo_kit::out::val;
use byo_kit::props::{get, has};
use byo_peers::Error;

use crate::clipboard::Clipboard;
use crate::continuing::Continuing;
use crate::cx::{Cx, Done, Feature, Link};
use crate::giving::{Giving, Told};
use crate::links::Links;
use crate::notifications::{Notifications, Remembered};
use crate::players::Players;
use crate::presence::Presence;
use crate::printers::{Printed, Printers};
use crate::settings::{Settings, Stored};

pub const TYPES: [&str; 16] = [
    "linked-device",
    "linked-person",
    "seat",
    "clipboard",
    "notification",
    "action",
    "activity",
    "window-info",
    "application",
    "remote-computer",
    "lock",
    "screen-recording",
    "screen-copy",
    "settings-domain",
    "printer",
    "network",
];

/// The keys in the domain `together`
const CHOICES: [(&str, Feature); 6] = [
    ("clipboard", Feature::Clipboard),
    ("notifications", Feature::Notifications),
    ("players", Feature::Media),
    ("continue", Feature::Continue),
    ("settings", Feature::Settings),
    ("printers", Feature::Print),
];
const QUIET: &str = "notifications-off";
const MOST_QUIET: usize = 200;

/// How long nothing may happen before everything is looked at again
const IDLE: u64 = 30_000;

pub enum Input {
    Here(Vec<Command>),
    Opened(Link, u64),
    There(Link, u64, Vec<Command>),
    Closed(Link, u64, Option<Error>),
    Done(Done),
    /// The computer is about to sleep, and waits for us.
    Sleep,
    /// Our orchestrator has ended.
    End,
}

/// What was remembered from the last time
#[derive(Debug, Default)]
pub struct Saved {
    pub notifications: Remembered,
    pub giving: Told,
    pub settings: Stored,
    pub printed: Printed,
    /// Files from other devices, by their names
    pub files: BTreeMap<String, String>,
    /// Something that nobody else knows
    pub secret: [u8; 32],
}

pub struct Service {
    pub cx: Cx,
    links: Links,
    pub presence: Presence,
    pub clipboard: Clipboard,
    pub notifications: Notifications,
    giving: Giving,
    pub players: Players,
    pub continuing: Continuing,
    pub settings: Settings,
    pub printers: Printers,
}

impl Service {
    pub fn new(client: &str, saved: Saved) -> Self {
        let epoch = blake3::derive_key("byo-together epoch", &saved.secret);
        let epoch: String = epoch[..16].iter().map(|b| format!("{b:02x}")).collect();
        let mut cx = Cx::new(client.to_owned());
        let settings = Settings::new(saved.settings, saved.files, epoch);
        cx.partners = settings.partners();
        cx.here.write(|em| em.observe_many(&TYPES));
        for (key, feature) in CHOICES {
            let props = [
                val("domain", "together"),
                val("key", key),
                val("default", cx.choices.has(feature).to_string()),
            ];
            cx.here.put("setting", &format!("set-{key}"), &props);
        }
        let props = [val("domain", "together"), val("key", QUIET)];
        cx.here.put("setting", &format!("set-{QUIET}"), &props);
        // Requests need something that they can be for, such as `?print`.
        cx.here.put("together", "together", &[]);
        Self {
            cx,
            links: Links::default(),
            presence: Presence::default(),
            clipboard: Clipboard::default(),
            notifications: Notifications::new(saved.notifications),
            giving: Giving::new(saved.giving),
            players: Players::default(),
            continuing: Continuing::default(),
            settings,
            printers: Printers::new(saved.printed, saved.secret),
        }
    }

    /// `now` never goes back, and goes on while the computer sleeps. `clock` is what the computer takes for the time.
    pub fn hear(&mut self, input: Option<Input>, now: u64, clock: i64) {
        self.cx.now = self.cx.now.max(now);
        self.cx.clock = clock;
        self.cx.woke_up();
        match input {
            Some(Input::Here(commands)) => self.here(commands),
            Some(Input::Opened(link, number)) => self.opened(link, number),
            Some(Input::There(link, number, commands)) => {
                if self.links.is_open(&link, number) {
                    self.there(&link, &commands);
                }
            }
            Some(Input::Closed(link, number, error)) => {
                if self
                    .links
                    .ended(&link, number, error.as_ref(), &mut self.cx)
                {
                    self.closed(&link);
                }
            }
            Some(Input::Done(done)) => self.done(done),
            Some(Input::Sleep) => self.clipboard.sleeps(&mut self.cx),
            Some(Input::End) | None => {}
        }
        self.tick();
    }

    /// For how long nothing has to be done, in milliseconds
    pub fn rest(&self) -> u64 {
        let wake = self.cx.next_wake().unwrap_or(u64::MAX);
        wake.saturating_sub(self.cx.now).clamp(10, IDLE)
    }

    /// The stream that commands for this device go to
    pub fn stream(&self, link: &Link) -> Option<u64> {
        self.links.number(link)
    }

    fn tick(&mut self) {
        let cx = &mut self.cx;
        self.presence.tick(cx);
        self.clipboard.tick(cx);
        self.notifications.tick(&self.presence, cx);
        self.giving.tick(cx);
        self.continuing.tick(cx);
        self.settings.tick(cx);
        self.settings.save(cx);
        self.printers.tick(cx);
        cx.forget_old();
        for link in self.links.update(cx) {
            self.closed(&link);
        }
    }

    // -- Our own orchestrator -----------------------------------------------------

    fn here(&mut self, commands: Vec<Command>) {
        let is_known = |cx: &Cx| (cx.me.clone(), cx.devices.clone());
        let before = is_known(&self.cx);
        let changed = self.cx.objects.apply(&commands);
        if !changed.is_empty() {
            self.cx.read_devices();
            let cx = &mut self.cx;
            self.clipboard.here(&changed, cx);
            self.notifications.here(&changed, &self.presence, cx);
            self.settings.here(cx);
            if before != is_known(cx) {
                // Their names may be others.
                for device in cx.open(Feature::Media) {
                    self.players.there(&device, cx);
                }
                for device in cx.open(Feature::Print) {
                    self.printers.there(&device, cx);
                }
            }
        }
        for command in commands {
            match command {
                Command::Response { seq, props, .. } if self.cx.is_answer(seq, None) => {
                    self.answer(seq, &props);
                }
                Command::Request {
                    kind,
                    seq,
                    targets,
                    props,
                } => {
                    let id = targets.first().map(|t| t.to_string()).unwrap_or_default();
                    self.request(kind.as_str(), seq, &id, &props);
                }
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let kind = kind.as_str();
                    if kind == "ping" {
                        self.cx.here.write(|em| em.ack("ping", seq, &[]));
                        continue;
                    }
                    let is_handled = self.event(kind, &id, &props);
                    let handled = [val("handled", is_handled.to_string())];
                    self.cx.here.write(|em| em.ack(kind, seq, &handled));
                }
                _ => {}
            }
        }
    }

    fn answer(&mut self, seq: u64, props: &[Prop]) {
        let cx = &mut self.cx;
        let _ = self.links.answer(seq, props, cx)
            || self.giving.answer(seq, props, cx)
            || self.presence.answer(seq, props, cx)
            || self.settings.answer(seq, props, cx)
            || self.clipboard.answer(seq, props, cx)
            || self.continuing.answer(seq, props, cx)
            || self.printers.answer(seq, props, cx);
    }

    fn request(&mut self, kind: &str, seq: u64, id: &str, props: &[Prop]) {
        let cx = &mut self.cx;
        let id = cx.own(id).unwrap_or_default().to_owned();
        let is_done = self.settings.request(kind, seq, &id, props, cx)
            || self.printers.request(kind, seq, &id, props, cx)
            || self.continuing.request(kind, seq, &id, cx)
            || self.clipboard.request(kind, seq, &id, props, cx);
        if !is_done {
            cx.answer(kind, seq, &[val("error", "unhandled")]);
        }
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let cx = &mut self.cx;
        let Some(id) = cx.own(id).map(str::to_owned) else {
            return false;
        };
        if let Some(key) = id.strip_prefix("set-") {
            if kind == "change" {
                self.choose(key, props);
            }
            return true;
        }
        let result = self.settings.event(kind, &id, cx);
        let result = result.or_else(|| self.giving.event(kind, &id, cx));
        let result = result.or_else(|| self.notifications.event(kind, &id, props, cx));
        let result = result.or_else(|| self.players.event(kind, &id, props, cx));
        let result = result.or_else(|| self.continuing.event(kind, &id, props, cx));
        let result = result.or_else(|| self.printers.event(kind, &id, cx));
        result.unwrap_or(false)
    }

    fn choose(&mut self, key: &str, props: &[Prop]) {
        let cx = &mut self.cx;
        let value = get(props, "value").unwrap_or_default();
        if key == QUIET {
            let apps = value.lines().map(|l| l.trim().to_lowercase());
            let apps = apps.filter(|l| !l.is_empty()).take(MOST_QUIET);
            cx.choices.quiet_apps = apps.collect();
            return self.notifications.refresh(&self.presence, cx);
        }
        let Some((_, feature)) = CHOICES.iter().find(|(k, _)| *k == key) else {
            return;
        };
        let was_on = cx.choices.has(*feature);
        let is_on = match feature {
            // Whatever isn't clear means no.
            Feature::Notifications => value == "true" && !has(props, "unset"),
            _ => value != "false" || has(props, "unset"),
        };
        cx.choices.set(*feature, is_on);
        if *feature == Feature::Notifications {
            self.giving.chosen(was_on, cx);
        }
        self.clipboard.chosen(cx);
        self.notifications.refresh(&self.presence, cx);
    }

    // -- Other devices --------------------------------------------------------------

    fn opened(&mut self, link: Link, number: u64) {
        let cx = &mut self.cx;
        if !self.links.opened(&link, number, cx.now) {
            return;
        }
        cx.add_link(link.clone());
        match link.1 {
            Feature::Notifications => self.notifications.opened(&link.0, cx),
            Feature::Settings => self.settings.opened(&link.0, cx),
            _ => {}
        }
    }

    fn closed(&mut self, link: &Link) {
        let (device, feature) = link;
        let cx = &mut self.cx;
        cx.remove_link(link);
        match feature {
            Feature::Clipboard => self.clipboard.closed(device, cx),
            Feature::Notifications => self.notifications.closed(device, cx),
            Feature::Media => self.players.closed(device, cx),
            Feature::Continue => self.continuing.look(cx),
            Feature::Settings => self.settings.closed(device, cx),
            Feature::Print => self.printers.closed(device, cx),
        }
    }

    fn there(&mut self, link: &Link, commands: &[Command]) {
        let (device, feature) = link;
        let cx = &mut self.cx;
        let far = cx.far_mut(link).map(|far| far.apply(commands));
        let changed = far.unwrap_or_default();
        if !changed.is_empty() {
            match feature {
                Feature::Clipboard => self.clipboard.there(device, &changed, cx),
                Feature::Notifications => self.notifications.look(device, &self.presence, cx),
                Feature::Media => self.players.there(device, cx),
                Feature::Continue => self.continuing.look(cx),
                Feature::Settings => self.settings.there(device, cx),
                Feature::Print => self.printers.there(device, cx),
            }
        }
        // Whatever else they say, such as events and requests, is nothing that anyone here has asked for.
        for command in commands {
            if let Command::Response { seq, props, .. } = command
                && self.cx.is_answer(*seq, Some(link))
            {
                self.answer(*seq, props);
            }
        }
    }

    // -- What took a while ------------------------------------------------------------

    fn done(&mut self, done: Done) {
        let cx = &mut self.cx;
        match done {
            Done::Read(token, data) => self.clipboard.send(token, data, cx),
            Done::Stash(number, path) => self.clipboard.stashed(number, path, cx),
            Done::Hash(path, name) => self.settings.hashed(path, name, cx),
            Done::ReadFile(seq, data) => self.settings.read_file(seq, data, cx),
            Done::KeepPart(name, result) => self.settings.kept(&name, result, cx),
            Done::Themes(all) => self.settings.themes(all, cx),
            Done::Install(id, is_done) => self.settings.installed(&id, is_done, cx),
            Done::BackUp(is_done) => self.settings.backed_up(is_done, cx),
            Done::OpenPdf(number, size) => self.printers.opened_file(number, size, cx),
            Done::ReadPdf(number, at, data) => self.printers.read(number, at, data, cx),
            Done::KeepPdf(job, have) => self.printers.kept(&job, have, cx),
            Done::PrintPdf(job, result) => self.printers.printed(&job, result, cx),
        }
    }
}
