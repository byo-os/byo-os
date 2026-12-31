//! Where the windows are: makes a `buffer` with memory of this computer for each one that an app of another computer has. None of
//! this waits or writes, see [`feeds`](crate::feeds) for that.
//!
//! All that comes from the other side is hostile. Nothing that it says about a `buffer` is passed on, except for what its colors
//! mean.

use std::collections::{HashMap, VecDeque};

use byo::{ByteStr, Command, Prop};
use byo_kit::props::number;
use byo_remote_frames::Area;
use byo_remote_frames::bytes::Broken;
use byo_remote_frames::feed::{Near, News};
use byo_remote_frames::memory::Frames;
use byo_remote_frames::wire::{ToFar, ToNear};

use crate::{MOST_BUFFERS, Names, colors, without_props};

/// How long commands wait for the first picture of something new, in milliseconds. So a window has its new size together with
/// what is in it, unless the connection is slow.
const HOLD: u64 = 200;
/// If there is no connection for pictures yet
const FIRST_HOLD: u64 = 1_000;

/// Memory that isn't shown any more stays for so long, if nobody says that it isn't needed. The compositor may only be about
/// to open it.
const KEEP: u64 = 2_000;
const MOST_KEPT: usize = 8;

struct Buffer {
    kind: ByteStr,
    id: ByteStr,
    feed: u32,
    colors: Vec<Prop>,
    /// What the compositor has
    frames: Option<Frames>,
    /// The last number of all frames that this buffer ever had
    last: u64,
    /// `frames` shows another feed, or none.
    is_new: bool,
}

/// Commands that wait for these feeds
struct Held {
    until: u64,
    /// The buffers in there, and which feed each has
    feeds: Vec<(String, u32)>,
    commands: Vec<Command>,
}

struct Old {
    name: String,
    last: u64,
    until: u64,
    _frames: Frames,
}

pub struct Side {
    names: Names,
    near: Near,
    is_connected: bool,
    buffers: HashMap<String, Buffer>,
    /// The newest feed that the app has said for each buffer, also in commands that are held
    wanted: HashMap<String, u32>,
    held: VecDeque<Held>,
    old: VecDeque<Old>,
}

/// Batches for the orchestrator
pub type Batches = Vec<Vec<Command>>;

fn feed_of(props: &[Prop]) -> Option<u32> {
    let feed = number(props, "feed")?;
    (feed >= 0.0 && feed <= f64::from(u32::MAX)).then_some(feed as u32)
}

impl Side {
    pub fn new(near: Near) -> Self {
        Self {
            names: Names::Local,
            near,
            is_connected: false,
            buffers: HashMap::new(),
            wanted: HashMap::new(),
            held: VecDeque::new(),
            old: VecDeque::new(),
        }
    }

    /// For all that a whole session shows, and not only one app
    pub fn of_many(mut self) -> Self {
        self.names = Names::Whole;
        self
    }

    // -- Commands -----------------------------------------------------------------------

    /// What the app has written. Returns what to say to the orchestrator, which can also be something from before.
    pub fn from_app(&mut self, commands: Vec<Command>, now: u64) -> Batches {
        let is_answer = |c: &Command| matches!(c, Command::Ack { .. } | Command::Response { .. });
        if commands.iter().all(is_answer) {
            // Someone waits for these, and they have nothing to do with pictures.
            return vec![commands];
        }
        let mut feeds = Vec::new();
        for command in &commands {
            match command {
                Command::Upsert { kind, id, props } if &**kind == "buffer" => {
                    let name = self.names.of(id).to_owned();
                    let is_possible =
                        self.wanted.len() < MOST_BUFFERS || self.wanted.contains_key(&name);
                    if let Some(feed) = feed_of(props).filter(|_| is_possible) {
                        self.wanted.insert(name.clone(), feed);
                        feeds.push((name, feed));
                    }
                }
                Command::Destroy { kind, id } if &**kind == "buffer" => {
                    self.wanted.remove(self.names.of(id));
                }
                _ => {}
            }
        }
        let hold = match self.is_connected {
            true => HOLD,
            false => FIRST_HOLD,
        };
        self.held.push_back(Held {
            until: now + hold,
            feeds,
            commands,
        });
        self.flush(now)
    }

    /// All that doesn't have to wait any more
    fn flush(&mut self, now: u64) -> Batches {
        let mut all = Vec::new();
        while let Some(held) = self.held.front() {
            // If there is a newer one already, that picture never comes.
            let is_missing = |(name, feed): &(String, u32)| {
                self.wanted.get(name) == Some(feed) && !self.near.is_whole(*feed)
            };
            if held.until > now && held.feeds.iter().any(is_missing) {
                break;
            }
            let Some(held) = self.held.pop_front() else {
                break;
            };
            let commands = self.replace(held.commands, now);
            if !commands.is_empty() {
                all.push(commands);
            }
        }
        all
    }

    /// Have our own buffers instead of those of the app.
    fn replace(&mut self, commands: Vec<Command>, now: u64) -> Vec<Command> {
        let mut out = Vec::with_capacity(commands.len());
        let mut commands = commands.into_iter().peekable();
        while let Some(command) = commands.next() {
            let has_children = matches!(commands.peek(), Some(Command::Push { .. }));
            match command {
                Command::Upsert { kind, id, props } if &*kind == "buffer" => {
                    let own = self.change(&kind, &id, &props, now);
                    out.extend(own.or_else(|| has_children.then(|| without_props(&kind, &id))));
                }
                Command::Patch { kind, id, .. } if &*kind == "buffer" => {
                    out.extend(has_children.then(|| without_props(&kind, &id)));
                }
                Command::Destroy { kind, id } if &*kind == "buffer" => {
                    let name = self.names.of(&id);
                    if let Some(buffer) = self.buffers.remove(name)
                        && let Some(frames) = buffer.frames
                    {
                        self.keep(name.to_owned(), frames, now);
                        out.push(Command::Destroy { kind, id });
                    }
                }
                command => out.push(command),
            }
        }
        out
    }

    fn change(
        &mut self,
        kind: &ByteStr,
        id: &ByteStr,
        props: &[Prop],
        now: u64,
    ) -> Option<Command> {
        let feed = feed_of(props)?;
        let name = self.names.of(id);
        if !self.buffers.contains_key(name) && self.buffers.len() >= MOST_BUFFERS {
            return None;
        }
        // Frames of one that was there before may still be released.
        let old = self.old.iter().filter(|o| o.name == name);
        let last = old.map(|o| o.last).max().unwrap_or(0);
        let buffer = self
            .buffers
            .entry(name.to_owned())
            .or_insert_with(|| Buffer {
                kind: kind.clone(),
                id: id.clone(),
                feed,
                colors: Vec::new(),
                frames: None,
                last,
                is_new: true,
            });
        let old = std::mem::replace(&mut buffer.colors, colors(props));
        if buffer.feed != feed {
            buffer.feed = feed;
            buffer.is_new = true;
        }
        if !buffer.is_new {
            // Only the colors are others.
            let is_gone = |p: &&Prop| !buffer.colors.iter().any(|c| c.key() == p.key());
            let gone = old.iter().filter(is_gone);
            let gone: Vec<Prop> = gone.map(|p| Prop::remove(p.key().to_owned())).collect();
            return Some(Command::Patch {
                kind: kind.clone(),
                id: id.clone(),
                props: buffer.colors.iter().cloned().chain(gone).collect(),
            });
        }
        self.show(name, &[], now)
    }

    /// Memory that the compositor may still read
    fn keep(&mut self, name: String, frames: Frames, now: u64) {
        self.old.push_back(Old {
            name,
            last: frames.last(),
            until: now + KEEP,
            _frames: frames,
        });
        if self.old.len() > MOST_KEPT {
            self.old.pop_front();
        }
    }

    /// Something in the picture of a buffer is new. `None` if it can't be shown right now. Then it is later.
    fn show(&mut self, name: &str, areas: &[Area], now: u64) -> Option<Command> {
        let buffer = self.buffers.get_mut(name)?;
        let (feed, is_new) = (buffer.feed, buffer.is_new);
        if is_new && !self.near.is_whole(feed) {
            return None;
        }
        let (pixels, width, height) = self.near.picture(feed)?;
        let mut before = None;
        if is_new {
            let frames = Frames::new(width, height);
            let mut frames = frames
                .inspect_err(|e| tracing::error!("there is no memory for a picture: {e}"))
                .ok()?;
            frames.set_alpha(self.near.has_alpha(feed));
            frames.start_after(buffer.last);
            before = buffer.frames.replace(frames);
            buffer.is_new = false;
        }
        let frames = buffer.frames.as_mut()?;
        let shown = frames.show(pixels, areas);
        buffer.last = frames.last();
        let (kind, id) = (buffer.kind.clone(), buffer.id.clone());
        let command = shown.map(|mut props| match is_new {
            true => {
                props.extend(buffer.colors.iter().cloned());
                Command::Upsert { kind, id, props }
            }
            false => Command::Patch { kind, id, props },
        });
        if let Some(before) = before {
            self.keep(name.to_owned(), before, now);
        }
        command
    }

    /// `.release` from the compositor
    pub fn released(&mut self, target: &str, props: &[Prop], now: u64) -> Batches {
        let name = self.names.of(target);
        let frame = number(props, "frame").map_or(u64::MAX, |f| f as u64);
        self.old.retain(|o| o.name != name || o.last > frame);
        let buffer = self.buffers.get_mut(name);
        let frames = buffer.and_then(|b| b.frames.as_mut());
        let has_more = frames.is_some_and(|f| f.released(props));
        let command = has_more.then(|| self.show(name, &[], now)).flatten();
        command.into_iter().map(|c| vec![c]).collect()
    }

    // -- Pictures -------------------------------------------------------------------------

    /// What has changed since the last time. It has to be called after [`Side::hear`], and when [`Side::wait`] says so.
    pub fn poll(&mut self, now: u64) -> Batches {
        self.old.retain(|o| o.until > now);
        let mut changed: Vec<(u32, Vec<Area>)> = Vec::new();
        for news in self.near.poll(now) {
            match news {
                News::New(feed) => {
                    let same = self.buffers.values_mut().filter(|b| b.feed == feed);
                    same.for_each(|b| b.is_new = true);
                }
                News::Changed { feed, areas } => match changed.iter_mut().find(|c| c.0 == feed) {
                    Some((_, all)) => all.extend(areas),
                    None => changed.push((feed, areas)),
                },
                // The app says what becomes of the buffer.
                News::Gone(_) => {}
            }
        }
        let mut commands = Vec::new();
        for (feed, areas) in changed {
            let same = self.buffers.iter().filter(|(_, b)| b.feed == feed);
            let names: Vec<String> = same.map(|(name, _)| name.clone()).collect();
            for name in names {
                commands.extend(self.show(&name, &areas, now));
            }
        }
        let mut all: Batches = (!commands.is_empty())
            .then_some(commands)
            .into_iter()
            .collect();
        all.extend(self.flush(now));
        all
    }

    /// How many milliseconds from now to call [`Side::poll`], even if nothing comes until then
    pub fn wait(&self, now: u64) -> Option<u64> {
        // Its decoder also wakes us up.
        let video = self.near.has_video().then_some(50);
        let held = self.held.front().map(|h| h.until.saturating_sub(now));
        let old = self.old.front().map(|o| o.until.saturating_sub(now));
        video.into_iter().chain(held).chain(old).min()
    }

    // -- The connection with the pictures ---------------------------------------------------

    /// The first message for a new one
    pub fn connected(&mut self) -> ToFar {
        self.is_connected = true;
        self.near.connected()
    }

    pub fn disconnected(&mut self) {
        self.is_connected = false;
    }

    /// After an error, the connection has to end.
    pub fn hear(&mut self, message: ToNear, now: u64) -> Result<(), Broken> {
        self.near.hear(message, now)
    }

    /// What to tell the other side
    pub fn say(&mut self) -> Vec<ToFar> {
        self.near.say()
    }
}
