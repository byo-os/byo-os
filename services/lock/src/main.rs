//! Locks the screen until someone proves that it is theirs. With `--greeter`, it is what one logs in with instead. See
//! `LOCK.md`.

mod bus;
mod draw;
mod face;
mod fingers;
mod greetd;
// The same as in `byo-keyboard`, which has more keys than we need.
#[allow(dead_code)]
#[path = "../../keyboard/src/layouts.rs"]
mod layouts;
mod pam;
mod pattern;
mod people;
mod phone;
mod readers;
mod setup;
mod talk;
#[cfg(test)]
mod tests;
mod tokens;
mod ways;

use std::collections::HashMap;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::protocol::{RequestKind, ResponseKind};
use byo::{Command, Prop};
use byo_kit::icons::Picture;
use byo_kit::keys::KeyStyle;
use byo_kit::motion::FIRM;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::{Page, Parts, flag_if};
use byo_kit::props::{get, has, number};
use byo_kit::wallpaper::{self, Fit};
use byo_kit::{tr, trc};

use bus::{Event, Tell};
use pattern::{Drawn, Pattern};
use people::{Person, Session};
use phone::{Act, Board, Keys};
use readers::{Read, Reader, Task};
use setup::{Around, Setup};
use talk::{Asker, Say, Secret, Talk};
use ways::{Hash, Way, Ways};

const SEAT: &str = "compositor:seat";

/// How long it can be seen when nobody does anything
const DARK_AFTER: Duration = Duration::from_secs(60);

/// Someone who has just locked the screen is still in front of the camera. It only looks for them after nobody has done anything for that
/// long, and someone has then.
const LEFT: Duration = Duration::from_secs(3);

/// How far it moves to the side if a password is wrong, one after the other
const SHAKES: [i32; 7] = [-14, 12, -9, 7, -4, 2, 0];
const SHAKE: Duration = Duration::from_millis(45);

/// Settings, by our name, and the domain, key and default of each
const SETTINGS: [(&str, &str, &str, &str); 8] = [
    ("after", "lock", "after", "10"),
    ("sleep", "lock", "sleep", "true"),
    ("wallpaper", "desktop", "wallpaper", ""),
    ("wallpaper-dark", "desktop", "wallpaper-dark", ""),
    ("fit", "desktop", "fit", "cover"),
    ("color", "desktop", "color", ""),
    ("keys", "lock", "keys", "letters"),
    ("layouts", "keyboard", "layouts", "auto"),
];

pub enum Input {
    Commands(Vec<Command>),
    /// From the conversation with this number
    Say(u64, Say),
    Bus(Event),
    /// The wallpaper, and which one it is
    Wall(Wall, Picture),
    /// From the reader with this number
    Read(u64, Read),
    /// Whether a PIN or pattern was right, and the number of the check
    Checked(u64, bool),
    /// A new one, for the step of the sheet with this number
    Hashed(u64, Hash),
    Around(Around),
    /// About the component with this number, which is on its way
    News(u64, byo_kit::component::News),
    End,
}

/// What the wallpaper depends on
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Wall {
    path: Option<PathBuf>,
    fit: String,
    color: Option<[u8; 3]>,
    size: (u32, u32),
    is_light: bool,
}

/// Starts a conversation with someone.
type Begin = Box<dyn Fn(&Person, Option<&Session>, u64) -> Talk>;

/// Starts to read a finger and so on. `None` if that can't work here
type Begins = Box<dyn Fn(Task, u64) -> Option<Reader>>;

/// Whoever can log in here, or that there is only one who may open it
pub enum Mode {
    Lock,
    Greeter,
}

pub struct Screen {
    out: SharedOut,
    pub mode: Mode,
    begin: Begin,
    bus: Option<tokio::sync::mpsc::UnboundedSender<Tell>>,
    inputs: Option<Sender<Input>>,
    /// Where it says that the screen is locked, if this crashes
    marker: Option<PathBuf>,
    /// Something is wrong here, so nobody could get back in.
    pub is_broken: bool,

    pub people: Vec<Person>,
    pub sessions: Vec<Session>,
    pub session: usize,
    /// Someone wants this one, whatever they had before.
    is_session_chosen: bool,
    /// The sessions that people have chosen, and who was the last
    chosen: serde_json::Map<String, serde_json::Value>,
    memory: Option<PathBuf>,

    /// The ways to unlock besides the password, and what there is for them
    pub ways: Ways,
    pub around: Around,
    look: Arc<dyn Fn() -> Around + Send + Sync>,
    read: Begins,
    /// What someone enters
    pub way: Way,
    pub pattern: Pattern,
    /// Those that wait for someone, with their numbers
    readers: Vec<(Way, u64, Reader)>,
    /// Those of them that would hear someone now
    waits: Vec<Way>,
    reads: u64,
    checks: u64,
    /// The requests that say when someone has left, and is back
    left: u64,
    back: u64,
    setup: Option<Setup>,

    /// Counts how often it was locked, as each has its own object.
    pub number: u64,
    pub is_shown: bool,
    pub is_dark: bool,
    /// What `byo-screensaver` has for that: the buffer, and how large it is
    pub saver: Option<(String, f64, f64)>,
    pub person: Option<Person>,
    /// Someone who isn't in the list types who they are.
    pub is_other: bool,
    talk: Option<Talk>,
    talks: u64,
    /// What is asked, and whether nobody should see the answer
    pub ask: Option<(String, bool)>,
    has_asked: bool,
    /// What was typed before there was a question
    early: Option<Secret>,
    pub is_busy: bool,
    /// Nothing has to be typed.
    pub is_ready: bool,
    pub message: (String, bool),
    /// What the owner of a lost device says to whoever finds it, such as a phone number. It stays until it is unlocked.
    pub note: String,
    /// Each question has a new field.
    pub field: u64,
    /// On a phone, one only sees the clock until someone swipes up.
    pub is_up: bool,
    /// Someone wants the keys on the screen, though this isn't a phone.
    pub wants_keys: bool,
    /// Where a finger that does that began
    lifted: Option<f64>,
    pub keys: Keys,
    shaken: Option<(usize, Instant)>,
    may_sleep: bool,

    settings: HashMap<&'static str, String>,
    pub is_light: bool,
    /// Of the main screen, in pixels, and as large as things are on it
    size: (u32, u32),
    pub area: (f64, f64),
    wall: Wall,
    /// Pictures of `byo-wallpapers`, by the IDs of their objects. They come before those in the settings.
    from_web: HashMap<String, Vec<Prop>>,
    pub image: Option<Image>,
    pub is_bright: bool,
    faces: HashMap<String, Option<Image>>,
    key_style: KeyStyle,
    idle: u64,
    /// The computer may lock itself after this request is answered.
    is_waiting_for_use: bool,
    /// When to ask again, as there is no compositor yet, or it has crashed
    ask_again: Option<Instant>,
    requests: u64,
    parts: Parts,
    known: byo::screens::Screens,
    /// What the main screen is, as `appearance` says it. It only counts if there are no others.
    says_phone: bool,
    /// The ID of the screen that one can log in on. It is the main one if this isn't there.
    on: String,
    /// The one that someone uses, as the window daemon says it
    used: String,
    /// What is on the other screens, as it was drawn, by their keys
    sides: Vec<(String, Vec<u8>)>,
}

impl Screen {
    pub fn new(out: SharedOut, mode: Mode, begin: Begin) -> Self {
        out.batch(|em| {
            em.observe_many(&[
                "appearance",
                "key-bindings",
                "screen",
                "screensaver",
                "wallpaper",
                "window-manager",
            ])?;
            byo_kit::formats::begin();
            em.observe(byo_kit::formats::OBSERVED)?;
            for (id, domain, key, default) in SETTINGS {
                em.upsert(
                    "setting",
                    id,
                    &[
                        val("domain", domain),
                        val("key", key),
                        val("default", default),
                    ],
                )?;
            }
            if matches!(mode, Mode::Lock) {
                em.upsert("locker", "screen", &[])?;
            }
            Ok(())
        });
        let mut screen = Self {
            out,
            mode,
            begin,
            bus: None,
            inputs: None,
            marker: None,
            is_broken: false,
            people: Vec::new(),
            sessions: Vec::new(),
            session: 0,
            is_session_chosen: false,
            chosen: serde_json::Map::new(),
            memory: None,
            ways: Ways::default(),
            around: Around::default(),
            look: Arc::new(Around::default),
            read: Box::new(|_, _| None),
            way: Way::Password,
            pattern: Pattern::default(),
            readers: Vec::new(),
            waits: Vec::new(),
            reads: 0,
            checks: 0,
            left: 0,
            back: 0,
            setup: None,
            number: 0,
            is_shown: false,
            is_dark: false,
            saver: None,
            person: None,
            is_other: false,
            talk: None,
            talks: 0,
            ask: None,
            has_asked: false,
            early: None,
            is_busy: false,
            is_ready: false,
            message: Default::default(),
            note: String::new(),
            field: 0,
            is_up: false,
            wants_keys: false,
            lifted: None,
            keys: Keys::default(),
            shaken: None,
            may_sleep: false,
            settings: SETTINGS
                .iter()
                .map(|(id, .., default)| (*id, (*default).to_owned()))
                .collect(),
            is_light: false,
            size: (0, 0),
            area: (0.0, 0.0),
            wall: Wall::default(),
            from_web: HashMap::new(),
            image: None,
            is_bright: false,
            faces: HashMap::new(),
            key_style: KeyStyle::from_name(None),
            idle: 0,
            is_waiting_for_use: false,
            ask_again: None,
            requests: 0,
            parts: Parts::default(),
            known: Default::default(),
            says_phone: false,
            on: String::new(),
            used: String::new(),
            sides: Vec::new(),
        };
        screen.bind_keys();
        screen.wait_for_nobody();
        screen
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn request(&mut self, kind: &str, target: &str, props: &[Prop]) -> u64 {
        self.requests += 1;
        let seq = self.requests;
        self.out.batch(|em| em.request(kind, seq, target, props));
        seq
    }

    // Which screen it is on

    /// The one that one can log in on, and that has all the rest
    pub fn host(&self) -> Option<&byo::screens::Screen> {
        self.known.get(&self.on).or(self.known.main())
    }

    /// Whether it looks as on a phone: that is one, or someone wants its keys.
    pub fn is_phone(&self) -> bool {
        self.wants_keys || self.is_on_phone()
    }

    /// Whether that is a phone. The others are as they are.
    pub fn is_on_phone(&self) -> bool {
        match self.host() {
            Some(host) if self.known.len() > 1 => host.is_phone(),
            host => self.says_phone || host.is_some_and(|s| s.is_phone()),
        }
    }

    /// There is a phone next to a monitor, so one goes on with whichever one takes. With only monitors, it stays on the main one.
    pub fn is_mixed(&self) -> bool {
        let phones = self.known.iter().filter(|s| s.is_phone()).count();
        phones > 0 && phones < self.known.len()
    }

    /// The object that hides the screen
    pub fn kind(&self) -> &'static str {
        match self.mode {
            Mode::Lock => "lock",
            Mode::Greeter => "view",
        }
    }

    /// Someone goes on at another screen, by its key.
    fn go_to(&mut self, key: &str) {
        let screen = self.known.iter().find(|s| s.key() == key);
        let Some(id) = screen.map(|s| s.id.clone()) else {
            return;
        };
        let was_phone = self.is_phone();
        self.on = id;
        // The compositor shows nothing else meanwhile, whichever of them comes first.
        let props = [val("screen", self.on.clone())];
        let root = format!("screen-{}", self.number);
        self.page(|page| page.patch(self.kind(), &root, &props));
        if self.is_phone() != was_phone {
            self.lower();
        }
        self.draw_wall();
        self.draw();
        self.focus();
    }

    /// Another device, or another screen
    fn devices_changed(&mut self, was_phone: bool) {
        if !self.on.is_empty() && self.known.get(&self.on).is_none() {
            self.on.clear();
            if self.is_shown {
                let root = format!("screen-{}", self.number);
                self.page(|page| page.patch(self.kind(), &root, &[Prop::remove("screen")]));
            }
        }
        if self.is_phone() != was_phone || (self.wants_keys && self.is_on_phone()) {
            self.lower();
            self.draw();
            self.focus();
        }
    }

    /// Someone swipes up on a phone while the other screen has the field. Then that is here.
    fn lift_side(&mut self, kind: &str, key: &str, props: &[Prop]) {
        let y = number(props, "client-y").unwrap_or(0.0);
        match (kind, self.lifted) {
            ("pointerdown", _) if get(props, "button").unwrap_or("0") == "0" => {
                self.lifted = Some(y);
            }
            ("pointerup", Some(from)) => {
                self.lifted = None;
                if from - y > phone::UP || (from - y).abs() < phone::TAP {
                    self.go_to(key);
                    self.raise();
                }
            }
            ("pointercancel", _) => self.lifted = None,
            _ => {}
        }
    }

    fn bind_keys(&self) {
        if matches!(self.mode, Mode::Lock) {
            let keys = match self.key_style {
                KeyStyle::Mac => "Ctrl+Meta+q",
                _ => "Meta+l Ctrl+Alt+l",
            };
            self.page(|page| page.put("shortcut", "key", &[val("keys", keys)]));
        }
    }

    // When it locks by itself

    /// Asks to hear when nobody has done anything for a while.
    fn wait_for_nobody(&mut self) {
        let after = match (self.is_shown, &self.mode) {
            (true, _) => DARK_AFTER,
            (false, Mode::Greeter) => return,
            (false, Mode::Lock) => match self.settings["after"].parse::<f64>() {
                Ok(minutes) if minutes > 0.0 => {
                    Duration::from_secs_f64((minutes * 60.0).clamp(5.0, 1e7))
                }
                // It doesn't.
                _ => {
                    self.idle = 0;
                    return;
                }
            },
        };
        self.is_waiting_for_use = false;
        self.idle = self.request("idle", SEAT, &[val("after", after.as_millis().to_string())]);
    }

    fn nobody_there(&mut self) {
        if self.is_waiting_for_use {
            // Someone is back.
            self.is_dark = false;
            self.start_readers();
            self.look_for_face();
            self.draw();
            self.focus();
            return self.wait_for_nobody();
        }
        if self.is_broken {
            // It would only say so again and again.
            return;
        }
        if self.is_shown {
            self.go_dark();
        } else if !self.lock() {
            self.wait_for_nobody();
        } else if self.saver.is_some() {
            // It goes on, as nobody is there who would want to see something else.
            self.go_dark();
        }
    }

    fn go_dark(&mut self) {
        self.is_dark = true;
        self.stop_readers();
        self.lower();
        self.draw();
        self.is_waiting_for_use = true;
        self.idle = self.request("active", SEAT, &[]);
    }

    // Locking

    /// Returns whether it is locked now.
    pub fn lock(&mut self) -> bool {
        if self.is_shown {
            return true;
        }
        if self.is_broken || self.people.is_empty() {
            tracing::error!("the screen can't be locked, as nobody could open it again");
            let note = [
                val("title", tr!("The screen can’t be locked")),
                val("body", tr!("Passwords can’t be checked on this computer.")),
                // Translators: The name of the program that locks the screen
                val("app-name", trc!("noun", "Lock")),
            ];
            self.page(|page| page.put("notification", "broken", &note));
            return false;
        }
        if let Some(marker) = &self.marker
            && let Err(e) = std::fs::write(marker, session_name())
        {
            tracing::warn!("can't write {}: {e}", marker.display());
        }
        // Whoever locks it in between has left.
        self.end_setup();
        self.show();
        self.start_readers();
        self.wait_for_face();
        if let Some(bus) = &self.bus {
            let _ = bus.send(Tell::IsLocked(true));
        }
        true
    }

    pub fn show(&mut self) {
        self.number += 1;
        (self.is_shown, self.is_dark) = (true, false);
        self.parts = Parts::default();
        self.message = Default::default();
        self.person = None;
        self.checks += 1;
        self.pattern.clear();
        self.way = self.first_way();
        self.keys.set_layouts(&self.settings["layouts"]);
        self.on.clear();
        if self.is_mixed() {
            let used = self.known.get(&self.used).or(self.host());
            self.on = used.map_or(String::new(), |s| s.id.clone());
        }
        self.lower();
        self.draw_wall();
        let n = self.number;
        self.page(|page| draw::root(n, &self.mode, self, page));
        match &self.people[..] {
            [one] => self.choose(one.clone()),
            _ => {
                let last = self.chosen.get("last").and_then(|l| l.as_str());
                let last = last.and_then(|l| self.people.iter().find(|p| p.user == l).cloned());
                match last {
                    Some(last) => self.choose(last),
                    None => self.draw(),
                }
            }
        }
        self.wait_for_nobody();
    }

    /// It was them.
    fn open(&mut self) {
        self.stop_readers();
        self.pattern.clear();
        self.checks += 1;
        self.is_busy = false;
        (self.is_shown, self.is_ready, self.is_dark) = (false, false, false);
        self.note.clear();
        (self.talk, self.ask, self.early) = (None, None, None);
        let id = format!("screen-{}", self.number);
        self.page(|page| page.patch("lock", &id, &[flag("open")]));
        self.page(|page| page.remove("lock", &id));
        self.draw_sides();
        if let Some(marker) = &self.marker {
            let _ = std::fs::remove_file(marker);
        }
        if let Some(bus) = &self.bus {
            let _ = bus.send(Tell::IsLocked(false));
        }
        self.wait_for_nobody();
    }

    // On a phone

    /// Only show the clock, and forget what was typed. The login screen has more to choose from, so it is always up.
    fn lower(&mut self) {
        self.is_up = matches!(self.mode, Mode::Greeter);
        self.wants_keys = false;
        self.lifted = None;
        self.keys.take();
        self.keys.board = match &*self.settings["keys"] {
            _ if self.way == Way::Pin => Board::Digits,
            "digits" => Board::Digits,
            _ => Board::Letters,
        };
        self.keys.is_pin = self.way == Way::Pin;
    }

    fn raise(&mut self) {
        (self.is_up, self.lifted) = (true, None);
        if self.is_ready {
            // There is nothing to type, and nobody swipes by accident.
            return self.open();
        }
        self.draw();
        self.focus();
    }

    /// A finger moves the clock up. Returns whether it was about that.
    fn lift(&mut self, kind: &str, props: &[Prop]) -> bool {
        let y = number(props, "client-y").unwrap_or(0.0);
        let id = format!("clock-{}", self.number);
        match (kind, self.lifted) {
            ("pointerdown", _) if get(props, "button").unwrap_or("0") == "0" => {
                self.lifted = Some(y);
            }
            ("pointermove", Some(from)) => {
                let to = format!("{:.0}", (y - from).min(0.0));
                let props = [val("translate-y", to), val("transition", "none")];
                self.page(|page| page.patch("view", &id, &props));
            }
            ("pointerup", Some(from)) if from - y > phone::UP || (from - y).abs() < phone::TAP => {
                self.raise();
            }
            ("pointerup" | "pointercancel", Some(_)) => {
                self.lifted = None;
                let transition = format!("translate-y {}", FIRM.name());
                let props = [val("translate-y", "0"), val("transition", transition)];
                self.page(|page| page.patch("view", &id, &props));
            }
            _ => return false,
        }
        true
    }

    /// Someone has pressed one of our own keys, or a real one.
    fn type_key(&mut self, act: Act) {
        if self.is_busy {
            return;
        }
        if act == Act::Enter {
            let typed = self.keys.take();
            match self.asks_who() {
                true => self.choose_named(typed.trim()),
                false => self.submit(typed),
            }
            return self.draw();
        }
        self.keys.act(act);
        let kind = match act {
            Act::To(Board::Digits) => Some("digits"),
            Act::To(Board::Letters) => Some("letters"),
            _ => None,
        };
        // Whoever has a password with only digits wants these the next time as well.
        if let Some(kind) = kind.filter(|k| self.way != Way::Pin && *k != self.settings["keys"]) {
            self.settings.insert("keys", kind.to_owned());
            self.page(|page| page.message("set", "keys", &[val("value", kind)]));
        }
        self.draw();
    }

    /// What our keys, and what one swipes, are told. Returns whether it was for them.
    fn phone_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if !self.is_phone() || !self.is_shown || self.is_dark {
            return false;
        }
        let name = id.rsplit_once('-').map_or(id, |(name, _)| name);
        match (kind, name) {
            (_, "lift") if !self.is_up => return self.lift(kind, props),
            ("keydown", "screen") if !self.is_up => self.raise(),
            ("pointerdown", "enter") => self.type_key(Act::Enter),
            ("pointerdown", _) if id.starts_with("key-") => match self.keys.find(id) {
                Some(act) => {
                    self.type_key(act);
                    if matches!(act, Act::Type(_)) && !self.is_busy {
                        self.keys.press(id, Instant::now());
                    }
                }
                None => return false,
            },
            ("pointerup" | "pointercancel", _) if id.starts_with("key-") => self.keys.lift(id),
            ("textinput", "typed") => {
                if !self.is_busy {
                    self.keys.insert(get(props, "text").unwrap_or_default());
                    self.draw();
                }
            }
            ("keydown", "typed") => match get(props, "key") {
                Some("Enter") => self.type_key(Act::Enter),
                Some("Backspace") => self.type_key(Act::Backspace),
                Some("Escape") => {
                    self.lower();
                    self.go_back();
                    self.draw();
                    self.focus();
                }
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    // The conversation

    pub fn choose(&mut self, person: Person) {
        let session = self.chosen.get(&person.user).and_then(|s| s.as_str());
        let session = session.filter(|_| !self.is_session_chosen);
        if let Some(at) = session.and_then(|id| self.sessions.iter().position(|s| s.id == id)) {
            self.session = at;
        }
        self.person = Some(person);
        self.is_other = false;
        self.keys.take();
        self.message = Default::default();
        self.start_talk();
        self.draw();
        self.focus();
    }

    fn start_talk(&mut self) {
        if matches!(self.mode, Mode::Lock) && self.ways.has_others() {
            // PAM only hears of it once there is a password. Conversations that nobody finishes would count as wrong passwords.
            self.talks += 1;
            self.field += 1;
            (self.talk, self.ask, self.is_ready) = (None, None, false);
            return;
        }
        self.start_talk_now();
    }

    fn start_talk_now(&mut self) {
        let Some(person) = &self.person else {
            return;
        };
        self.talks += 1;
        self.field += 1;
        (self.ask, self.has_asked, self.is_ready) = (None, false, false);
        self.talk = Some((self.begin)(
            person,
            self.sessions.get(self.session),
            self.talks,
        ));
    }

    pub fn heard(&mut self, talk: u64, say: Say) {
        if self.setup_heard(talk, &say) || talk != self.talks || self.talk.is_none() {
            return;
        }
        match say {
            Say::Ask { text, is_secret } => {
                let is_first = !std::mem::replace(&mut self.has_asked, true);
                if let Some(early) = self.early.take().filter(|_| is_secret && is_first) {
                    self.is_busy = true;
                    if let Some(talk) = &self.talk {
                        talk.answer(early);
                    }
                } else {
                    self.is_busy = false;
                    if !is_first {
                        self.field += 1;
                    }
                    self.ask = Some((text, is_secret));
                }
            }
            Say::Tell { text, is_wrong } => self.message = (text, is_wrong),
            Say::End(Ok(())) if matches!(self.mode, Mode::Greeter) => {
                self.remember();
                // greetd starts the session once we have ended.
                std::process::exit(0);
            }
            Say::End(Ok(())) if self.has_asked => {
                self.ways.opens(Way::Password);
                return self.open();
            }
            // Someone without a password still has to want it.
            Say::End(Ok(())) => (self.is_ready, self.is_busy) = (true, false),
            Say::End(Err(error)) => {
                self.message = match &*error {
                    "" => (tr!("Incorrect password").to_owned(), true),
                    _ => (error, true),
                };
                (self.is_busy, self.early, self.talk) = (false, None, None);
                self.shaken = Some((0, Instant::now()));
                // If nothing was asked, it would go on like this forever.
                if self.has_asked {
                    self.start_talk();
                }
            }
        }
        self.draw();
        self.focus();
    }

    /// Someone has typed something.
    fn submit(&mut self, text: Secret) {
        if self.is_ready {
            return self.open();
        }
        if text.is_empty() || self.is_busy {
            // Whoever presses Enter is there.
            return self.look_for_face();
        }
        if self.way != Way::Password {
            return self.check(text);
        }
        self.message = Default::default();
        self.is_busy = true;
        match (&self.talk, self.ask.take()) {
            (Some(talk), Some(_)) => talk.answer(text),
            (Some(_), None) => self.early = Some(text),
            (None, _) => {
                self.early = Some(text);
                self.start_talk_now();
            }
        }
        self.draw();
    }

    // The other ways

    /// Whether this opens the screen now. If the device is lost, only the password does.
    pub fn allows(&self, way: Way) -> bool {
        matches!(self.mode, Mode::Lock)
            && !self.is_broken
            && self.note.is_empty()
            && self.ways.counts(way)
    }

    fn first_way(&self) -> Way {
        let first = self.ways.first();
        if self.allows(first) {
            first
        } else {
            Way::Password
        }
    }

    /// Someone wants to enter something else.
    fn use_way(&mut self, way: Way) {
        if self.is_busy || way != Way::Password && !self.allows(way) {
            return;
        }
        self.switch_to(way);
        self.draw();
        self.focus();
    }

    fn switch_to(&mut self, way: Way) {
        self.way = way;
        self.field += 1;
        self.message = Default::default();
        self.pattern.clear();
        let (is_up, wants_keys) = (self.is_up, self.wants_keys);
        self.lower();
        (self.is_up, self.wants_keys) = (is_up, wants_keys && way != Way::Pattern);
    }

    /// A PIN or pattern was entered.
    fn check(&mut self, text: Secret) {
        let way = self.way;
        let hash = match way {
            Way::Pin => self.ways.pin.clone(),
            Way::Pattern => self.ways.pattern.clone(),
            _ => None,
        };
        let Some(hash) = hash.filter(|_| self.allows(way)) else {
            return self.use_way(Way::Password);
        };
        if way == Way::Pin && !text.bytes().all(|b| b.is_ascii_digit()) {
            // It was meant for something else.
            self.message = (tr!("A PIN has only digits").to_owned(), true);
            self.field += 1;
            self.draw();
            return self.focus();
        }
        self.message = Default::default();
        self.is_busy = true;
        self.ways.tries(way);
        self.checks += 1;
        let number = self.checks;
        self.draw();
        self.work(move || Input::Checked(number, hash.is(&text)));
    }

    fn checked(&mut self, number: u64, is_right: bool) {
        if number != self.checks || !self.is_shown {
            return;
        }
        self.is_busy = false;
        if is_right {
            self.ways.opens(self.way);
            return self.open();
        }
        let message = match self.way {
            Way::Pattern => tr!("Incorrect pattern"),
            _ => tr!("Incorrect PIN"),
        };
        self.was_wrong(message);
    }

    /// Someone isn't who they should be.
    fn was_wrong(&mut self, message: &str) {
        self.message = (message.to_owned(), true);
        self.field += 1;
        self.keys.take();
        self.pattern.clear();
        self.shaken = Some((0, Instant::now()));
        if self.ways.is_shut() {
            self.stop_readers();
            self.switch_to(Way::Password);
            self.message = (
                tr!("Too many attempts. Enter your password.").to_owned(),
                true,
            );
        }
        self.draw();
        self.focus();
    }

    /// Readers and keys wait as long as someone could be there.
    fn start_readers(&mut self) {
        if !self.is_shown || self.is_dark {
            return;
        }
        for way in [Way::Fingerprint, Way::Key] {
            self.start_reader(way);
        }
    }

    fn start_reader(&mut self, way: Way) {
        if !self.allows(way) || self.readers.iter().any(|r| r.0 == way) {
            return;
        }
        self.reads += 1;
        let reader = (self.read)(Task::Verify(way, self.ways.clone()), self.reads);
        if let Some(reader) = reader {
            self.readers.push((way, self.reads, reader));
        }
    }

    fn stop_reader(&mut self, way: Way) {
        self.waits.retain(|w| *w != way);
        let count = self.readers.len();
        self.readers.retain(|r| r.0 != way);
        if way == Way::Face && self.readers.len() != count {
            self.camera_is_off();
        }
    }

    fn stop_readers(&mut self) {
        (self.left, self.back) = (0, 0);
        for way in [Way::Fingerprint, Way::Key, Way::Face] {
            self.stop_reader(way);
        }
    }

    /// It looks at whoever comes back, but not at whoever leaves.
    fn wait_for_face(&mut self) {
        if self.allows(Way::Face) {
            let after = val("after", LEFT.as_millis().to_string());
            self.left = self.request("idle", SEAT, &[after, flag("only-input")]);
        }
    }

    fn look_for_face(&mut self) {
        if self.is_shown && !self.is_dark {
            (self.left, self.back) = (0, 0);
            self.start_reader(Way::Face);
            self.draw();
        }
    }

    pub fn is_looking(&self) -> bool {
        self.readers.iter().any(|r| r.0 == Way::Face)
    }

    /// Everyone can see that it is on, as long as it is.
    fn camera_is_on(&self, name: &str) {
        // Translators: What is shown while the screen is locked. A noun
        let props = [val("camera", name), val("app-name", tr!("Lock Screen"))];
        self.page(|page| page.put("camera-use", "camera", &props));
    }

    fn camera_is_off(&self) {
        self.page(|page| page.remove("camera-use", "camera"));
    }

    fn has_read(&mut self, number: u64, read: Read) {
        if self.setup_has_read(number, &read) {
            return;
        }
        let Some(way) = self.readers.iter().find(|r| r.1 == number).map(|r| r.0) else {
            return;
        };
        match read {
            Read::Camera(name) => return self.camera_is_on(&name),
            Read::Waits if self.waits.contains(&way) => return,
            Read::Waits => self.waits.push(way),
            Read::Hint(hint) => self.message = (hint, false),
            Read::Right if self.allows(way) => {
                self.ways.opens(way);
                return self.open();
            }
            Read::Right => self.stop_reader(way),
            Read::Wrong => {
                self.ways.tries(way);
                if way == Way::Face || !self.allows(way) {
                    self.stop_reader(way);
                }
                let message = match (way, self.allows(way)) {
                    (_, false) => match self.way {
                        Way::Pin => tr!("Too many attempts. Enter your PIN."),
                        Way::Pattern => tr!("Too many attempts. Draw your pattern."),
                        _ => tr!("Too many attempts. Enter your password."),
                    },
                    (Way::Face, _) => tr!("Face not recognized"),
                    _ => tr!("Fingerprint not recognized"),
                };
                // What someone types meanwhile stays.
                self.message = (message.to_owned(), true);
                self.shaken = Some((0, Instant::now()));
            }
            Read::Nobody => {
                self.stop_reader(way);
                self.wait_for_face();
            }
            Read::Ended(why) => {
                tracing::info!("{}: {why}", way.name());
                self.stop_reader(way);
                if way == Way::Face {
                    self.message = (why, false);
                }
            }
            // These are only for the sheet.
            Read::Step(_) | Read::NeedsPin(_) | Read::Fingers | Read::Key(_) | Read::Face(_) => {}
        }
        self.draw();
    }

    /// What to do besides typing, for people
    pub fn hint(&self) -> &'static str {
        let waits = |way| self.waits.contains(&way);
        match (waits(Way::Fingerprint), waits(Way::Key)) {
            _ if self.is_looking() => tr!("Looking for your face…"),
            (true, true) => tr!("Touch the fingerprint reader or your security key"),
            (true, false) => tr!("Touch the fingerprint reader"),
            (false, true) => tr!("Touch your security key"),
            (false, false) => "",
        }
    }

    /// Something that takes a moment. What comes out of it is an input.
    fn work(&mut self, job: impl FnOnce() -> Input + Send + 'static) {
        match self.inputs.clone() {
            Some(inputs) => drop(std::thread::spawn(move || inputs.send(job()))),
            None => drop(self.input(job())),
        }
    }

    // Who logs in

    /// Nobody was chosen, and someone has to type who they are.
    pub fn asks_who(&self) -> bool {
        self.person.is_none() && (self.is_other || self.people.is_empty())
    }

    /// Someone has typed who they are.
    fn choose_named(&mut self, user: &str) {
        if user.is_empty() {
            return;
        }
        let known = self.people.iter().find(|p| p.user == user).cloned();
        self.choose(known.unwrap_or(Person {
            name: user.to_owned(),
            user: user.to_owned(),
            home: PathBuf::new(),
        }));
    }

    fn remember(&mut self) {
        let (Some(memory), Some(person)) = (&self.memory, &self.person) else {
            return;
        };
        self.chosen
            .insert("last".into(), person.user.clone().into());
        if let Some(session) = self.sessions.get(self.session) {
            self.chosen
                .insert(person.user.clone(), session.id.clone().into());
        }
        let text = serde_json::Value::from(self.chosen.clone()).to_string();
        if let Err(e) = byo_kit::files::write(memory, text) {
            tracing::warn!("can't remember who it was: {e}");
        }
    }

    fn go_back(&mut self) {
        if matches!(self.mode, Mode::Greeter) {
            (self.person, self.talk, self.ask, self.early) = (None, None, None, None);
            (self.is_other, self.is_busy) = (false, false);
            self.keys.take();
            self.message = Default::default();
            self.draw();
        }
    }

    // How it looks

    pub fn face(&mut self, person: &Person) -> Option<&Image> {
        let out = &self.out;
        let face = self.faces.entry(person.user.clone()).or_insert_with(|| {
            let data = std::fs::read(person.picture()?).ok()?;
            Some(out.lock().upload(&byo_kit::icons::decode(&data, 192)?))
        });
        face.as_ref()
    }

    fn draw(&mut self) {
        if !self.is_shown {
            return;
        }
        // Pictures first, as they need more than what is drawn.
        for person in self
            .people
            .iter()
            .chain(&self.person)
            .cloned()
            .collect::<Vec<_>>()
        {
            self.face(&person);
        }
        let mut parts = std::mem::take(&mut self.parts);
        self.page(|page| {
            parts.update(&format!("all-{}", self.number), draw::all(self), page);
        });
        self.parts = parts;
        self.draw_sides();
    }

    /// Width divided by height of the screen that the picture was made for
    pub fn proportions(&self) -> f64 {
        let (width, height) = self.size;
        f64::from(width.max(1)) / f64::from(height.max(1))
    }

    /// The other screens have the wallpaper, too.
    fn draw_sides(&mut self) {
        let host = self.host().map(|s| s.id.as_str());
        let others = self.known.iter().filter(|s| Some(s.id.as_str()) != host);
        let new: Vec<_> = others
            .filter(|_| self.is_shown)
            .map(|other| {
                let mut page = Page::new(());
                draw::side(self, other, &mut page);
                (other.key().to_owned(), page.commands)
            })
            .collect();
        self.page(|page| {
            for (key, _) in &self.sides {
                if !new.iter().any(|(new, _)| new == key) {
                    page.remove(self.kind(), &draw::side_id(key));
                }
            }
            for side in new.iter().filter(|s| !self.sides.contains(s)) {
                page.commands.extend(&side.1);
            }
        });
        self.sides = new;
    }

    pub fn known_face(&self, person: &Person) -> Option<&Image> {
        self.faces.get(&person.user)?.as_ref()
    }

    /// Keys go to the field, or whatever else there is.
    fn focus(&self) {
        let id = match () {
            () if !self.is_shown || self.is_dark => return,
            // Real keys show what is below the clock, too.
            () if self.is_phone() && !self.is_up => format!("screen-{}", self.number),
            () if self.is_ready => format!("ready-{}", self.field),
            () if self.way == Way::Pattern => format!("screen-{}", self.number),
            () if self.is_phone() && (self.asks_who() || self.person.is_some()) => {
                format!("typed-{}", self.field)
            }
            () if self.is_other => "who".to_owned(),
            () if self.person.is_some() => format!("answer-{}", self.field),
            () => return,
        };
        self.page(|page| page.focus(&id, SEAT));
    }

    /// Everything that depends on the time. Returns when it has to be called again.
    pub fn tick(&mut self, now: Instant) -> Duration {
        if let Some((step, at)) = self.shaken {
            if now >= at {
                let shake = SHAKES.get(step).copied();
                let class = format!(
                    "flex-col items-center gap-3 translate-x-[{}px]",
                    shake.unwrap_or(0)
                );
                let id = format!("person-{}", self.number);
                if self.is_shown && self.person.is_some() {
                    self.page(|page| page.patch("view", &id, &[val("class", class)]));
                }
                self.shaken = shake.map(|_| (step + 1, at + SHAKE));
            }
            return SHAKE;
        }
        if let Some(at) = self.ask_again {
            if now < at {
                return at - now;
            }
            self.ask_again = None;
            self.is_dark = false;
            self.start_readers();
            self.wait_for_nobody();
        }
        if !self.is_shown {
            return Duration::from_secs(3600);
        }
        self.keys.wait(now);
        self.draw();
        let second = jiff::Zoned::now().second();
        let minute = Duration::from_secs(60 - second.clamp(0, 59) as u64);
        let due = self.keys.due();
        due.map_or(minute, |at| minute.min(at.saturating_duration_since(now)))
    }

    fn saver_changed(&mut self) {
        if self.is_shown && self.is_dark {
            self.draw();
        }
    }

    fn draw_wall(&mut self) {
        let set = |name: &str| Some(&*self.settings[name]).filter(|v| !v.is_empty());
        let path = set("wallpaper-dark")
            .filter(|_| !self.is_light)
            .or(set("wallpaper"));
        let path = path.map(|p| match p.strip_prefix("~/") {
            Some(rest) => byo_kit::folders::home().join(rest),
            None => p.into(),
        });
        let wall = Wall {
            path,
            fit: self.settings["fit"].clone(),
            color: set("color").and_then(wallpaper::parse_color),
            size: self.size,
            is_light: self.is_light,
        };
        let wall = match self.of_web() {
            Some(picture) => Wall {
                path: get(picture, "path").map(PathBuf::from),
                fit: get(picture, "fit").unwrap_or_default().to_owned(),
                color: None,
                ..wall
            },
            None => wall,
        };
        if wall == self.wall || wall.size.0 == 0 || wall.size.1 == 0 {
            return;
        }
        self.wall = wall.clone();
        if let Some(inputs) = self.inputs.clone() {
            std::thread::spawn(move || {
                let picture = paint(&wall);
                let _ = inputs.send(Input::Wall(wall, picture));
            });
        }
    }

    /// The one for the screen that one logs in on, or for all of them
    fn of_web(&self) -> Option<&Vec<Prop>> {
        let host = self.host().map(|s| s.id.as_str());
        let is_here = |p: &&Vec<Prop>| get(p, "screen").is_none_or(|s| Some(s) == host);
        self.from_web.values().find(is_here)
    }

    pub fn painted(&mut self, wall: &Wall, picture: &Picture) {
        if *wall != self.wall {
            return;
        }
        self.is_bright = wallpaper::is_bright(&picture.rgba);
        let image = self.out.lock().upload(picture);
        let old = self.image.replace(image);
        if self.is_shown {
            let props = draw::wall(self);
            let id = format!("wall-{}", self.number);
            self.page(|page| page.patch("view", &id, &props));
        }
        self.draw();
        if let Some(old) = old {
            self.out.lock().forget(old);
        }
    }

    // Input

    /// Returns whether there can be more.
    pub fn input(&mut self, input: Input) -> bool {
        match input {
            Input::Commands(commands) => {
                let is_new = byo_kit::formats::is_new(&commands);
                commands.into_iter().for_each(|c| self.command(c));
                if is_new {
                    self.draw();
                }
            }
            Input::Say(number, say) => self.heard(number, say),
            Input::Bus(event) => self.bus(&event),
            Input::Wall(wall, picture) => self.painted(&wall, &picture),
            Input::Read(number, read) => self.has_read(number, read),
            Input::Checked(number, is_right) => self.checked(number, is_right),
            Input::Hashed(number, hash) => self.setup_hashed(number, hash),
            Input::Around(around) => self.is_around(around),
            Input::News(number, news) => self.setup_news(number, news),
            Input::End => return false,
        }
        true
    }

    pub fn bus(&mut self, event: &Event) {
        match event {
            Event::Lock => drop(self.lock()),
            Event::Unlock if self.is_shown => self.open(),
            Event::Unlock => {}
            Event::Wake => {
                self.start_readers();
                self.look_for_face();
                self.draw();
            }
            Event::Sleep => {
                self.stop_readers();
                if self.settings["sleep"] != "false" && self.lock() {
                    // Nobody should see what was there when it wakes up.
                    self.may_sleep = true;
                    let id = format!("screen-{}", self.number);
                    self.request("frame", &id, &[]);
                } else if let Some(bus) = &self.bus {
                    let _ = bus.send(Tell::MaySleep);
                }
            }
        }
    }

    pub fn command(&mut self, command: Command) {
        let was_phone = self.is_phone();
        if self.known.apply(&command) {
            self.devices_changed(was_phone);
            return self.draw_sides();
        }
        let is_whole = matches!(command, Command::Upsert { .. });
        match command {
            Command::Upsert { kind, id, props } if kind == "screensaver" => {
                let side = |name| number(&props, name).unwrap_or(0.0).max(1.0);
                let of = id.rsplit_once(':').map(|(of, _)| of);
                let buffer = get(&props, "buffer").zip(of);
                let buffer = buffer.map(|(name, of)| format!("$buf({of}:{name})"));
                self.saver = buffer.map(|b| (b, side("width"), side("height")));
                self.saver_changed();
            }
            Command::Destroy { kind, .. } if kind == "screensaver" => {
                self.saver = None;
                self.saver_changed();
            }
            Command::Upsert { kind, id, props } if kind == "wallpaper" => {
                self.from_web.insert(id.to_string(), props);
                self.draw_wall();
            }
            Command::Destroy { kind, id } if kind == "wallpaper" => {
                self.from_web.remove(&*id);
                self.draw_wall();
            }
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. } => {
                match &*kind {
                    "appearance" => {
                        if let Some(scheme) = get(&props, "color-scheme") {
                            self.is_light = scheme == "light";
                            self.draw_wall();
                        }
                        if is_whole || has(&props, "device") {
                            let device = get(&props, "device").unwrap_or_default();
                            self.says_phone = byo::screens::is_phone(device);
                            self.devices_changed(was_phone);
                        }
                    }
                    "window-manager" => {
                        if let Some(screen) = get(&props, "screen") {
                            screen.clone_into(&mut self.used);
                        }
                    }
                    "key-bindings" => {
                        self.key_style = KeyStyle::from_props(&props);
                        self.bind_keys();
                    }
                    _ => {}
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                // The key hears when the finger is lifted, wherever that is then.
                let is_key = kind.as_str() == "pointerdown" && id.starts_with("key-");
                flag_if(&mut answer, "capture", is_handled && is_key);
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Message { kind, .. } if kind.as_str() == "lock" => drop(self.lock()),
            // Only `byo-devices` may say this, as the firewall knows.
            Command::Message { kind, props, .. } if kind.as_str() == "note" => {
                self.note = draw::note(get(&props, "text").unwrap_or_default());
                if self.is_shown {
                    if self.note.is_empty() {
                        self.start_readers();
                    } else {
                        // Whoever has it could have seen the PIN, or has a finger to press onto it.
                        self.stop_readers();
                        self.checks += 1;
                        // Passwords are still being checked.
                        self.is_busy &= self.way == Way::Password;
                        self.use_way(Way::Password);
                    }
                    self.draw();
                }
            }
            Command::Message { kind, props, .. } if kind.as_str() == "set-up" => {
                self.set_up(&props)
            }
            Command::Message { kind, props, .. } if kind.as_str() == "forget" => {
                self.forget_way(&props);
            }
            Command::Message { kind, .. } if kind.as_str() == "look" => self.look_around(),
            Command::Request {
                kind: RequestKind::Other(kind),
                seq,
                ..
            } => {
                self.out
                    .batch(|em| em.response(&kind, seq, &[val("error", "unhandled")]));
            }
            Command::Response {
                kind: ResponseKind::Other(kind),
                seq,
                props,
                ..
            } => match &*kind {
                "idle" | "active" if seq == self.idle && has(&props, "error") => {
                    self.ask_again = Some(Instant::now() + Duration::from_secs(2));
                }
                "idle" | "active" if seq == self.idle => self.nobody_there(),
                "idle" if seq == self.left && !has(&props, "error") => {
                    self.left = 0;
                    self.back = self.request("active", SEAT, &[]);
                }
                "active" if seq == self.back && !has(&props, "error") => self.look_for_face(),
                "frame" if std::mem::take(&mut self.may_sleep) => {
                    if let Some(bus) = &self.bus {
                        let _ = bus.send(Tell::MaySleep);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if self.setup_event(kind, id, props) || self.phone_event(kind, id, props) {
            return true;
        }
        let (name, number_of) = id.rsplit_once('-').unwrap_or((id, ""));
        match (kind, name) {
            ("change", _) if self.settings.contains_key(id) => {
                let value = get(props, "value").unwrap_or_default().to_owned();
                let key = SETTINGS
                    .iter()
                    .find(|s| s.0 == id)
                    .expect("it is one of them")
                    .0;
                let is_new = self.settings.insert(key, value.clone()) != Some(value);
                match key {
                    "after" if is_new && !self.is_shown => self.wait_for_nobody(),
                    "after" | "sleep" | "keys" => {}
                    "layouts" if is_new => {
                        self.keys.set_layouts(&self.settings["layouts"]);
                        self.draw();
                    }
                    "layouts" => {}
                    _ => self.draw_wall(),
                }
            }
            ("activate", _) if id == "key" => drop(self.lock()),
            (_, _) if id.starts_with("side-") => {
                let key = &id["side-".len()..];
                let is_phone = self.known.iter().any(|s| s.key() == key && s.is_phone());
                match kind {
                    // That only brings the light back.
                    _ if self.is_dark => {}
                    _ if self.is_mixed() && is_phone => self.lift_side(kind, key, props),
                    "pointerdown" if self.is_mixed() => self.go_to(key),
                    // Whoever presses another screen still wants to type here.
                    "pointerdown" => self.focus(),
                    _ => {}
                }
            }
            ("resize", "screen") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                let scale = number(props, "scale").unwrap_or(1.0);
                self.area = (side("width"), side("height"));
                let pixels = |side: f64| (side * scale).round() as u32;
                self.size = (pixels(self.area.0), pixels(self.area.1));
                self.draw_wall();
                if self.is_phone() {
                    // The keys are as wide as it is.
                    self.draw();
                }
            }
            ("change", "answer")
                if number_of == self.field.to_string() && has(props, "entered") =>
            {
                self.submit(get(props, "value").unwrap_or_default().to_owned().into());
            }
            ("change", _) if id == "who" && has(props, "entered") => {
                self.choose_named(get(props, "value").unwrap_or_default().trim());
            }
            (_, "pattern") if number_of == self.number.to_string() => {
                if self.is_busy || self.way != Way::Pattern || self.is_dark {
                    return true;
                }
                match self.pattern.event(kind, props) {
                    Drawn::Nothing => {}
                    Drawn::Done if self.pattern.count() < ways::DOTS => {
                        // Nobody has one that is so short, so it was by accident.
                        self.pattern.clear();
                        self.draw();
                    }
                    Drawn::Done => self.check(self.pattern.text()),
                    Drawn::Changed => {
                        if kind == "pointerdown" {
                            self.message = Default::default();
                            self.page(|page| setup::capture(id, props, page));
                        }
                        self.draw();
                    }
                }
            }
            ("press", "use") => match number_of {
                "face" => self.look_for_face(),
                "password" => self.use_way(Way::Password),
                name => match Way::of_name(name) {
                    Some(way) if way.is_entered() => self.use_way(way),
                    _ => return false,
                },
            },
            ("press", "ready") => self.submit(Secret::default()),
            ("pointerdown", "one") => {
                if let Some(person) = number_of
                    .parse()
                    .ok()
                    .and_then(|i: usize| self.people.get(i))
                    .cloned()
                {
                    self.choose(person);
                }
            }
            ("press", _) if id == "screen-keys" => {
                let wants_keys = !self.wants_keys;
                self.lower();
                if wants_keys {
                    (self.wants_keys, self.is_up) = (true, true);
                }
                self.draw();
                self.focus();
            }
            ("press", _) if id == "back" => self.go_back(),
            ("press", _) if id == "other" => {
                self.go_back();
                self.is_other = true;
                self.draw();
                self.focus();
            }
            ("keydown", _) if get(props, "key") == Some("Escape") => self.go_back(),
            ("change", _) if id == "session" => {
                let chosen = get(props, "value").unwrap_or_default();
                if let Some(at) = self.sessions.iter().position(|s| s.id == chosen) {
                    (self.session, self.is_session_chosen) = (at, true);
                    // The conversation has to know from the start.
                    if self.person.is_some() {
                        self.start_talk();
                    }
                    self.draw();
                    self.focus();
                }
            }
            ("press", _) if id == "sleep-now" => run("suspend"),
            ("press", _) if id == "restart" => run("reboot"),
            ("press", _) if id == "off" => run("poweroff"),
            _ => return false,
        }
        true
    }
}

fn run(verb: &'static str) {
    std::thread::spawn(move || {
        let result = std::process::Command::new("systemctl").arg(verb).status();
        if !result.is_ok_and(|s| s.success()) {
            tracing::warn!("`systemctl {verb}` doesn't work");
        }
    });
}

fn paint(wall: &Wall) -> Picture {
    let back = wall.color.unwrap_or(if wall.is_light {
        [0xec, 0xec, 0xf0]
    } else {
        [0x14, 0x14, 0x18]
    });
    let file = wall
        .path
        .as_ref()
        .and_then(|p| wallpaper::of(p, wall.size, Fit::parse(&wall.fit), back, wall.is_light));
    match (file, wall.color) {
        (Some(picture), _) => picture,
        (None, Some([r, g, b])) if wall.path.is_none() => Picture {
            width: 1,
            height: 1,
            rgba: vec![r, g, b, 255],
        },
        _ => wallpaper::own(wall.size, wall.is_light),
    }
}

/// The orchestrator that this belongs to. A new session isn't locked because an old one was.
fn session_name() -> String {
    std::os::unix::process::parent_id().to_string()
}

/// For `byo-devices`: the password comes on stdin. 0 is right, 1 is wrong, 2 is that nobody can know.
fn check_password() -> i32 {
    use std::io::Read;
    let mut password = Secret::default();
    if io::stdin()
        .take(4096)
        .read_to_string(&mut password)
        .is_err()
    {
        return 2;
    }
    let Some(me) = people::me().filter(|_| pam::is_there()) else {
        return 2;
    };
    let (sender, says) = mpsc::channel();
    let check = move |asker: &Asker| pam::check(&me.user, asker);
    let talk = Talk::start(check, move |say| drop(sender.send(say)));
    let mut password = Some(password);
    while let Ok(say) = says.recv() {
        match say {
            Say::Ask {
                is_secret: true, ..
            } => match password.take() {
                Some(password) => talk.answer(password),
                None => return 1,
            },
            Say::Ask { .. } => return 2,
            Say::Tell { .. } => {}
            Say::End(result) => return i32::from(result.is_err()),
        }
    }
    2
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    if std::env::args().any(|a| a == "--check") {
        std::process::exit(check_password());
    }
    let is_greeter = std::env::args().any(|a| a == "--greeter");
    let out = SharedOut::new(io::stdout());
    let (sender, inputs) = mpsc::channel();
    let says = sender.clone();
    let begin: Begin = Box::new(move |person, session, number| {
        let says = says.clone();
        let say = move |say| drop(says.send(Input::Say(number, say)));
        let user = person.user.clone();
        if !is_greeter {
            return Talk::start(move |asker: &Asker| pam::check(&user, asker), say);
        }
        let (command, environment) = session
            .map(|s| (s.command.clone(), s.environment()))
            .unwrap_or_default();
        let log_in = move |asker: &Asker| {
            let socket =
                std::env::var_os("GREETD_SOCK").ok_or("Start the login screen with greetd")?;
            let stream = UnixStream::connect(socket).map_err(|e| e.to_string())?;
            greetd::log_in(stream, &user, &command, &environment, asker)
        };
        Talk::start(log_in, say)
    });
    let mut screen = Screen::new(
        out,
        if is_greeter {
            Mode::Greeter
        } else {
            Mode::Lock
        },
        begin,
    );
    screen.inputs = Some(sender.clone());
    if is_greeter {
        screen.people = people::all(&std::fs::read_to_string("/etc/passwd").unwrap_or_default());
        let data =
            std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
        let folders: Vec<PathBuf> = data
            .split(':')
            .map(|d| PathBuf::from(d).join("wayland-sessions"))
            .collect();
        screen.sessions = people::sessions(&folders);
        let memory = std::env::var_os("BYO_GREETER_CACHE")
            .map_or_else(|| "/var/cache/byo-greeter".into(), PathBuf::from);
        let memory = memory.join("last.json");
        let text = std::fs::read_to_string(&memory).unwrap_or_default();
        screen.chosen = serde_json::from_str(&text).unwrap_or_default();
        screen.memory = Some(memory);
        screen.show();
    } else {
        screen.people = people::me().into_iter().collect();
        screen.is_broken = !pam::is_there();
        if let Some(me) = people::me() {
            screen.ways = Ways::read(&Ways::file());
            let (says, user) = (sender.clone(), me.user.clone());
            screen.read = Box::new(move |task, number| {
                let says = says.clone();
                let tell = move |read| drop(says.send(Input::Read(number, read)));
                readers::start(task, &user, Box::new(tell))
            });
            screen.look = Arc::new(move || Around::look(&me.user));
            screen.tell_ways();
            screen.look_around();
        }
        let to_us = sender.clone();
        screen.bus = Some(bus::start(move |event| drop(to_us.send(Input::Bus(event)))));
        let folder = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        screen.marker = folder.map(|f| f.join("byo-locked"));
        // This program has crashed while it was locked. The compositor shows nothing until there is a new lock.
        let was = screen
            .marker
            .as_ref()
            .and_then(|m| std::fs::read_to_string(m).ok());
        if was.is_some_and(|name| name == session_name()) {
            screen.lock();
        }
    }
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    loop {
        let wait = screen.tick(Instant::now());
        match inputs.recv_timeout(wait) {
            Ok(input) => {
                if !screen.input(input) {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}
