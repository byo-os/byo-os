//! From here to another device: a stream to it, and the hands of whoever controls it from here.

use std::time::Duration;

use byo::Prop;
use byo_kit::props::{get, has, number};
use byo_peers::Backoff;

use crate::codes;
use crate::messages::{About, Entry, Say, Why, encode};
use crate::outside::With;
use crate::pad::Holder;
use crate::peers::{Error, Info, Link, Service};
use crate::receiver::LONGEST_LONG;
use crate::sender::Sender;
use crate::wire::{Desk, LARGE, LONGEST_TEXT, PadEcho, mods};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Connecting,
    /// Someone is asked there.
    Asking,
    /// There is a connection, but nobody controls anything.
    Ready,
    /// It is controlled from here.
    On,
    /// It was, but nobody answers any more.
    Lost,
    Locked,
    /// It doesn't work, for this reason.
    Failed(&'static str),
}

impl State {
    pub fn word(&self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Asking => "asking",
            Self::Ready => "ready",
            Self::On => "on",
            Self::Lost => "lost",
            Self::Locked => "locked",
            Self::Failed(_) => "failed",
        }
    }
}

/// What the other side has said that isn't only about this
#[derive(Debug, PartialEq)]
pub enum Heard {
    Nothing,
    /// Whoever wanted to can begin now.
    Started,
    /// The pointer has come back there.
    Back(f64),
    /// It is over there, or didn't begin.
    Ended(Why),
    /// What the game there wants
    Game(String),
}

#[derive(Debug)]
pub struct Arm {
    pub device: String,
    /// Its number, whether it is there or not
    pub stream: u64,
    link: Option<Link>,
    pub about: Option<About>,
    pub info: Info,
    /// While something here controls it
    sender: Option<Sender>,
    /// If it is the controller of a game there instead
    holder: Option<Holder>,
    /// What we have asked to begin
    wanted: Option<(u32, bool)>,
    session: u32,
    long: u32,
    pub missed: u32,
    error: Option<&'static str>,
    is_asking: bool,
    backoff: Backoff,
    /// Since when there is a connection
    since: Option<u64>,
    again: Option<u64>,
}

impl Arm {
    pub fn new(device: &str, with: &mut With) -> Self {
        Self {
            device: device.to_owned(),
            stream: with.passes.ask(device, Service::Input, "input", with.page),
            link: None,
            about: None,
            info: Info::default(),
            sender: None,
            holder: None,
            wanted: None,
            session: 0,
            long: 0,
            missed: 0,
            error: None,
            is_asking: false,
            backoff: Backoff::new(),
            since: None,
            again: None,
        }
    }

    pub fn state(&self) -> State {
        let is_locked = self.about.as_ref().is_some_and(|a| a.locked);
        match (&self.error, &self.sender, &self.about) {
            (Some(error), ..) => State::Failed(error),
            _ if is_locked => State::Locked,
            (_, Some(sender), _) if sender.is_lost() => State::Lost,
            (_, Some(_), _) => State::On,
            (.., Some(_)) => State::Ready,
            _ if self.is_asking => State::Asking,
            _ => State::Connecting,
        }
    }

    pub fn is_on(&self) -> bool {
        self.sender.is_some()
    }

    pub fn is_lost(&self) -> bool {
        self.sender.as_ref().is_some_and(Sender::is_lost)
    }

    /// There and back, in milliseconds, as measured last
    pub fn rtt(&self) -> f64 {
        let measured = self.sender.as_ref().and_then(Sender::rtt);
        measured.unwrap_or(self.info.rtt)
    }

    fn say(&self, say: &Say) {
        if let Some(link) = &self.link {
            link.send(encode(say));
        }
    }

    // -- The stream -------------------------------------------------------------------------

    pub fn asking(&mut self) {
        self.is_asking = true;
    }

    pub fn open(&mut self, link: Link, about: About, now: u64) {
        self.link = Some(link);
        self.is_asking = false;
        self.since = Some(now);
        self.say(&Say::About(about));
    }

    /// This device is different now, such as another arrangement of screens.
    pub fn changed(&self, about: &About) {
        self.say(&Say::About(about.clone()));
    }

    pub fn gone(&mut self, error: Option<&Error>, now: u64) {
        self.link = None;
        self.about = None;
        self.sender = None;
        self.holder = None;
        self.wanted = None;
        self.is_asking = false;
        self.info = Info::default();
        let lasted = self.since.take().map_or(0, |s| now.saturating_sub(s));
        match error {
            Some(error) if !error.can_pass() => {
                self.error = Some(match error {
                    Error::Denied => "denied",
                    Error::Unanswered => "unanswered",
                    Error::Unknown => "unknown",
                    Error::NotAllowed => "not-allowed",
                    Error::Locked => "locked",
                    _ => "failed",
                });
            }
            _ => {
                let pause = self.backoff.ended(Duration::from_millis(lasted));
                self.again = Some(now + pause.as_millis() as u64);
            }
        }
    }

    /// The device is there again, so there is no need to wait.
    pub fn hurry(&mut self, now: u64) {
        if self.again.is_some() {
            self.backoff.reset();
            self.again = Some(now);
        }
    }

    /// Whether someone has to say that they want to try again
    pub fn has_failed(&self) -> bool {
        self.error.is_some()
    }

    // -- Controlling ---------------------------------------------------------------------------

    /// Ask the other device to be controlled from here. With `entry`, the pointer comes in over an edge there.
    pub fn start(&mut self, entry: Option<Entry>) {
        self.session = self.session.wrapping_add(1);
        self.wanted = Some((self.session, entry.is_some()));
        self.say(&Say::Start {
            session: self.session,
            entry,
        });
    }

    pub fn wants(&self) -> bool {
        self.wanted.is_some()
    }

    /// Let go of everything there. The stream stays.
    pub fn leave(&mut self, now: u64) {
        let is_on = self.sender.is_some() || self.wanted.is_some() || self.holder.is_some();
        if let Some(sender) = &mut self.sender {
            sender.release_all(now);
        }
        self.flush(now);
        if is_on {
            self.say(&Say::Leave {
                session: self.session,
            });
        }
        self.sender = None;
        self.holder = None;
        self.wanted = None;
    }

    pub fn said(&mut self, data: &[u8], now: u64) -> Heard {
        let ours = self.session;
        match Say::decode(data) {
            Some(Say::About(about)) => {
                self.about = Some(about);
                Heard::Nothing
            }
            Some(Say::Started { session }) => match self.wanted.take() {
                Some((wanted, is_watching)) if wanted == session => {
                    self.sender = Some(Sender::new(session, is_watching, now));
                    Heard::Started
                }
                other => {
                    self.wanted = other;
                    Heard::Nothing
                }
            },
            Some(Say::Ended { session, why }) if session == ours => {
                self.sender = None;
                self.wanted = None;
                Heard::Ended(why)
            }
            Some(Say::Game { wants }) => Heard::Game(wants),
            Some(Say::Back { session, along }) if session == ours => Heard::Back(along),
            Some(Say::Missed { session, count }) if session == ours => {
                self.missed = self.missed.saturating_add(count);
                Heard::Nothing
            }
            _ => Heard::Nothing,
        }
    }

    pub fn datagram(&mut self, data: &[u8], now: u64) {
        if let Some(sender) = &mut self.sender {
            sender.hear(data, now);
        }
        if let (Some(holder), Some(echo)) = (&mut self.holder, PadEcho::decode(data)) {
            holder.hear(self.session, echo);
        }
    }

    /// Be a controller there. That needs no permission of its own, and others can be one, too.
    pub fn be_pad(&mut self) {
        if self.holder.is_none() {
            self.session = self.session.wrapping_add(1);
            self.holder = Some(Holder::default());
        }
    }

    pub fn is_pad(&self) -> bool {
        self.holder.is_some()
    }

    pub fn is_pad_lost(&self, now: u64) -> bool {
        self.holder.as_ref().is_some_and(|h| h.is_lost(now))
    }

    /// Send whatever it is time for.
    pub fn flush(&mut self, now: u64) {
        let largest = self.info.largest.min(LARGE);
        if let (Some(sender), Some(link)) = (&mut self.sender, &self.link)
            && let Some(data) = sender.poll(now, largest)
        {
            link.send_datagram(data);
        }
        if let (Some(holder), Some(link)) = (&mut self.holder, &self.link)
            && let Some(data) = holder.poll(self.session, now)
        {
            link.send_datagram(data);
        }
    }

    pub fn next(&self) -> Option<u64> {
        let sender = self.sender.as_ref().and_then(Sender::next);
        let holder = self.link.as_ref().and(self.holder.as_ref());
        [sender, holder.map(Holder::next), self.again]
            .into_iter()
            .flatten()
            .min()
    }

    pub fn tick(&mut self, with: &mut With) {
        if self.again.is_some_and(|again| again <= with.now) {
            self.again = None;
            self.stream = (with.passes).ask(&self.device, Service::Input, "input", with.page);
        }
        self.flush(with.now);
    }

    // -- What someone does here ------------------------------------------------------------------

    /// Text of any length. Too much of it is for the clipboard.
    fn text(&mut self, text: &str, now: u64) -> bool {
        let Some(sender) = &mut self.sender else {
            return false;
        };
        if text.is_empty() || text.len() <= LONGEST_TEXT {
            return !text.is_empty() && sender.text(text, now);
        }
        if text.len() > LONGEST_LONG || sender.is_lost() {
            return false;
        }
        self.long = self.long.wrapping_add(1);
        let (session, number) = (self.session, self.long);
        if !sender.long(number, now) {
            return false;
        }
        self.say(&Say::Long {
            session,
            number,
            text: text.to_owned(),
        });
        true
    }

    /// A message to a `remote-control`. Returns whether it was done.
    pub fn act(&mut self, kind: &str, props: &[Prop], now: u64) -> bool {
        if kind == "type" {
            return self.text(get(props, "text").unwrap_or_default(), now);
        }
        if kind == "hold" {
            if let Some(holder) = &mut self.holder {
                holder.hold(get(props, "state").unwrap_or_default(), now);
            }
            return self.holder.is_some();
        }
        let Some(sender) = &mut self.sender else {
            return false;
        };
        let by = |name| number(props, name).unwrap_or(0.0);
        match kind {
            "move" => sender.move_by(by("dx"), by("dy")),
            "scroll" => {
                match get(props, "phase") {
                    Some("start") => sender.set_fingers(true),
                    Some("end") => sender.set_fingers(false),
                    _ => {}
                }
                sender.scroll_by(by("dx"), by("dy"));
            }
            "press" | "release" => {
                let names = ["left", "middle", "right", "back", "forward"];
                let name = get(props, "button").unwrap_or("left");
                let Some(button) = names.iter().position(|n| *n == name) else {
                    return false;
                };
                return match kind {
                    "press" => sender.press(button as u8, now),
                    _ => sender.release(button as u8, now),
                };
            }
            "down" => return key_down(sender, props, now),
            "up" => return sender.key_up(get(props, "code").unwrap_or_default(), now),
            "do" => {
                let desk = Desk::of(get(props, "what").unwrap_or_default());
                return desk.is_some_and(|desk| sender.desk(desk, now));
            }
            _ => return false,
        }
        true
    }

    /// An event of the view that has the keyboard and the mouse while the pointer is over there. Returns whether it was handled.
    pub fn event(&mut self, kind: &str, props: &[Prop], now: u64) -> bool {
        if kind == "textinput" {
            // An accent and its letter, or whatever an input method has made
            return self.text(get(props, "text").unwrap_or_default(), now);
        }
        // Someone touches the screen here, which has nothing to do with it.
        let is_mouse = get(props, "pointer-type").is_none_or(|t| t == "mouse");
        let Some(sender) = self.sender.as_mut().filter(|_| is_mouse) else {
            return false;
        };
        let by = |name| number(props, name).unwrap_or(0.0);
        let button = || get(props, "button").and_then(|b| b.parse().ok());
        match kind {
            "pointermove" => sender.move_by(by("movement-x"), by("movement-y")),
            "pointerdown" => drop(button().map(|b| sender.press(b, now))),
            "pointerup" => drop(button().map(|b| sender.release(b, now))),
            // Those at the side of a mouse are only that.
            "auxclick" => {
                if let Some(side @ 3..) = button() {
                    sender.press(side, now);
                    sender.release(side, now);
                }
            }
            "scroll" => {
                match get(props, "phase") {
                    Some("move") => sender.set_fingers(true),
                    Some(_) => sender.set_fingers(false),
                    None => {}
                }
                // This says how far the content moves, and we how far one looks.
                sender.scroll_by(-by("delta-x"), -by("delta-y"));
            }
            "keydown" => {
                // The accent waits here for its letter, as the layout of this keyboard counts.
                if get(props, "key") == Some("Dead") {
                    return false;
                }
                key_down(sender, props, now);
            }
            "keyup" => {
                sender.key_up(get(props, "code").unwrap_or_default(), now);
            }
            _ => return false,
        }
        true
    }
}

fn key_down(sender: &mut Sender, props: &[Prop], now: u64) -> bool {
    let code = get(props, "code").unwrap_or_default();
    // What they do to letters is done already, and the lights there are for the keyboard there.
    let is_lock = matches!(code, "CapsLock" | "NumLock" | "ScrollLock");
    if is_lock || has(props, "repeat") || codes::number(code).is_none() {
        return false;
    }
    let held = mods::NAMES.into_iter().filter(|(_, name)| has(props, name));
    let held = held.fold(0, |all, (bit, _)| all | bit);
    let of = |name| get(props, name).unwrap_or_default();
    sender.key_down(code, held, of("key"), of("text"), now)
}
