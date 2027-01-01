//! The surface, keyboard and keys for another device. `byo-reach` gets everything there, see `services/reach/REACH.md`.

mod draw;
mod keys;
mod pad;

use std::collections::BTreeMap;
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::gestures::{Do, Gestures, Phase};
use byo_kit::keys::KeyStyle;
use byo_kit::motion::Point;
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::scrolls::Scroll;
use byo_kit::tr;
use byo_kit::{device, formats, menus};

use keys::{Mods, Said};
use pad::Pad;

pub const APP: &str = "org.byo.Trackpad";

/// The object that stands for the hands of the other device
const PAD: &str = "pad";

const SETTINGS: [(&str, &str); 4] = [
    ("device", ""),
    ("pace", "normal"),
    ("keys", "true"),
    ("mode", TRACKPAD),
];

const TRACKPAD: &str = "trackpad";
const CONTROLLER: &str = "controller";

/// How often a ball moves on by itself
const FRAME: Duration = Duration::from_millis(16);

/// How fast the pointer is
const PACES: [(&str, f64); 3] = [("slow", 0.6), ("normal", 1.0), ("fast", 1.6)];

/// Text goes on its way in pieces of so many characters.
const PIECE: usize = 1000;

struct Device {
    name: String,
    is_online: bool,
}

struct App {
    out: SharedOut,
    is_open: bool,
    is_minimized: bool,
    /// Those that can be controlled, by their IDs
    devices: BTreeMap<String, Device>,
    /// What others say about devices and keys
    tree: ObjectTree,
    device: Option<String>,
    /// The one that the setting wants, which may not be there yet
    wanted: String,
    /// The device that `pad` is for now, and whether it is the controller of a game there
    asked: Option<(String, bool)>,
    state: String,
    why: String,
    is_slow: bool,
    gestures: Gestures,
    mods: Mods,
    style: KeyStyle,
    pace: String,
    /// It is the controller of a game, and not a trackpad.
    is_pad: bool,
    pad: Pad,
    /// What the other device knows of it
    held: String,
    has_field: bool,
    has_keys: bool,
    /// A new field is the way to empty it.
    field: u64,
    typed: String,
    bar: Parts,
    body: Parts,
    menus: Parts,
}

impl App {
    fn new(out: SharedOut) -> Self {
        out.batch(|em| {
            em.observe_many(&["reach-device", "key-bindings"])?;
            em.upsert("app", "main", &[val("app-id", APP)])?;
            for (key, default) in SETTINGS {
                let props = [
                    val("domain", "trackpad"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            Ok(())
        });
        Self {
            out,
            is_open: false,
            is_minimized: false,
            devices: BTreeMap::new(),
            tree: ObjectTree::new(),
            device: None,
            wanted: String::new(),
            asked: None,
            state: String::new(),
            why: String::new(),
            is_slow: false,
            gestures: Gestures::default(),
            mods: Mods::default(),
            style: KeyStyle::default(),
            pace: "normal".into(),
            is_pad: false,
            pad: Pad::default(),
            held: String::new(),
            has_field: false,
            has_keys: true,
            field: 0,
            typed: String::new(),
            bar: Parts::default(),
            body: Parts::default(),
            menus: Parts::default(),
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
        self.draw();
    }

    /// Whether someone can use the surface. A short interruption isn't a reason to take it away.
    fn is_on(&self) -> bool {
        matches!(&*self.state, "on" | "lost") && self.device.is_some()
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let (bar, body, menus) = (draw::bar(self), draw::body(self), draw::menus(self));
        let mut page = Page::new(());
        self.bar.update_in("toolbar", "bar", bar, &mut page);
        self.body.update("rest", body, &mut page);
        self.menus.update_in("menu", "menus", menus, &mut page);
        if self.is_pad && self.is_on() {
            self.pad.draw(&mut page);
        }
        page.send(&self.out);
    }

    /// Why there is no surface: a title, a sentence, and whether one can try again
    fn problem(&self) -> (String, &'static str, bool) {
        let Some(device) = self.device.as_ref().and_then(|d| self.devices.get(d)) else {
            return (tr!("Choose a Device").into(), "", false);
        };
        let name = &device.name;
        match (&*self.state, &*self.why) {
            ("asking", _) => (
                tr!("Waiting for Permission from “{device}”", device = name),
                "",
                false,
            ),
            ("locked", _) => (
                tr!("“{device}” Is Locked", device = name),
                tr!("Unlock it to continue."),
                false,
            ),
            ("failed", "denied") => (
                tr!("“{device}” Doesn’t Allow This", device = name),
                tr!("Allow this device to control it in the settings there."),
                true,
            ),
            ("ended", "stopped") => (tr!("Stopped on “{device}”", device = name), "", true),
            ("ended", "busy" | "taken") => (
                tr!("Another Device Is Controlling “{device}”", device = name),
                "",
                true,
            ),
            _ if !device.is_online => (tr!("Waiting for “{device}”", device = name), "", false),
            ("failed" | "ended", _) => {
                (tr!("Can’t Connect to “{device}”", device = name), "", true)
            }
            _ => (tr!("Connecting to “{device}”…", device = name), "", false),
        }
    }

    // -- What goes there ----------------------------------------------------------------------

    fn say(&self, said: Said) {
        if self.asked.is_none() || said.is_empty() {
            return;
        }
        self.page(|page| {
            for (kind, props) in &said {
                page.message(kind, PAD, props);
            }
        });
    }

    fn act(&mut self, acts: &[Do]) {
        let at = |by: &Point| {
            [("dx", by.x), ("dy", by.y)]
                .map(|(name, by)| val(name, format!("{by:.3}")))
                .to_vec()
        };
        let mut said = Said::new();
        for act in acts {
            match act {
                Do::Move(by) => said.push(("move", at(by))),
                Do::Press(button) => said.push(("press", vec![val("button", *button)])),
                Do::Release(button) => {
                    said.push(("release", vec![val("button", *button)]));
                    // Such as for a click with Shift
                    self.mods.used(&mut said);
                }
                Do::Scroll(by, phase) => {
                    let mut props = at(by);
                    match phase {
                        Phase::Start => props.push(val("phase", "start")),
                        Phase::End => props.push(val("phase", "end")),
                        Phase::Move | Phase::Glide => {}
                    }
                    said.push(("scroll", props));
                }
                Do::Desk(what) => said.push(("do", vec![val("what", *what)])),
            }
        }
        let is_changed = said.iter().any(|(kind, _)| *kind == "up");
        self.say(said);
        if is_changed {
            self.draw();
        }
    }

    /// Say which device it is about, or that it is none now. Nobody is controlled by a window that nobody sees.
    fn connect(&mut self) {
        let wanted = self.device.clone();
        let wanted = wanted.filter(|_| !self.is_minimized && self.is_open);
        let wanted = wanted.map(|device| (device, self.is_pad));
        if wanted == self.asked {
            return;
        }
        self.let_go();
        self.state.clear();
        self.why.clear();
        self.page(|page| match &wanted {
            Some((device, is_pad)) => {
                let mut props = vec![val("device", device.as_str())];
                props.extend(is_pad.then(|| val("kind", CONTROLLER)));
                page.put("remote-control", PAD, &props);
            }
            None => page.remove("remote-control", PAD),
        });
        self.asked = wanted;
    }

    /// Whatever is held here isn't held there any more.
    fn let_go(&mut self) {
        let mut acts = Vec::new();
        self.gestures.stop(&mut acts);
        self.act(&acts);
        let mut said = Said::new();
        self.mods.clear(&mut said);
        self.say(said);
        self.pad.forget();
        self.hold();
    }

    /// Say what is pressed on the controller, if that is something else than before.
    fn hold(&mut self) {
        let held = self.pad.state().text();
        if self.is_pad && held != self.held {
            self.say(vec![("hold", vec![val("state", held.as_str())])]);
            self.held = held;
        }
    }

    /// Be a trackpad or a controller.
    fn set_mode(&mut self, mode: &str) {
        let is_pad = mode == CONTROLLER;
        if is_pad != self.is_pad {
            self.let_go();
            self.is_pad = is_pad;
            self.has_field = false;
            self.held.clear();
            self.pad.set_wants("");
            self.connect();
        }
    }

    fn choose(&mut self, device: Option<String>) {
        self.device = device;
        self.connect();
        self.draw();
    }

    /// The one that was used last, or the only one there is
    fn find(&mut self) {
        let has = |device: &String| self.devices.contains_key(device);
        if self.device.as_ref().is_some_and(has) {
            return;
        }
        let found = match has(&self.wanted) {
            true => Some(self.wanted.clone()),
            false if self.devices.len() == 1 => self.devices.keys().next().cloned(),
            false => None,
        };
        self.device = found;
        self.connect();
    }

    // -- Text -----------------------------------------------------------------------------------

    fn field_id(&self) -> String {
        format!("say-{}", self.field)
    }

    fn empty_field(&mut self) {
        self.typed.clear();
        self.field += 1;
    }

    fn typing(&mut self, value: &str) {
        value.clone_into(&mut self.typed);
        // While a key such as ⌘ is held, it is a shortcut and not text.
        if let Some(letter) = value.chars().last().filter(|_| self.mods.has_any()) {
            let mut said = Said::new();
            self.mods.letter(letter, &mut said);
            self.say(said);
            self.empty_field();
            self.draw();
        }
    }

    /// Without any text, it is the key Enter.
    fn send(&mut self) {
        let mut said = Said::new();
        let text: Vec<char> = self.typed.chars().collect();
        if text.is_empty() {
            if let Some(enter) = keys::find("enter") {
                self.mods.key(enter, &mut said);
            }
            self.say(said);
            return self.draw();
        }
        for piece in text.chunks(PIECE) {
            let piece: String = piece.iter().collect();
            said.push(("type", vec![val("text", piece)]));
        }
        self.say(said);
        self.empty_field();
        self.draw();
    }

    // -- What people do ------------------------------------------------------------------------

    fn store(&self, key: &str, value: &str) {
        let value = [val("value", value)];
        self.page(|page| page.message("set", &format!("set-{key}"), &value));
    }

    fn set(&mut self, key: &str, value: &str) {
        match key {
            "device" => {
                value.clone_into(&mut self.wanted);
                self.find();
            }
            "pace" => {
                let known = PACES.iter().find(|p| p.0 == value).unwrap_or(&PACES[1]);
                self.gestures.pace = known.1;
                known.0.clone_into(&mut self.pace);
            }
            "mode" => self.set_mode(value),
            _ => self.has_keys = value != "false",
        }
        self.draw();
    }

    fn command(&mut self, name: &str) -> bool {
        match name {
            "close" => self.is_open = false,
            "keyboard" if self.is_on() && !self.is_pad => {
                self.has_field = !self.has_field;
                self.empty_field();
            }
            "keys" => {
                let has_keys = !self.has_keys;
                self.store("keys", &has_keys.to_string());
                self.set("keys", &has_keys.to_string());
            }
            TRACKPAD | CONTROLLER => {
                self.store("mode", name);
                self.set_mode(name);
            }
            "send" => self.send(),
            "retry" => {
                self.state.clear();
                self.page(|page| page.message("retry", PAD, &[]));
            }
            _ => {
                let Some(pace) = name.strip_prefix("pace-") else {
                    return false;
                };
                self.store("pace", pace);
                self.set("pace", pace);
            }
        }
        self.draw();
        true
    }

    fn key(&mut self, name: &str) -> bool {
        let Some(key) = keys::find(name) else {
            return false;
        };
        let mut said = Said::new();
        self.mods.key(key, &mut said);
        self.say(said);
        self.draw();
        true
    }

    /// Returns whether to capture the pointer.
    fn pointer(&mut self, kind: &str, props: &[Prop], now: u64) -> bool {
        // On a phone, a mouse is a finger as well.
        let is_mouse = !device::is_finger("w", props)
            && get(props, "pointer-type").is_none_or(|kind| kind == "mouse");
        let id = get(props, "pointer-id").unwrap_or("mouse");
        let of = |name| number(props, name).unwrap_or(0.0);
        let at = Point {
            x: of("client-x"),
            y: of("client-y"),
        };
        let button = get(props, "button").unwrap_or("0");
        let mut acts = Vec::new();
        match (kind, button) {
            ("pointerdown", "0") => self.gestures.down(id, at, is_mouse, now, &mut acts),
            ("pointerup", "0") => self.gestures.up(id, now, &mut acts),
            ("pointerdown" | "pointerup", "1" | "2") if is_mouse => {
                let name = if button == "1" { "middle" } else { "right" };
                self.gestures.button(name, kind == "pointerdown", &mut acts);
            }
            ("pointermove", _) => self.gestures.moved(id, at, now, &mut acts),
            ("pointercancel" | "lostpointercapture", _) => self.gestures.stop(&mut acts),
            _ => {}
        }
        self.act(&acts);
        kind == "pointerdown"
    }

    /// A wheel, or a touchpad of this device. It says how far the content goes, and we how far one looks.
    fn scroll(&mut self, props: &[Prop]) {
        let by = |by: Point| Point { x: -by.x, y: -by.y };
        let act = match Scroll::of(props) {
            Scroll::Move(far) => Do::Scroll(by(far), Phase::Move),
            Scroll::Turn(far) => Do::Scroll(by(far), Phase::Glide),
            Scroll::End => Do::Scroll(Point::default(), Phase::End),
            // The system here knows best how it goes on.
            Scroll::Momentum => {
                let of = |name| number(props, name).unwrap_or(0.0);
                let far = Point {
                    x: of("delta-x"),
                    y: of("delta-y"),
                };
                Do::Scroll(by(far), Phase::Glide)
            }
        };
        self.act(&[act]);
    }

    fn state(&mut self, props: &[Prop]) {
        let of = |name| get(props, name).unwrap_or_default().to_owned();
        let was_on = self.is_on();
        (self.state, self.why) = (of("state"), of("why"));
        self.is_slow = has(props, "slow");
        if !was_on && self.is_on() {
            self.held.clear();
        }
        if was_on && !self.is_on() {
            self.let_go();
            self.has_field = false;
        }
        self.draw();
    }

    /// Returns whether it was handled, and whether to capture the pointer.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop], now: u64) -> (bool, bool) {
        let value = get(props, "value").unwrap_or_default();
        let is_handled = match (id, kind) {
            (_, "ping") => true,
            ("surface", "scroll") => {
                self.scroll(props);
                true
            }
            ("surface", _) => return (true, self.pointer(kind, props, now)),
            (pad::VIEW, "resize") => {
                self.pad.resize(props);
                self.draw();
                true
            }
            (pad::VIEW, _) => {
                let captures = self.pad.pointer(kind, props, Instant::now());
                self.hold();
                self.draw();
                return (true, captures);
            }
            (PAD, "game") => {
                self.pad.set_wants(get(props, "wants").unwrap_or_default());
                self.hold();
                self.draw();
                true
            }
            (PAD, "state") => {
                self.state(props);
                true
            }
            ("main", "open" | "activate") => {
                self.open();
                self.connect();
                true
            }
            ("main", "quit") | ("w", "close") => {
                self.is_open = false;
                true
            }
            ("w", "configure") => {
                device::configured("w", props);
                self.is_minimized = has(props, "minimized");
                self.page(|page| page.resize("w", props));
                self.connect();
                self.draw();
                true
            }
            ("w", "activate") => {
                let seat = get(props, "seat").unwrap_or_default();
                self.page(|page| page.focus("body", seat));
                true
            }
            ("body", "keydown") => match menus::pressed(&draw::MENUS, props) {
                Some(name) => self.command(name),
                None => false,
            },
            ("device", "change") => {
                self.store("device", value);
                self.choose(Some(value.to_owned()));
                true
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("say", _)), _) if id != self.field_id() => true,
                (Some(("say", _)), "input") => {
                    self.typing(value);
                    true
                }
                (Some(("say", _)), "change") => {
                    value.clone_into(&mut self.typed);
                    if has(props, "entered") {
                        self.send();
                    }
                    true
                }
                (Some(("set", key)), "change") => {
                    self.set(key, value);
                    true
                }
                (Some(("menu", name)), "activate") | (Some(("do", name)), "press") => {
                    self.command(name)
                }
                (Some(("key", name)), "press") => self.key(name),
                (Some(("mod", name)), "press") => {
                    let mut said = Said::new();
                    self.mods.press(name, &mut said);
                    self.say(said);
                    self.draw();
                    true
                }
                _ => false,
            },
        };
        (is_handled, false)
    }

    /// Returns whether to go on.
    fn update(&mut self, command: Command, now: u64) -> bool {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let (is_handled, captures) = self.event(kind.as_str(), &id, &props, now);
                let mut answer = vec![val("handled", is_handled.to_string())];
                answer.extend(captures.then(|| val("capture", "true")));
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return self.is_open;
            }
            Command::Request { kind, seq, .. } => {
                let answer = [val("error", "unhandled")];
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            _ => {}
        }
        true
    }

    fn commands(&mut self, commands: Vec<Command>, now: u64) -> bool {
        if self.is_open && formats::is_new(&commands) {
            self.page(|page| page.patch("app-window", "w", &[val("title", tr!("Trackpad"))]));
        }
        self.tree.apply(&commands, str::to_owned, |_, _| ());
        let is_news = |c: &Command| {
            matches!(
                c,
                Command::Upsert { .. } | Command::Patch { .. } | Command::Destroy { .. }
            )
        };
        if commands.iter().any(is_news) {
            self.learn();
        }
        commands.into_iter().all(|c| self.update(c, now))
    }

    /// Know what others say now.
    fn learn(&mut self) {
        let all = self.tree.objects_of_type("key-bindings");
        let style = all.first().map(|k| text(k, "style"));
        self.style = KeyStyle::from_name(style);
        let all = self.tree.objects_of_type("reach-device");
        let all = all.into_iter().filter(|d| is(d, "control"));
        let known = all.map(|object| {
            let device = Device {
                name: text(object, "name").to_owned(),
                is_online: text(object, "state") == "online",
            };
            (text(object, "device").to_owned(), device)
        });
        self.devices = known.collect();
        let is_gone = |device: &String| !self.devices.contains_key(device);
        if self.device.as_ref().is_some_and(is_gone) {
            self.device = None;
        }
        self.find();
        self.connect();
        self.draw();
    }

    fn tick(&mut self, now: u64) {
        if self.pad.is_rolling() {
            self.pad.roll(Instant::now());
            self.hold();
            self.draw();
        }
        if self.gestures.next().is_some_and(|next| next <= now) {
            let mut acts = Vec::new();
            self.gestures.tick(now, &mut acts);
            self.act(&acts);
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let start = Instant::now();
    let now = || start.elapsed().as_millis() as u64;
    let mut app = App::new(SharedOut::new(io::stdout()));
    formats::observe(&app.out);
    app.open();
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    loop {
        let next = app.gestures.next().map(|next| next.saturating_sub(now()));
        let wait = Duration::from_millis(next.unwrap_or(3_600_000));
        let wait = if app.pad.is_rolling() {
            wait.min(FRAME)
        } else {
            wait
        };
        let commands = match inputs.recv_timeout(wait) {
            Ok(commands) => commands,
            Err(RecvTimeoutError::Timeout) => Vec::new(),
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if !app.commands(commands, now()) {
            break;
        }
        app.tick(now());
    }
}

#[cfg(test)]
mod tests;
