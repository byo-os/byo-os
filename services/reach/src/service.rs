//! Brings all of it together: what others want, what comes from other devices, and what people see of it.

use std::collections::{BTreeMap, BTreeSet};

use byo::{Command, Prop};
use byo_kit::keys::KeyStyle;
use byo_kit::linked::Device;
use byo_kit::out::{SharedOut, clean, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::tr;

use crate::arm::{Arm, Heard, State};
use crate::cross::{Crossing, FARTHEST, Pushed, Ready};
use crate::guest::Guests;
use crate::messages::{About, Entry, Why};
use crate::outside::{Outside, Passes, With};
use crate::peers::{self, LINK, News, device_of, serve_props};
use crate::side::{Neighbor, Side};
use crate::sound::run::Event;
use crate::sound::{APP, Kind, Sounds};
use crate::world::{OBSERVED, World};

const NOTHING: [Prop; 0] = [];

/// In front of everything else, but not of questions about permissions
const FRONT: &str = "1650000";

/// How long to wait until asking for streams again, in milliseconds
const SERVE_AGAIN: u64 = 5000;

const MOST_CONTROLS: usize = 8;

/// What a `remote-control` can be told
const MESSAGES: [&str; 10] = [
    "remote-control?move",
    "remote-control?press",
    "remote-control?release",
    "remote-control?scroll",
    "remote-control?down",
    "remote-control?up",
    "remote-control?type",
    "remote-control?do",
    "remote-control?hold",
    "remote-control?retry",
];

/// A `remote-control`: an app that wants to be the hands of another device
struct Control {
    arm: Arm,
    /// Why it is over, until the app wants to try again
    ended: Option<Why>,
    /// What it was told last
    told: Vec<Prop>,
}

pub struct Service {
    out: SharedOut,
    /// What others know us as
    client: String,
    outside: Box<dyn Outside>,
    passes: Passes,
    world: World,
    /// What the other devices know about this one
    about: About,
    controls: BTreeMap<String, Control>,
    /// Devices next to our screens, with a stream that is ready for when someone goes there
    near: BTreeMap<String, Arm>,
    neighbors: Vec<Neighbor>,
    is_near_on: bool,
    crossing: Crossing,
    guests: Guests,
    sounds: Sounds,
    /// When to ask for the streams of each service
    serve_at: BTreeMap<&'static str, u64>,
    /// Objects that say how it is, by their types and IDs
    shown: BTreeMap<(&'static str, String), Vec<Prop>>,
    has_menu: bool,
    seq: u64,
}

macro_rules! with {
    ($self:ident, $page:expr, $now:expr) => {
        &mut With {
            page: $page,
            world: &$self.world,
            passes: &mut $self.passes,
            outside: &mut *$self.outside,
            now: $now,
        }
    };
}

impl Service {
    pub fn new(out: SharedOut, client: &str, outside: Box<dyn Outside>, now: u64) -> Self {
        let world = World::new();
        let mut serve_at = BTreeMap::new();
        for service in peers::Service::ALL {
            serve_at.insert(service.name(), now);
        }
        if outside.sound_problem().is_some() {
            serve_at.remove(peers::Service::Sound.name());
        }
        out.batch(|em| {
            em.observe_many(&OBSERVED)?;
            em.handle_many(&MESSAGES)
        });
        out.page(|page| {
            page.put("reach", "main", &NOTHING);
            let setting = |key: &str, default: &str| {
                let place = [val("domain", "devices"), val("key", key)];
                place
                    .into_iter()
                    .chain([val("default", default)])
                    .collect::<Vec<_>>()
            };
            page.put("setting", "arrangement", &setting("arrangement", ""));
            page.put("setting", "one-pointer", &setting("one-pointer", "true"));
            // Whatever happens, this ends it. Nobody can take it away.
            let stop = [val("keys", "Ctrl+Alt+Meta+Backspace"), flag("always")];
            page.put("shortcut", "stop-all", &stop);
        });
        Self {
            out,
            client: client.to_owned(),
            outside,
            passes: Passes::default(),
            about: world.about(),
            world,
            controls: BTreeMap::new(),
            near: BTreeMap::new(),
            neighbors: Vec::new(),
            is_near_on: true,
            crossing: Crossing::default(),
            guests: Guests::default(),
            sounds: Sounds::default(),
            serve_at,
            shown: BTreeMap::new(),
            has_menu: false,
            seq: 0,
        }
    }

    // -- What comes in ----------------------------------------------------------------------

    pub fn commands(&mut self, commands: &[Command], now: u64) {
        let was_online = self.online();
        self.world.apply(commands);
        let mut page = Page::new(());
        for command in commands {
            self.command(command, &mut page, now);
        }
        for device in self.online().difference(&was_online) {
            let arms = self.controls.values_mut().map(|c| &mut c.arm);
            for arm in arms.chain(self.near.values_mut()) {
                if arm.device == *device {
                    arm.hurry(now);
                }
            }
        }
        self.settle(page, now);
    }

    /// Those that streams can be opened to, so none that is lost
    fn online(&self) -> BTreeSet<String> {
        let all = self.world.devices().into_iter();
        all.filter(Device::is_usable).map(|d| d.id).collect()
    }

    fn command(&mut self, command: &Command, page: &mut Page, now: u64) {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                let is_handled = self.event(kind, id, props, page, now);
                let answer = [val("handled", is_handled.to_string())];
                page.write(|em| em.ack(kind, *seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => self.message(kind.as_str(), target, props, page, now),
            Command::Request {
                kind, seq, props, ..
            } => {
                let answer = self.request(kind.as_str(), props, page, now);
                page.write(|em| em.response(kind.as_str(), *seq, &answer));
            }
            Command::Response {
                kind, seq, props, ..
            } => match kind.as_str() {
                "pass" => self.passes.answer(*seq, props, &mut *self.outside),
                "serve" => self.serve(*seq, props, now),
                _ => {}
            },
            _ => {}
        }
    }

    fn serve(&mut self, seq: u64, props: &[Prop], now: u64) {
        let service = usize::try_from(seq)
            .ok()
            .and_then(|s| peers::Service::ALL.get(s));
        let Some(service) = service else {
            return;
        };
        if has(props, "error") {
            // There may be no account yet, or `byo-devices` isn't running.
            self.serve_at.insert(service.name(), now + 6 * SERVE_AGAIN);
        } else {
            self.outside.serve(*service, props.to_vec());
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop], page: &mut Page, now: u64) -> bool {
        match (id, kind) {
            (_, "ping") => {}
            ("arrangement", "change") => {
                self.neighbors = Neighbor::parse_all(get(props, "value").unwrap_or_default());
            }
            ("one-pointer", "change") => {
                self.is_near_on = get(props, "value") != Some("false");
            }
            ("stop-all", "activate") => self.stop_all(page, now),
            ("sign", "activate" | "open-menu") => self.open_menu(page),
            ("sign", "close-menu") | ("sign-menu", "close") => self.close_menu(page),
            ("stop" | "stop-now", "activate") => {
                self.close_menu(page);
                self.guests.end(Some(Why::Stopped), page);
                self.guests.stop_pads(page);
                self.sounds.stop(false, page, now);
            }
            ("note" | "sound-note", "close") => page.remove("notification", id),
            ("grab", "blur") => self.go_home(None, page, now),
            ("grab", _) => {
                let Some(device) = self.crossing.away().map(|exit| exit.device.clone()) else {
                    return false;
                };
                let arm = self.near.get_mut(&device);
                return arm.is_some_and(|arm| arm.event(kind, props, now));
            }
            (_, "push") => self.pushed(id, props, now),
            (_, "press") => {
                let is_yes = byo_kit::alert::Answer::of(props).button == "allow";
                return self.sounds.answered(id, is_yes, with!(self, page, now));
            }
            _ => return false,
        }
        true
    }

    fn message(&mut self, kind: &str, target: &str, props: &[Prop], page: &mut Page, now: u64) {
        let own = target.strip_prefix(&*self.client);
        let own = own.and_then(|id| id.strip_prefix(':')).unwrap_or(target);
        match (own, kind) {
            ("main", "stop") => return self.stop_all(page, now),
            (_, "end") if self.sounds.end(own, page, now) => return,
            _ => {}
        }
        let Some(control) = self.controls.get_mut(target) else {
            return;
        };
        if kind == "retry" {
            control.ended = None;
            if control.arm.has_failed() {
                let device = control.arm.device.clone();
                control.arm = Arm::new(&device, with!(self, page, now));
            } else {
                control.arm.hurry(now);
            }
            return;
        }
        control.arm.act(kind, props, now);
    }

    /// Returns the answer.
    fn request(&mut self, kind: &str, props: &[Prop], page: &mut Page, now: u64) -> Vec<Prop> {
        let device = device_of(get(props, "device").unwrap_or_default()).to_owned();
        if let Some(kind) = Kind::of(kind) {
            let with = with!(self, page, now);
            return match self.sounds.start(&device, kind, props, with) {
                Ok(id) => vec![val("link", format!("{}:{id}", self.client))],
                Err((error, text)) => vec![val("error", error), val("text", text)],
            };
        }
        if kind != "arrange" {
            return vec![val("error", "unhandled")];
        }
        match self.arrange(&device, props, page) {
            Ok(()) => Vec::new(),
            Err(error) => vec![val("error", error)],
        }
    }

    /// Put a device next to a screen, or nowhere.
    fn arrange(
        &mut self,
        device: &str,
        props: &[Prop],
        page: &mut Page,
    ) -> Result<(), &'static str> {
        let old = self.neighbors.iter().position(|n| n.device == device);
        if get(props, "side") == Some("none") {
            self.neighbors.remove(old.ok_or("unknown")?);
        } else {
            if self.world.device(device).is_none() {
                return Err("unknown");
            }
            let side = get(props, "side").and_then(Side::of).ok_or("side")?;
            let screens = &self.world.screens;
            let screen = match get(props, "of") {
                Some(of) => screens.iter().find(|s| s.id == of || s.key() == of),
                None => screens.main(),
            };
            let screen = screen.ok_or("screen")?;
            let known = self.near.get(device).and_then(size_of);
            let mut new = Neighbor {
                device: device.to_owned(),
                side,
                of: screen.key().to_owned(),
                offset: number(props, "offset").unwrap_or(0.0),
                size: known.or_else(|| old.and_then(|o| self.neighbors[o].size)),
            };
            new.settle(&screen.whole());
            match old {
                Some(at) => self.neighbors[at] = new,
                None => self.neighbors.push(new),
            }
        }
        self.save(page);
        Ok(())
    }

    fn save(&self, page: &mut Page) {
        let lines: Vec<_> = self.neighbors.iter().map(Neighbor::to_string).collect();
        let value = [val("value", lines.join("\n")), val("type", "list")];
        page.message("set", "arrangement", &value);
    }

    /// Something about streams to or from other devices
    pub fn news(&mut self, news: News, now: u64) {
        let mut page = Page::new(());
        self.hear(news, &mut page, now);
        self.settle(page, now);
    }

    fn arm(&mut self, stream: u64) -> Option<&mut Arm> {
        let arms = self.controls.values_mut().map(|c| &mut c.arm);
        arms.chain(self.near.values_mut())
            .find(|a| a.stream == stream)
    }

    fn hear(&mut self, news: News, page: &mut Page, now: u64) {
        match news {
            News::Asking(stream) => {
                self.sounds.asking(stream, page);
                if let Some(arm) = self.arm(stream) {
                    arm.asking();
                }
            }
            News::Open(stream, _, link) => {
                let about = self.about.clone();
                match self.arm(stream) {
                    Some(arm) => arm.open(link, about, now),
                    None => self.sounds.open(stream, link, with!(self, page, now)),
                }
            }
            News::Incoming(stream, peers::Service::Input, who, _, link) => {
                self.guests.incoming(stream, who, link, self.about.clone());
            }
            News::Incoming(stream, peers::Service::Sound, who, args, link) => {
                let kind = args["kind"].as_str().and_then(Kind::of);
                self.sounds.incoming(stream, who, kind, link, now);
            }
            News::Data(stream, data) => {
                if self.sounds.has(stream) {
                    self.sounds.said(stream, &data, with!(self, page, now));
                } else if self.guests.has(stream) {
                    let is_away = !self.crossing.is_home();
                    let with = with!(self, page, now);
                    self.guests.said(stream, &data, is_away, with);
                } else {
                    self.said(stream, &data, page, now);
                }
            }
            News::Datagram(stream, data) => {
                if self.sounds.has(stream) {
                    self.sounds.packet(stream, &data, with!(self, page, now));
                } else if let Some(arm) = self.arm(stream) {
                    arm.datagram(&data, now);
                } else {
                    self.guests.datagram(stream, &data, with!(self, page, now));
                }
            }
            News::Info(stream, info) => {
                self.sounds.info(stream, info, page);
                if let Some(arm) = self.arm(stream) {
                    arm.info = info;
                }
            }
            News::Gone(stream, error) => {
                if let Some(error) = &error {
                    tracing::info!("a stream has ended: {error}");
                }
                self.guests.gone(stream, page);
                let with = with!(self, page, now);
                self.sounds.gone(stream, error.as_ref(), with);
                if let Some(arm) = self.arm(stream) {
                    arm.gone(error.as_ref(), now);
                }
            }
            News::Unserved(service) => {
                self.serve_at.insert(service.name(), now + SERVE_AGAIN);
            }
        }
    }

    /// What a device says that is controlled from here
    fn said(&mut self, stream: u64, data: &[u8], page: &mut Page, now: u64) {
        let controls = &mut self.controls;
        if let Some((id, control)) = controls.iter_mut().find(|(_, c)| c.arm.stream == stream) {
            match control.arm.said(data, now) {
                // It begins again by itself once that is over.
                Heard::Ended(Why::Locked) | Heard::Nothing | Heard::Started => {}
                Heard::Ended(why) => {
                    control.ended = Some(why);
                    if control.arm.is_pad() {
                        control.arm.leave(now);
                    }
                }
                Heard::Back(_) => control.arm.leave(now),
                Heard::Game(wants) => {
                    let id = id.clone();
                    page.write(|em| em.event("game", self.seq, &id, &[val("wants", wants)]));
                    self.seq += 1;
                }
            }
            return;
        }
        let Some(arm) = self.near.values_mut().find(|a| a.stream == stream) else {
            return;
        };
        let device = arm.device.clone();
        let is_away = |s: &Self| s.crossing.away().is_some_and(|e| e.device == device);
        match arm.said(data, now) {
            Heard::Started if self.crossing.arrived(&device, now) => self.grab(page),
            Heard::Started => {
                if let Some(arm) = self.near.get_mut(&device) {
                    arm.leave(now);
                }
            }
            Heard::Back(along) if is_away(self) => self.go_home(Some(along), page, now),
            Heard::Ended(_) => self.go_home(None, page, now),
            Heard::Back(_) | Heard::Nothing | Heard::Game(_) => {}
        }
        self.learn_size(&device, page);
    }

    /// The other device has another screen now, so its edge is shorter or longer.
    fn learn_size(&mut self, device: &str, page: &mut Page) {
        let Some(size) = self.near.get(device).and_then(size_of) else {
            return;
        };
        let new = |n: &&mut Neighbor| n.device == device && n.size != Some(size);
        if let Some(neighbor) = self.neighbors.iter_mut().find(new) {
            neighbor.size = Some(size);
            let mut screens = self.world.screens.iter();
            if let Some(screen) = screens.find(|s| s.key() == neighbor.of) {
                neighbor.settle(&screen.whole());
            }
            self.save(page);
        }
    }

    pub fn sound(&mut self, event: Event, now: u64) {
        let mut page = Page::new(());
        self.sounds.event(event, with!(self, &mut page, now));
        self.settle(page, now);
    }

    // -- Across the edge ------------------------------------------------------------------------

    fn ready(&self, device: &str) -> Ready {
        let (Some(found), Some(arm)) = (self.world.device(device), self.near.get(device)) else {
            return Ready::Offline;
        };
        let rtt = found.rtt.unwrap_or(0.0).max(arm.rtt());
        match arm.state() {
            _ if !found.is_online() => Ready::Offline,
            _ if found.way != "local" || rtt >= FARTHEST => Ready::Far,
            State::Ready | State::On => Ready::Yes,
            State::Locked => Ready::Locked,
            State::Failed(_) | State::Asking => Ready::NotAllowed,
            State::Connecting | State::Lost => Ready::Connecting,
        }
    }

    fn pushed(&mut self, id: &str, props: &[Prop], now: u64) {
        let Some(device) = id.strip_prefix("edge-") else {
            return;
        };
        let Some(neighbor) = self.neighbors.iter().find(|n| n.device == device) else {
            return;
        };
        let along = if neighbor.side.is_upright() { "y" } else { "x" };
        let push = Pushed {
            by: number(props, "by").unwrap_or(0.0),
            is_end: has(props, "end"),
            at: number(props, along).unwrap_or(0.0),
            holds_button: has(props, "button"),
        };
        if let Some(exit) = self.crossing.pushed(neighbor, push, now)
            && let Some(arm) = self.near.get_mut(device)
        {
            arm.start(Some(Entry {
                side: exit.side.opposite(),
                along: exit.along,
            }));
        }
    }

    /// The pointer is over there now. Here, there is a view that gets everything that the keyboard and the mouse do.
    fn grab(&mut self, page: &mut Page) {
        let Some(exit) = self.crossing.away() else {
            return;
        };
        let screen = self.world.screens.iter().find(|s| s.key() == exit.of);
        let name = (self.world.device(&exit.device)).map_or_else(String::new, |d| d.name);
        let style = match self.world.is_mac() {
            true => KeyStyle::Mac,
            false => KeyStyle::Pc,
        };
        let mut props = vec![
            val(
                "class",
                "absolute left-0 top-0 w-full h-full flex-col items-center justify-end pb-6",
            ),
            val("order", FRONT),
            val("cursor", "none"),
            flag("focusable"),
            flag("focus-over"),
            flag("pointer-lock"),
            flag("all-keys"),
            val(
                "events",
                "keydown, keyup, textinput, pointerdown, pointermove, pointerup, auxclick, scroll, blur",
            ),
        ];
        props.extend(screen.map(|s| val("screen", s.id.as_str())));
        page.put_with("view", "grab", &props, |page| {
            let class = "flex-row items-center gap-2 px-3 py-1.5 rounded-full bg-raised border border-line shadow-lg";
            page.view("grab-note", class, |page| {
                page.text("grab-name", &tr!("Controlling “{name}”", name), "text-sm text-fg");
                let keys = style.show("Control+Alt+Meta+Backspace");
                // Translators: {keys} is a keyboard shortcut
                page.text("grab-keys", &tr!("{keys} to stop", keys), "text-sm text-fg-muted");
            });
        });
        page.focus("grab", "");
    }

    /// The keyboard and the mouse belong to this device again.
    fn go_home(&mut self, along: Option<f64>, page: &mut Page, now: u64) {
        let is_asking = matches!(self.crossing.state, crate::cross::State::Asking { .. });
        let exit = self.crossing.home(along, now);
        if exit.is_some() || is_asking {
            for arm in self.near.values_mut() {
                arm.leave(now);
            }
        }
        let Some(exit) = exit else {
            return;
        };
        page.remove("view", "grab");
        let screen = self.world.screens.iter().find(|s| s.key() == exit.of);
        if let Some(screen) = screen {
            let (x, y) = exit.side.inside(&screen.whole(), exit.at);
            let to = [val("x", format!("{x:.1}")), val("y", format!("{y:.1}"))];
            page.message("point", &self.world.pointer(), &to);
        }
    }

    // -- What people see, and how they end it ------------------------------------------------------

    /// What others do here now
    fn signs(&self) -> Vec<String> {
        let control = self.guests.who();
        let control =
            control.map(|who| tr!("“{device}” is controlling this device", device = who.name));
        let players = self.guests.players();
        let players = players.map(|name| tr!("“{device}” is a game controller", device = name));
        let all = control.into_iter().chain(players);
        all.chain(self.sounds.signs()).collect()
    }

    fn open_menu(&mut self, page: &mut Page) {
        let signs = self.signs();
        if self.has_menu || signs.is_empty() {
            return;
        }
        self.has_menu = true;
        page.patch_with("tray-item", "sign", |page| {
            page.put_with("menu", "sign-menu", &[], |page| {
                for (i, sign) in signs.iter().enumerate() {
                    let props = [val("label", sign.as_str()), flag("disabled")];
                    page.put("menu-item", &format!("sign-{i}"), &props);
                }
                page.put("menu-item", "sign-line", &[val("type", "separator")]);
                page.put("menu-item", "stop", &[val("label", tr!("Stop"))]);
            });
        });
    }

    fn close_menu(&mut self, page: &mut Page) {
        if std::mem::take(&mut self.has_menu) {
            page.remove("menu", "sign-menu");
        }
    }

    /// In both directions, whatever it is
    fn stop_all(&mut self, page: &mut Page, now: u64) {
        self.go_home(None, page, now);
        self.guests.end(Some(Why::Stopped), page);
        self.guests.stop_pads(page);
        self.sounds.stop(true, page, now);
        for control in self.controls.values_mut() {
            control.arm.leave(now);
            control.ended = Some(Why::Stopped);
        }
    }

    /// The computer has slept. Whoever held something before that doesn't any more.
    pub fn woke(&mut self, now: u64) {
        let mut page = Page::new(());
        self.go_home(None, &mut page, now);
        self.guests.end(Some(Why::Other), &mut page);
        for control in self.controls.values_mut() {
            control.arm.leave(now);
        }
        self.settle(page, now);
    }

    /// We are about to end.
    pub fn end(&mut self, now: u64) {
        let mut page = Page::new(());
        self.stop_all(&mut page, now);
        page.send(&self.out);
    }

    // -- Time ------------------------------------------------------------------------------------------

    /// When to call [`Service::tick`] if nothing happens before
    pub fn next(&self) -> Option<u64> {
        let arms = self.controls.values().map(|c| &c.arm);
        let arms = arms.chain(self.near.values()).filter_map(Arm::next);
        let others = [self.crossing.next(), self.guests.next(), self.sounds.next()];
        let serve = self.serve_at.values().copied();
        arms.chain(others.into_iter().flatten()).chain(serve).min()
    }

    pub fn tick(&mut self, now: u64) {
        let page = Page::new(());
        self.settle(page, now);
    }

    /// After anything has happened: do what it is time for, and say how it is now.
    fn settle(&mut self, mut page: Page, now: u64) {
        self.catch_up(&mut page, now);
        page.send(&self.out);
    }

    fn catch_up(&mut self, page: &mut Page, now: u64) {
        self.ask_for_streams(page, now);
        let about = self.world.about();
        if about != self.about {
            if about.locked {
                self.go_home(None, page, now);
                for control in self.controls.values_mut() {
                    control.arm.leave(now);
                }
            }
            self.guests.changed(&about, with!(self, page, now));
            for arm in self
                .controls
                .values()
                .map(|c| &c.arm)
                .chain(self.near.values())
            {
                arm.changed(&about);
            }
            self.about = about;
        }
        self.know_controls(page, now);
        self.know_neighbors(page, now);
        if self.crossing.tick(now) {
            self.near.values_mut().for_each(|arm| arm.leave(now));
        }
        self.guests.tick(with!(self, page, now));
        self.sounds.tick(with!(self, page, now));
        for control in self.controls.values_mut() {
            control.arm.tick(with!(self, page, now));
        }
        for arm in self.near.values_mut() {
            arm.tick(with!(self, page, now));
        }
        let is_gone = self.crossing.away().is_some_and(|exit| {
            let arm = self.near.get(&exit.device);
            arm.is_none_or(|a| a.is_lost() || !a.is_on())
        });
        if is_gone {
            self.go_home(None, page, now);
        }
        self.guests.set_game(self.world.game());
        self.tell_controls(page, now);
        self.show(page);
    }

    fn ask_for_streams(&mut self, page: &mut Page, now: u64) {
        for (i, service) in peers::Service::ALL.into_iter().enumerate() {
            let due = self.serve_at.get(service.name());
            if due.is_some_and(|due| *due <= now) {
                self.serve_at.remove(service.name());
                let props = serve_props(service.name(), &[service.feature()]);
                page.write(|em| em.request("serve", i as u64, LINK, &props));
            }
        }
    }

    /// Have an arm for each `remote-control`, and nothing else.
    fn know_controls(&mut self, page: &mut Page, now: u64) {
        let wanted: BTreeMap<_, _> = self.world.controls().into_iter().collect();
        self.controls.retain(|id, control| {
            let is_same = wanted.get(id) == Some(&control.arm.device);
            if !is_same {
                control.arm.leave(now);
            }
            is_same
        });
        for (id, device) in wanted {
            let has_room = self.controls.len() < MOST_CONTROLS;
            if self.controls.contains_key(&id) || !has_room || !crate::side::is_id(&device) {
                continue;
            }
            let control = Control {
                arm: Arm::new(&device, with!(self, page, now)),
                ended: None,
                told: Vec::new(),
            };
            self.controls.insert(id, control);
        }
        let is_locked = self.about.locked;
        for (id, control) in &mut self.controls {
            if self.world.is_pad(id) {
                let can_be = control.arm.state() == State::Ready && control.ended.is_none();
                if can_be && !is_locked {
                    control.arm.be_pad();
                }
                continue;
            }
            let is_idle = control.arm.state() == State::Ready && !control.arm.wants();
            if is_idle && control.ended.is_none() && !is_locked {
                control.arm.start(None);
            }
        }
    }

    /// Have a stream to each device that is next to a screen, so that it is there when someone goes there.
    fn know_neighbors(&mut self, page: &mut Page, now: u64) {
        let online = self.online();
        let is_wanted = |device: &str| {
            let is_next = self.neighbors.iter().any(|n| n.device == device);
            self.is_near_on && is_next && online.contains(device)
        };
        let gone = self.near.keys().filter(|d| !is_wanted(d)).cloned();
        for device in gone.collect::<Vec<_>>() {
            if self.crossing.away().is_some_and(|e| e.device == device) {
                self.go_home(None, page, now);
            }
            self.near.remove(&device);
        }
        let devices = self.neighbors.iter().map(|n| n.device.clone());
        for device in devices.collect::<Vec<_>>() {
            let is_new = !self.near.contains_key(&device);
            if is_new && self.is_near_on && online.contains(&device) {
                let arm = Arm::new(&device, with!(self, page, now));
                self.near.insert(device, arm);
            }
        }
    }

    fn tell_controls(&mut self, page: &mut Page, now: u64) {
        for (id, control) in &mut self.controls {
            let state = control.arm.state();
            let mut props = match (&control.ended, &state) {
                (Some(why), _) => vec![val("state", "ended"), val("why", why.word())],
                (None, State::Failed(why)) => vec![val("state", "failed"), val("why", *why)],
                (None, State::Ready) if control.arm.is_pad_lost(now) => vec![val("state", "lost")],
                (None, State::Ready) if control.arm.is_pad() => vec![val("state", "on")],
                // It is about to begin.
                (None, State::Ready) => vec![val("state", "connecting")],
                (None, state) => vec![val("state", state.word())],
            };
            if state == State::On && control.arm.rtt() > 100.0 {
                props.push(flag("slow"));
            }
            if control.arm.missed > 0 {
                props.push(val("missed", control.arm.missed.to_string()));
            }
            if props != control.told {
                page.write(|em| em.event("state", self.seq, id, &props));
                self.seq += 1;
                control.told = props;
            }
        }
    }

    /// Objects for others
    fn show(&mut self, page: &mut Page) {
        let mut new: BTreeMap<(&'static str, String), Vec<Prop>> = BTreeMap::new();
        for device in self.world.devices() {
            let has_input = device.has(peers::Service::Input.name());
            let has_sound = device.has(peers::Service::Sound.name());
            if !(has_input || has_sound) {
                continue;
            }
            let mut props = vec![
                val("device", device.id.as_str()),
                val("name", device.name.as_str()),
                val("kind", device.kind.as_str()),
                val("state", device.state.word()),
            ];
            let flags = [
                ("own", device.is_own),
                ("control", has_input),
                ("sound", has_sound),
            ];
            props.extend(
                flags
                    .iter()
                    .filter(|(_, is)| *is)
                    .map(|(name, _)| flag(name)),
            );
            new.insert(("reach-device", format!("device-{}", device.id)), props);
        }
        let is_free = self.crossing.is_home() && self.guests.who().is_none() && !self.about.locked;
        for neighbor in &self.neighbors {
            let (width, height) = neighbor.size();
            let ready = self.ready(&neighbor.device);
            let name = self.world.device(&neighbor.device).map(|d| d.name);
            let mut screens = self.world.screens.iter();
            let screen = screens.find(|s| s.key() == neighbor.of && s.of.is_none());
            let mut props = vec![
                val("device", neighbor.device.as_str()),
                val("name", name.unwrap_or_else(|| tr!("Unknown Device").into())),
                val("side", neighbor.side.name()),
                val("offset", neighbor.offset.to_string()),
                val("width", width.to_string()),
                val("height", height.to_string()),
                val("state", if self.is_near_on { ready.word() } else { "off" }),
            ];
            props.extend(screen.map(|s| val("of", s.id.as_str())));
            let id = format!("next-{}", neighbor.device);
            new.insert(("screen-neighbor", id), props);

            let Some(screen) = screen.filter(|s| is_free && !self.world.is_full(&s.id)) else {
                continue;
            };
            if let Some((from, to)) = neighbor
                .edge(&screen.whole())
                .filter(|_| ready == Ready::Yes)
            {
                let props = vec![
                    val("of", screen.id.as_str()),
                    val("side", neighbor.side.name()),
                    val("from", from.to_string()),
                    val("to", to.to_string()),
                ];
                new.insert(("screen-edge", format!("edge-{}", neighbor.device)), props);
            }
        }
        let signs = self.signs();
        if !signs.is_empty() {
            let props = vec![
                val("app-id", APP),
                val("title", signs[0].as_str()),
                val("icon", "sf:rectangle.and.hand.point.up.left fd:input-mouse"),
                val("status", "attention"),
                val("tooltip", signs.join("\n")),
                flag("has-menu"),
                flag("menu-only"),
            ];
            new.insert(("tray-item", "sign".into()), props);
        }
        self.tell_of_strangers(&new, page);
        for (kind, id) in self.shown.keys().filter(|k| !new.contains_key(*k)) {
            page.remove(kind, id);
            // The menu is in there.
            self.has_menu &= *kind != "tray-item";
        }
        for ((kind, id), props) in &new {
            if self.shown.get(&(*kind, id.clone())) != Some(props) {
                page.put(kind, id, props);
            }
        }
        self.shown = new;
    }

    /// A small icon is enough if it is one's own device. If it is that of someone else, there is a notification as well.
    fn tell_of_strangers(
        &self,
        new: &BTreeMap<(&'static str, String), Vec<Prop>>,
        page: &mut Page,
    ) {
        let sign = ("tray-item", "sign".to_owned());
        let (was_there, is_there) = (self.shown.contains_key(&sign), new.contains_key(&sign));
        let stranger = self.guests.who().filter(|who| !who.is_own);
        if let Some(who) = stranger.filter(|_| is_there && !was_there) {
            let body = match who.person.is_empty() {
                true => tr!(
                    "“{device}” is using the pointer and keyboard.",
                    device = who.name
                ),
                false => {
                    let person = clean(&who.person, 60);
                    tr!(
                        "{person} is using the pointer and keyboard with “{device}”.",
                        person,
                        device = who.name
                    )
                }
            };
            let note = [
                val("app", tr!("Trackpad")),
                val("app-id", APP),
                val("summary", tr!("This device is being controlled")),
                val("body", body),
                flag("transient"),
            ];
            page.put_with("notification", "note", &note, |page| {
                page.put("action", "stop-now", &[val("label", tr!("Stop"))]);
            });
        } else if was_there && !is_there {
            page.remove("notification", "note");
        }
    }
}

/// How large the main screen of the other device is
fn size_of(arm: &Arm) -> Option<(f64, f64)> {
    let main = arm.about.as_ref()?.screens.first()?;
    Some((main.width.round(), main.height.round()))
}
