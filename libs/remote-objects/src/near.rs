//! Where someone looks: runs a compositor without a window, which draws the session into memory that a `buffer` can show.
//!
//! All that comes from the other side is hostile. The compositor never gets a path or the name of memory from there, and only what
//! it has drawn is ever seen of it.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write as _};
use std::path::PathBuf;
use std::process::{Child, Command as Program, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use byo::screens::Screens;
use byo::{ByteStr, Command, EventKind, Prop};
use byo_buffer_feeds::near::Side;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, number};
use byo_remote_frames::bytes::Broken;
use byo_remote_frames::codec::Codec;
use byo_remote_frames::feed::Near as Feeds;
use byo_remote_frames::ffmpeg::Ffmpeg;
use byo_remote_frames::messages::{Pointer, ToHost};

use crate::far::is_elsewhere;
use crate::files::{self, Arriving, MOST_FILE, Store};
use crate::hands::{Hands, pointer_of};
use crate::parts::{Part, Reader, written};
use crate::wire::{Hash, Packer, ToFar, ToNear, Unpacker};
use crate::{PLACES, files_of, without_places};

/// What the compositor is called in the session, and so what it calls itself
const NAME: &str = "compositor";

/// What it has in memory for someone there, such as a picture of the screen. More isn't sent.
const MOST_ANSWERED: u64 = 256 << 20;

pub enum News {
    /// There is something new to see, with the props of a `buffer`. Its memory stays as it is until [`Nested::released`].
    Shows(Vec<Prop>),
    Pointer(Pointer),
    /// The compositor has ended, or what the other side has said is wrong. It is the last one.
    Gone,
}

/// What to do
#[derive(Default)]
pub(crate) struct Reply {
    /// For the compositor
    pub on: Vec<Part>,
    pub far: Vec<ToFar>,
    pub news: Vec<News>,
}

impl Reply {
    fn say(&mut self, commands: Vec<Command>) {
        if !commands.is_empty() {
            self.on.push(Part::Commands(commands));
        }
    }
}

/// Everything without processes and threads
pub(crate) struct Near {
    /// The `virtual-screen` that is shown
    screen: String,
    side: Side,
    packer: Packer,
    unpacker: Unpacker,
    reader: Reader,
    store: Option<Store>,
    arriving: Arriving,
    /// Props that need a file which isn't here yet: the type, the ID and the name of each
    wanted: HashMap<Hash, Vec<(ByteStr, ByteStr, String)>>,
    screens: Screens,
    hands: Hands,
    /// Frames that are being read
    frames: VecDeque<u64>,
}

impl Near {
    pub fn new(
        screen: &str,
        codec: Box<dyn Codec>,
        can_decode: bool,
        store: Option<Store>,
    ) -> Self {
        Self {
            screen: screen.to_owned(),
            side: Side::new(Feeds::new(codec, can_decode)).of_many(),
            packer: Packer::default(),
            unpacker: Unpacker::default(),
            reader: Reader::default(),
            store,
            arriving: Arriving::default(),
            wanted: HashMap::new(),
            screens: Screens::default(),
            hands: Hands::new(0),
            frames: VecDeque::new(),
        }
    }

    fn start(&mut self) -> Reply {
        Reply {
            far: vec![ToFar::Feed(self.side.connected())],
            ..Reply::default()
        }
    }

    // -- From the session -------------------------------------------------------------

    pub fn hear(&mut self, message: ToNear, now: u64) -> Result<Reply, Broken> {
        let mut reply = Reply::default();
        match message {
            ToNear::Said(data) => {
                let data = self.unpacker.unpack(&data)?;
                for part in self.reader.read(&data) {
                    match part {
                        Part::Commands(mut commands) => {
                            commands.retain_mut(|c| self.command(c, &mut reply));
                            let batches = self.side.from_app(commands, now);
                            batches.into_iter().for_each(|b| reply.say(b));
                        }
                        Part::Graphics(payload) if is_elsewhere(&payload) => {}
                        part => reply.on.push(part),
                    }
                }
            }
            ToNear::Feed(message) => self.side.hear(message, now)?,
            ToNear::Part {
                hash,
                is_last,
                data,
            } => {
                if self.wanted.contains_key(&hash) {
                    let all = self.arriving.add(hash, is_last, &data, MOST_FILE);
                    if let Some(all) = all {
                        self.arrived(hash, &all, now, &mut reply);
                    }
                }
            }
        }
        Ok(reply)
    }

    /// Returns whether it is for the compositor.
    fn command(&mut self, command: &mut Command, reply: &mut Reply) -> bool {
        let (kind, id, props) = match command {
            Command::Upsert { kind, id, props } => {
                // Its props from before are gone.
                for wanted in self.wanted.values_mut() {
                    wanted.retain(|(_, i, _)| i != id);
                }
                if &**kind == "keyboard" && id.starts_with(self.owner()) {
                    self.hands.with(id);
                }
                (kind, id, props)
            }
            Command::Patch { kind, id, props } => (kind, id, props),
            Command::Event { props, .. }
            | Command::Ack { props, .. }
            | Command::Request { props, .. }
            | Command::Response { props, .. }
            | Command::Message { props, .. } => {
                without_places(props);
                return true;
            }
            Command::Destroy { id, .. } => {
                for wanted in self.wanted.values_mut() {
                    wanted.retain(|(_, i, _)| i != id);
                }
                return true;
            }
            _ => return true,
        };
        let files = files_of(kind);
        props.retain_mut(|prop| {
            let key = prop.key().to_owned();
            if !files.contains(&key.as_str()) {
                return !PLACES.contains(&key.as_str());
            }
            for wanted in self.wanted.values_mut() {
                wanted.retain(|(_, i, k)| i != id || *k != key);
            }
            let Prop::Value { value, .. } = prop else {
                return true;
            };
            let Some(hash) = files::parse(value) else {
                return false;
            };
            if let Some(path) = self.store.as_ref().and_then(|s| s.find(&hash)) {
                *value = path.to_string_lossy().into_owned().into();
                return true;
            }
            if self.wanted.get(&hash).is_none_or(Vec::is_empty) {
                reply.far.push(ToFar::Need(hash));
            }
            let all = self.wanted.entry(hash).or_default();
            all.push((kind.clone(), id.clone(), key));
            false
        });
        true
    }

    /// The program there that the screen belongs to, with a colon
    fn owner(&self) -> &str {
        let end = self.screen.find(':').map_or(0, |at| at + 1);
        &self.screen[..end]
    }

    fn arrived(&mut self, hash: Hash, data: &[u8], now: u64, reply: &mut Reply) {
        let wanted = self.wanted.remove(&hash).unwrap_or_default();
        let Some(store) = &self.store else {
            return;
        };
        match store.put(&hash, data) {
            Ok(path) => {
                let patch = |(kind, id, key): (ByteStr, ByteStr, String)| Command::Patch {
                    kind,
                    id,
                    props: vec![Prop::val(key, path.to_string_lossy().into_owned())],
                };
                // Those that it is about may still be held back.
                let commands = wanted.into_iter().map(patch).collect();
                let batches = self.side.from_app(commands, now);
                batches.into_iter().for_each(|b| reply.say(b));
            }
            Err(e) => tracing::error!("can't keep a file of the session: {e}"),
        }
    }

    // -- From the compositor ----------------------------------------------------------

    pub fn from_compositor(&mut self, parts: Vec<Part>, now: u64) -> Reply {
        let mut reply = Reply::default();
        let mut far = Vec::with_capacity(parts.len());
        for part in parts {
            let Part::Commands(commands) = part else {
                far.push(part);
                continue;
            };
            let mut rest = Vec::with_capacity(commands.len());
            for command in commands {
                rest.extend(self.says(command, now, &mut reply));
            }
            if !rest.is_empty() {
                far.push(Part::Commands(rest));
            }
        }
        if !far.is_empty() {
            let data = self.packer.pack(&written(&far));
            reply.far.push(ToFar::Said(data));
        }
        reply
    }

    /// Returns what the other side has to hear.
    fn says(&mut self, mut command: Command, now: u64, reply: &mut Reply) -> Option<Command> {
        if self.screens.apply(&command) {
            let of = |of: &String| *of == self.screen;
            let own = self.screens.iter();
            if let Some(own) = own.into_iter().find(|s| s.of.as_ref().is_some_and(of)) {
                self.hands.on(own);
            }
        }
        match &mut command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_own = **id == *self.screen;
                match kind.as_str() {
                    "frame" if is_own => {
                        self.frames.push_back(*seq);
                        let mut props = std::mem::take(props);
                        props.push(val("frame", seq.to_string()));
                        reply.news.push(News::Shows(props));
                        return None;
                    }
                    // These would be the pictures of a whole screen again, and nobody there can open them.
                    "frame" => {
                        reply.say(vec![is_done("frame", *seq)]);
                        return None;
                    }
                    "cursor" if is_own => {
                        reply.news.push(News::Pointer(pointer_of(props)));
                        reply.say(vec![is_done("cursor", *seq)]);
                        return None;
                    }
                    _ => {}
                }
                without_places(props);
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => {
                if kind.as_str() == "release" {
                    let batches = self.side.released(target, props, now);
                    batches.into_iter().for_each(|b| reply.say(b));
                    return None;
                }
                without_places(props);
            }
            Command::Response { props, .. } => {
                let path = get(props, "path").map(str::to_owned);
                without_places(props);
                if let Some(path) = path {
                    match byo::memory::read(&path, MOST_ANSWERED) {
                        Ok(data) => {
                            let hash = files::hash_of(&data);
                            let parts = files::parts(&data).map(|(is_last, data)| ToFar::Part {
                                hash,
                                is_last,
                                data,
                            });
                            reply.far.extend(parts);
                            props.push(val("path", files::value(&hash)));
                        }
                        Err(e) => {
                            tracing::error!("can't read an answer of the compositor: {e}");
                            props.push(val("error", "too-large"));
                        }
                    }
                }
            }
            Command::Upsert { props, .. }
            | Command::Patch { props, .. }
            | Command::Request { props, .. } => without_places(props),
            _ => {}
        }
        Some(command)
    }

    /// All frames up to that number were read, and the next one can be drawn.
    pub fn released(&mut self, props: &[Prop]) -> Reply {
        let mut reply = Reply::default();
        let last = number(props, "frame").map_or(u64::MAX, |f| f as u64);
        let mut acks = Vec::new();
        while let Some(seq) = self.frames.pop_front_if(|seq| *seq <= last) {
            acks.push(is_done("frame", seq));
        }
        reply.say(acks);
        reply
    }

    // -- What someone does ------------------------------------------------------------

    pub fn act(&mut self, message: &ToHost) -> Reply {
        let mut page = Page::new(());
        self.hands.act(message, &mut page);
        let mut reply = Reply::default();
        if !page.commands.is_empty() {
            reply.on = Reader::default().read(&framed(&page.commands));
        }
        reply
    }

    fn poll(&mut self, now: u64) -> Reply {
        let mut reply = Reply::default();
        let batches = self.side.poll(now);
        batches.into_iter().for_each(|b| reply.say(b));
        reply
            .far
            .extend(self.side.say().into_iter().map(ToFar::Feed));
        reply
    }
}

fn framed(commands: &[u8]) -> Vec<u8> {
    [&b"\x1b_B"[..], commands, b"\x1b\\"].concat()
}

fn is_done(kind: &str, seq: u64) -> Command {
    Command::Ack {
        kind: EventKind::from_wire(kind),
        seq,
        props: vec![val("handled", "true")],
    }
}

// -- The process -------------------------------------------------------------------------

enum Event {
    FromFar(ToNear),
    FromCompositor(Vec<Part>),
    Act(ToHost),
    Released(Vec<Prop>),
    /// Something may be decoded.
    Wake,
    Ended,
}

/// The compositor for a session. It ends when this is dropped.
pub struct Nested {
    events: Sender<Event>,
}

/// The program, if it is here
pub fn compositor() -> Option<PathBuf> {
    let own = std::env::current_exe().ok()?;
    let beside = own.parent()?.join("byo-compositor");
    match beside.is_file() {
        true => Some(beside),
        false => byo_kit::component::program("byo-compositor"),
    }
}

impl Nested {
    /// `screen` is the `virtual-screen` of the session that is shown. Neither of the others may wait.
    pub fn start(
        screen: &str,
        send: impl Fn(&ToFar) + Send + 'static,
        tell: impl Fn(News) + Send + 'static,
    ) -> io::Result<Self> {
        let program = compositor().ok_or(io::ErrorKind::NotFound)?;
        let mut child = Program::new(program)
            .arg("--headless")
            .env("BYO_CLIENT", NAME)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("the compositor has no stdin"));
        };
        let (events, received) = mpsc::channel();
        let (input, written) = mpsc::channel::<Vec<u8>>();
        thread::spawn(move || {
            for data in written {
                if stdin.write_all(&data).and_then(|()| stdin.flush()).is_err() {
                    return;
                }
            }
        });
        let reading = events.clone();
        thread::spawn(move || {
            let mut reader = Reader::default();
            let mut buffer = vec![0; 1 << 16];
            loop {
                match stdout.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        let parts = reader.read(&buffer[..count]);
                        if !parts.is_empty() && reading.send(Event::FromCompositor(parts)).is_err()
                        {
                            return;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = reading.send(Event::Ended);
        });
        let wake = Waker(events.clone());
        let store = Store::open(&byo_kit::folders::cache().join("byo-os/remote-files"));
        let store = store.inspect_err(|e| tracing::warn!("there is no folder for files: {e}"));
        let screen = screen.to_owned();
        thread::spawn(move || {
            let ffmpeg = Ffmpeg::new(move || drop(wake.0.send(Event::Wake)));
            let can_decode = ffmpeg.can_decode();
            let near = Near::new(&screen, Box::new(ffmpeg), can_decode, store.ok());
            let mut worker = Worker {
                near,
                child,
                input,
                send: Box::new(send),
                tell: Box::new(tell),
                began: Instant::now(),
            };
            let is_wrong = worker.run(&received);
            worker.end();
            if is_wrong {
                (worker.tell)(News::Gone);
            }
        });
        Ok(Self { events })
    }

    pub fn hear(&self, message: ToNear) {
        let _ = self.events.send(Event::FromFar(message));
    }

    /// Keys and pointers go there at once, without the way to the other computer and back.
    pub fn act(&self, message: &ToHost) {
        let _ = self.events.send(Event::Act(message.clone()));
    }

    /// `.release` of the `buffer`
    pub fn released(&self, props: &[Prop]) {
        let _ = self.events.send(Event::Released(props.to_vec()));
    }
}

impl Drop for Nested {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Ended);
    }
}

struct Waker(Sender<Event>);

struct Worker {
    near: Near,
    child: Child,
    input: Sender<Vec<u8>>,
    send: Box<dyn Fn(&ToFar) + Send>,
    tell: Box<dyn Fn(News) + Send>,
    began: Instant,
}

impl Worker {
    fn now(&self) -> u64 {
        // 0 means never in some places.
        self.began.elapsed().as_millis() as u64 + 1_000
    }

    /// Returns whether someone has to hear of the end.
    fn run(&mut self, events: &Receiver<Event>) -> bool {
        let reply = self.near.start();
        self.reply(reply);
        loop {
            let wait = self.near.side.wait(self.now());
            let wait = Duration::from_millis(wait.unwrap_or(60_000));
            let now = self.now();
            match events.recv_timeout(wait) {
                Ok(Event::FromFar(message)) => match self.near.hear(message, now) {
                    Ok(reply) => self.reply(reply),
                    Err(e) => {
                        tracing::error!("what the session says makes no sense: {e}");
                        return true;
                    }
                },
                Ok(Event::FromCompositor(parts)) => {
                    let reply = self.near.from_compositor(parts, now);
                    self.reply(reply);
                }
                Ok(Event::Act(message)) => {
                    let reply = self.near.act(&message);
                    self.reply(reply);
                }
                Ok(Event::Released(props)) => {
                    let reply = self.near.released(&props);
                    self.reply(reply);
                }
                Ok(Event::Wake) | Err(RecvTimeoutError::Timeout) => {}
                Ok(Event::Ended) => return true,
                Err(RecvTimeoutError::Disconnected) => return false,
            }
            let reply = self.near.poll(self.now());
            self.reply(reply);
        }
    }

    fn reply(&self, reply: Reply) {
        if !reply.on.is_empty() {
            let _ = self.input.send(written(&reply.on));
        }
        reply.far.iter().for_each(|m| (self.send)(m));
        reply.news.into_iter().for_each(|n| (self.tell)(n));
    }

    fn end(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
