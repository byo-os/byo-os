//! Where the app runs: reads its buffers, and answers for the compositor, which is far away. None of this waits or writes, see
//! [`serve`](crate::serve) for that.
//!
//! Memory is read at once and released again, so an app never waits for the connection to get it back. How fast it draws depends on
//! the answers to `?frame` instead, see [`Side::tick`].

use std::collections::{BTreeMap, BTreeSet, HashMap};

use byo::{ByteStr, Command, MessageKind, Prop, ResponseKind};
use byo_kit::out::val;
use byo_kit::props::{get, has, number};
use byo_remote_frames::bytes::Broken;
use byo_remote_frames::feed::{Far, Out};
use byo_remote_frames::wire::ToFar;

use crate::reading::{Memory, Props, Shape};
use crate::{MOST_BUFFERS, Names, colors, without_props};

/// What a buffer can have
const PROPS: [&str; 15] = [
    "path",
    "shm",
    "modifier",
    "width",
    "height",
    "format",
    "stride",
    "offset",
    "frame",
    "damage",
    "color-matrix",
    "color-range",
    "color",
    "white-luminance",
    "max-luminance",
];

/// What `byo-wayland` says that only makes sense for the computer that it is on. It isn't allowed at the other end anyway.
const ONLY_HERE: [&str; 6] = [
    "environment",
    "window-bus",
    "x11-display",
    "reserve",
    "ime",
    "keyboard",
];

/// Whoever has asked for more frames than this doesn't wait for any.
const MOST_ASKS: usize = 1000;

/// So many frames can be answered here before the compositor has answered, however slow the connection is.
const MOST_EARLY: f64 = 32.0;

/// If the pictures can't be sent, an app still gets an answer after so many milliseconds, and isn't stuck.
const PATIENCE: u64 = 1_000;

/// An app that isn't ours has ended once none of its windows has been there for so many milliseconds. If there never was one,
/// it gets longer.
const ALONE: u64 = 5_000;
const FIRST: u64 = 180_000;

/// What to do
#[derive(Debug, Default)]
pub struct Reply {
    /// For the other computer
    pub on: Vec<Command>,
    /// For the app
    pub back: Vec<Command>,
    /// For the connection with the pictures
    pub out: Vec<Out>,
}

#[derive(Default)]
struct Buffer {
    props: Props,
    /// The feed, and which size and kind it is for
    feed: Option<(u32, usize, usize, bool)>,
    /// What the other side knows
    told: Option<Vec<Prop>>,
    /// Something couldn't be read, so more than the damage is missing.
    is_stale: bool,
}

/// `?frame` of the app
struct Ask {
    target: String,
    at: u64,
    /// We have answered it already.
    is_answered: bool,
    /// The compositor has.
    is_shown: bool,
}

pub struct Side {
    names: Names,
    far: Far,
    buffers: HashMap<String, Buffer>,
    asks: BTreeMap<u64, Ask>,
    /// When something was answered last
    answered: HashMap<String, u64>,
    /// Between two frames, in milliseconds
    refresh: f64,
    /// All that the app has drawn
    pixels: Vec<u8>,
    row: Vec<u8>,
    windows: Option<Windows>,
}

/// To know when an app that isn't ours has ended
struct Windows {
    ids: BTreeSet<String>,
    /// Since when there is none
    since: u64,
    had_one: bool,
}

/// The monotonic clock of this computer in microseconds, as in `.frame`
fn clock() -> u64 {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: It gets the right kind of data.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
    time.tv_sec as u64 * 1_000_000 + time.tv_nsec as u64 / 1000
}

fn response(kind: &str, seq: u64, props: Vec<Prop>) -> Command {
    Command::Response {
        kind: ResponseKind::Other(kind.into()),
        seq,
        props,
        body: None,
    }
}

impl Side {
    /// `is_wayland` is for `byo-wayland` with an app of its own.
    pub fn new(far: Far, is_wayland: bool, now: u64) -> Self {
        Self {
            names: Names::Local,
            far,
            buffers: HashMap::new(),
            asks: BTreeMap::new(),
            answered: HashMap::new(),
            refresh: 1000.0 / 60.0,
            pixels: Vec::new(),
            row: Vec::new(),
            windows: is_wayland.then(|| Windows {
                ids: BTreeSet::new(),
                since: now,
                had_one: false,
            }),
        }
    }

    /// For all that a whole session shows, and not only one app
    pub fn of_many(mut self) -> Self {
        self.names = Names::Whole;
        self
    }

    // -- From the app -----------------------------------------------------------------

    pub fn from_app(&mut self, commands: Vec<Command>, now: u64) -> Reply {
        let mut reply = Reply::default();
        let mut commands = commands.into_iter().peekable();
        while let Some(command) = commands.next() {
            // What is in it still needs something that it is in.
            let has_children = matches!(commands.peek(), Some(Command::Push { .. }));
            match command {
                Command::Upsert { kind, id, props } if &*kind == "buffer" => {
                    let on = self.change(&kind, &id, &props, true, now, &mut reply.back);
                    reply
                        .on
                        .extend(on.or_else(|| has_children.then(|| without_props(&kind, &id))));
                }
                Command::Patch { kind, id, props } if &*kind == "buffer" => {
                    let on = self.change(&kind, &id, &props, false, now, &mut reply.back);
                    reply
                        .on
                        .extend(on.or_else(|| has_children.then(|| without_props(&kind, &id))));
                }
                Command::Destroy { kind, id } if &*kind == "buffer" => {
                    let buffer = self.buffers.remove(self.names.of(&id));
                    let feed = buffer.as_ref().and_then(|b| b.feed);
                    if let Some((feed, ..)) = feed {
                        self.far.remove(feed);
                    }
                    if buffer.is_some_and(|b| b.told.is_some()) {
                        reply.on.push(Command::Destroy { kind, id });
                    }
                }
                Command::Upsert { ref kind, .. }
                | Command::Patch { ref kind, .. }
                | Command::Destroy { ref kind, .. }
                    if self.windows.is_some() && ONLY_HERE.contains(&&**kind) => {}
                Command::Request {
                    ref kind,
                    seq,
                    ref targets,
                    ..
                } => match kind.as_str() {
                    // So it only uses memory that can be read.
                    "buffer-formats" => {
                        let none = vec![val("formats", "")];
                        reply.back.push(response("buffer-formats", seq, none));
                    }
                    "frame" if !self.buffers.is_empty() => {
                        let target = targets.first().map_or("", |t| self.names.of(t));
                        self.ask(seq, target, now);
                        reply.on.push(command);
                    }
                    _ => reply.on.push(command),
                },
                command => {
                    self.count_windows(&command, now);
                    reply.on.push(command);
                }
            }
        }
        reply
    }

    fn ask(&mut self, seq: u64, target: &str, now: u64) {
        if self.asks.len() >= MOST_ASKS {
            self.asks.pop_first();
        }
        if self.answered.len() >= MOST_ASKS {
            self.answered.clear();
        }
        let ask = Ask {
            target: target.to_owned(),
            at: now,
            is_answered: false,
            is_shown: false,
        };
        self.asks.insert(seq, ask);
    }

    /// Something about a buffer is new. Returns what the other side has to know about it.
    fn change(
        &mut self,
        kind: &ByteStr,
        id: &ByteStr,
        props: &[Prop],
        is_new: bool,
        now: u64,
        back: &mut Vec<Command>,
    ) -> Option<Command> {
        let name = self.names.of(id);
        if !self.buffers.contains_key(name) && self.buffers.len() >= MOST_BUFFERS {
            return None;
        }
        let buffer = self.buffers.entry(name.to_owned()).or_default();
        if is_new {
            buffer.props.clear();
        } else {
            // It only counts for the picture that it came with.
            buffer.props.remove("damage");
        }
        for prop in props.iter().filter(|p| PROPS.contains(&p.key())) {
            match prop {
                Prop::Value { key, value } => {
                    buffer.props.insert(key.to_string(), value.to_string());
                }
                Prop::Boolean { .. } => {}
                Prop::Remove { key } | Prop::Refer { key, .. } => {
                    buffer.props.remove(&**key);
                }
            }
        }
        let has_memory = ["path", "shm"]
            .iter()
            .any(|p| buffer.props.contains_key(*p));
        let is_drawn = is_new || props.iter().any(|p| !crate::COLORS.contains(&p.key()));
        if has_memory && is_drawn {
            let result = self.read(name, now);
            let buffer = self.buffers.get_mut(name)?;
            let mut answer = Vec::new();
            answer.extend(buffer.props.get("frame").map(|f| val("frame", f.clone())));
            if let Err(e) = &result {
                buffer.is_stale = true;
                tracing::warn!("can't read what is in {name}: {e}");
                answer.push(val("error", e.clone()));
            }
            back.push(Command::Message {
                kind: MessageKind::Other("release".into()),
                target: id.clone(),
                props: answer,
                body: None,
            });
        }
        let buffer = self.buffers.get_mut(name)?;
        let (feed, ..) = buffer.feed?;
        let own: Vec<Prop> = {
            let props = buffer.props.iter();
            let props: Vec<Prop> = props.map(|(k, v)| val(k, v.clone())).collect();
            colors(&props)
        };
        let mut told = vec![val("feed", feed.to_string())];
        told.extend(own);
        if buffer.told.as_ref() == Some(&told) {
            return None;
        }
        buffer.told = Some(told.clone());
        Some(Command::Upsert {
            kind: kind.clone(),
            id: id.clone(),
            props: told,
        })
    }

    /// Copy what is new in the memory of a buffer.
    fn read(&mut self, name: &str, now: u64) -> Result<(), String> {
        let Some(buffer) = self.buffers.get_mut(name) else {
            return Ok(());
        };
        let shape = Shape::parse(&buffer.props)?;
        let memory = Memory::open(&buffer.props).map_err(|e| e.to_string())?;
        let wanted = (shape.width, shape.height, shape.has_alpha());
        let there = buffer
            .feed
            .filter(|(_, w, h, alpha)| (*w, *h, *alpha) == wanted);
        let feed = match there {
            Some((feed, ..)) => feed,
            None => {
                if let Some((old, ..)) = buffer.feed.take() {
                    self.far.remove(old);
                }
                let feed = self.far.add(wanted.0, wanted.1, wanted.2);
                let feed = feed.ok_or("there are too many pictures")?;
                self.far.set_video(feed, shape.is_video());
                buffer.feed = Some((feed, wanted.0, wanted.1, wanted.2));
                buffer.is_stale = true;
                feed
            }
        };
        let areas = match buffer.props.get("damage") {
            Some(damage) if !buffer.is_stale => shape.damage(damage),
            _ => vec![shape.all()],
        };
        let length = shape.width * shape.height * 4;
        if self.pixels.len() < length {
            self.pixels.resize(length, 0);
        }
        for area in &areas {
            let pixels = &mut self.pixels[..length];
            shape
                .read(&memory, *area, &mut self.row, pixels)
                .map_err(|e| e.to_string())?;
        }
        buffer.is_stale = false;
        let pixels = &self.pixels[..length];
        self.far.update(feed, pixels, shape.width * 4, &areas, now);
        Ok(())
    }

    fn count_windows(&mut self, command: &Command, now: u64) {
        let Some(windows) = &mut self.windows else {
            return;
        };
        match command {
            Command::Upsert { kind, id, .. } if &**kind == "app-window" => {
                if windows.ids.len() < MOST_ASKS {
                    windows.ids.insert(self.names.of(id).to_owned());
                }
                windows.had_one = true;
            }
            Command::Destroy { kind, id } if &**kind == "app-window" => {
                windows.ids.remove(self.names.of(id));
                windows.since = now;
            }
            _ => {}
        }
    }

    /// `byo-wayland` goes on when its app has ended, and there may be nobody who would end it.
    pub fn is_over(&self, now: u64) -> bool {
        self.windows.as_ref().is_some_and(|w| {
            let patience = if w.had_one { ALONE } else { FIRST };
            w.ids.is_empty() && w.since + patience < now
        })
    }

    // -- To the app -------------------------------------------------------------------

    /// What the other computer says to the app
    pub fn to_app(&mut self, commands: Vec<Command>) -> Vec<Command> {
        let mut out = Vec::with_capacity(commands.len());
        for command in commands {
            match command {
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "frame" => out.extend(self.shown(seq, props)),
                // We say that ourselves.
                Command::Message { kind, target, .. }
                    if kind.as_str() == "release"
                        && self.buffers.contains_key(self.names.of(&target)) => {}
                command => out.push(command),
            }
        }
        out
    }

    /// The compositor has answered `?frame`.
    fn shown(&mut self, seq: u64, mut props: Vec<Prop>) -> Option<Command> {
        if let Some(refresh) = number(&props, "refresh").filter(|r| *r > 0.0) {
            self.refresh = (refresh / 1000.0).clamp(1.0, 1000.0);
        }
        if get(&props, "time").is_some() {
            // The clock of the other computer means nothing here.
            props.retain(|p| p.key() != "time");
            props.push(val("time", clock().to_string()));
        }
        let Some(ask) = self.asks.get_mut(&seq) else {
            return Some(response("frame", seq, props));
        };
        let is_answered = ask.is_answered;
        if !is_answered && !has(&props, "error") {
            // It is answered once the picture before it is on its way.
            ask.is_shown = true;
            return None;
        }
        self.asks.remove(&seq);
        (!is_answered).then(|| response("frame", seq, props))
    }

    // -- The pictures -----------------------------------------------------------------

    /// Has to be called after everything else, and when [`Side::wait`] says so.
    ///
    /// Someone who draws asks with `?frame` when to draw next. If they had to wait for the compositor, there would only be one
    /// picture in the time that it takes there and back. So we say so ourselves once the picture before is on its way, for as many
    /// as can be on their way. If nobody sees the app, the compositor answers none of them, and it stops.
    pub fn tick(&mut self, now: u64) -> Reply {
        let mut reply = Reply::default();
        loop {
            let out = self.far.next(now);
            if out.is_empty() {
                break;
            }
            reply.out.extend(out);
        }
        let is_flushed = self.is_flushed();
        let mut early = self.asks.values().filter(|a| a.is_answered).count();
        let most = self.most_early();
        let mut done = Vec::new();
        for (seq, ask) in &mut self.asks {
            if ask.is_answered {
                continue;
            }
            let last = self.answered.get(&ask.target).copied().unwrap_or(0);
            let is_time = last as f64 + self.refresh * 0.9 <= now as f64;
            let is_stuck = ask.is_shown && ask.at + PATIENCE <= now;
            let may = ask.is_shown || early < most;
            if !(is_stuck || is_time && is_flushed && may) {
                continue;
            }
            ask.is_answered = true;
            if ask.is_shown {
                done.push(*seq);
            } else {
                early += 1;
            }
            self.answered.insert(ask.target.clone(), now);
            let refresh = (self.refresh * 1000.0).round() as u64;
            let props = vec![
                val("time", clock().to_string()),
                val("refresh", refresh.to_string()),
            ];
            reply.back.push(response("frame", *seq, props));
        }
        for seq in done {
            self.asks.remove(&seq);
        }
        reply
    }

    fn is_flushed(&self) -> bool {
        let mut feeds = self.buffers.values().filter_map(|b| b.feed);
        feeds.all(|(feed, ..)| self.far.is_flushed(feed))
    }

    /// As many as fit into the time there and back, and one more
    fn most_early(&self) -> usize {
        (self.far.delay() / self.refresh + 1.0)
            .ceil()
            .clamp(1.0, MOST_EARLY) as usize
    }

    /// How many milliseconds from now something happens by itself
    pub fn wait(&self, now: u64) -> Option<u64> {
        let far = self.far.wait(now);
        let is_waiting = |a: &Ask| !a.is_answered;
        let pause = match self.is_flushed() {
            true => (self.refresh / 2.0).ceil() as u64,
            false => 100,
        };
        let asks = self.asks.values().any(is_waiting).then_some(pause);
        let windows = self.windows.is_some().then_some(1000);
        far.into_iter().chain(asks).chain(windows).min()
    }

    // -- The connection with the pictures ---------------------------------------------

    pub fn connected(&mut self) {
        self.far.connected();
    }

    pub fn disconnected(&mut self) {
        self.far.disconnected();
    }

    /// After an error, the connection has to end.
    pub fn hear(&mut self, message: ToFar, now: u64) -> Result<(), Broken> {
        self.far.hear(message, now)
    }
}
