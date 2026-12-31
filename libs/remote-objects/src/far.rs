//! Where the session is: makes of what its compositor would get what can go over the connection, and the other way around.

use std::collections::HashMap;

use byo::{Command, Prop};
use byo_buffer_feeds::far::Side;
use byo_kit::out::val;
use byo_kit::props::get;
use byo_remote_frames::bytes::Broken;
use byo_remote_frames::codec::Codec;
use byo_remote_frames::feed::{Far as Feeds, Out};

use crate::files::{self, Arriving, Offers, Shown};
use crate::parts::{Part, Reader, written};
use crate::wire::{Packer, ToFar, ToNear, Unpacker};
use crate::{PLACES, files_of, without_places};

/// What the compositor there has in memory for someone here, such as a picture of the screen. More is only an error.
const MOST_ANSWERED: u64 = 256 << 20;

/// What to do
#[derive(Default)]
pub struct Reply {
    pub near: Vec<ToNear>,
    /// What can wait for everything else
    pub later: Vec<ToNear>,
    /// For the orchestrator, as if the compositor had said it
    pub back: Vec<Part>,
}

pub struct Far {
    side: Side,
    packer: Packer,
    unpacker: Unpacker,
    reader: Reader,
    offers: Offers,
    arriving: Arriving,
    shown: Shown,
}

impl Far {
    /// For a new connection
    pub fn new(codec: Box<dyn Codec>, now: u64) -> Self {
        let mut side = Side::new(Feeds::new(codec), false, now).of_many();
        side.connected();
        Self {
            side,
            packer: Packer::default(),
            unpacker: Unpacker::default(),
            reader: Reader::default(),
            offers: Offers::default(),
            arriving: Arriving::default(),
            shown: Shown::default(),
        }
    }

    // -- To the compositor there ------------------------------------------------------

    pub fn from_orchestrator(&mut self, parts: Vec<Part>, now: u64) -> Reply {
        let mut reply = Reply::default();
        let mut on = Vec::with_capacity(parts.len());
        for part in parts {
            match part {
                Part::Commands(commands) => {
                    let mut said = self.side.from_app(commands, now);
                    said.on.iter_mut().for_each(|c| self.command(c));
                    if !said.on.is_empty() {
                        on.push(Part::Commands(said.on));
                    }
                    if !said.back.is_empty() {
                        reply.back.push(Part::Commands(said.back));
                    }
                    feeds(said.out, &mut reply.near);
                }
                // The orchestrator sends all of it if it hears that this can't be opened.
                Part::Graphics(payload) => match file_of(&payload) {
                    Some(id) => {
                        let answer = format!("i={id};EBADF:this is another computer");
                        reply.back.push(Part::Graphics(answer.into_bytes()));
                    }
                    None => on.push(Part::Graphics(payload)),
                },
                text => on.push(text),
            }
        }
        if !on.is_empty() {
            let data = self.packer.pack(&written(&on));
            reply.near.insert(0, ToNear::Said(data));
        }
        reply
    }

    fn command(&mut self, command: &mut Command) {
        let (kind, props) = match command {
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. } => {
                (kind.to_string(), props)
            }
            Command::Event { props, .. }
            | Command::Ack { props, .. }
            | Command::Request { props, .. }
            | Command::Response { props, .. }
            | Command::Message { props, .. } => return without_places(props),
            _ => return,
        };
        let files = files_of(&kind);
        props.retain_mut(|prop| {
            let is_file = files.contains(&prop.key());
            if !is_file && !PLACES.contains(&prop.key()) {
                return true;
            }
            let Prop::Value { value, .. } = prop else {
                return is_file;
            };
            let hash = is_file.then(|| self.offers.add(value)).flatten();
            hash.is_some_and(|hash| {
                *value = files::value(&hash).into();
                true
            })
        });
    }

    // -- From the compositor there ----------------------------------------------------

    /// After an error, the connection has to end.
    pub fn hear(&mut self, message: ToFar, now: u64) -> Result<Reply, Broken> {
        let mut reply = Reply::default();
        match message {
            ToFar::Said(data) => {
                let data = self.unpacker.unpack(&data)?;
                for part in self.reader.read(&data) {
                    let part = match part {
                        Part::Commands(commands) => {
                            let mut commands = self.side.to_app(commands);
                            commands.iter_mut().for_each(|c| self.answer(c));
                            Part::Commands(commands)
                        }
                        part => part,
                    };
                    reply.back.push(part);
                }
            }
            ToFar::Feed(message) => self.side.hear(message, now)?,
            ToFar::Part {
                hash,
                is_last,
                data,
            } => {
                let all = self.arriving.add(hash, is_last, &data, MOST_ANSWERED);
                if let Some(all) = all
                    && let Err(e) = self.shown.put(hash, &all)
                {
                    tracing::error!("there is no memory for what was asked for: {e}");
                }
            }
            ToFar::Need(hash) => {
                if let Some(data) = self.offers.read(&hash) {
                    let parts = files::parts(&data).map(|(is_last, data)| ToNear::Part {
                        hash,
                        is_last,
                        data,
                    });
                    reply.later.extend(parts);
                }
            }
        }
        Ok(reply)
    }

    /// What it has in memory is here by now.
    fn answer(&self, command: &mut Command) {
        let props = match command {
            Command::Response { props, .. } => props,
            Command::Upsert { props, .. }
            | Command::Patch { props, .. }
            | Command::Event { props, .. }
            | Command::Message { props, .. }
            | Command::Request { props, .. } => return without_places(props),
            _ => return,
        };
        let Some(path) = get(props, "path") else {
            return without_places(props);
        };
        let path = files::parse(path).and_then(|hash| self.shown.path(&hash));
        without_places(props);
        props.push(match path {
            Some(path) => val("path", path),
            None => val("error", "unhandled"),
        });
    }

    // -- The pictures -----------------------------------------------------------------

    /// Has to be called after everything else, and when [`Far::wait`] says so.
    pub fn tick(&mut self, now: u64) -> Reply {
        let said = self.side.tick(now);
        let mut reply = Reply::default();
        if !said.back.is_empty() {
            reply.back.push(Part::Commands(said.back));
        }
        feeds(said.out, &mut reply.near);
        reply
    }

    /// How many milliseconds from now something happens by itself
    pub fn wait(&self, now: u64) -> Option<u64> {
        self.side.wait(now)
    }
}

fn feeds(out: Vec<Out>, near: &mut Vec<ToNear>) {
    near.extend(out.into_iter().filter_map(|out| match out {
        Out::Send(message) => Some(ToNear::Feed(message)),
        // There is only one stream, and what is on its way there can't be called back.
        Out::Reset(_) => None,
    }));
}

/// The keys before the data of Kitty graphics
fn keys(payload: &[u8]) -> HashMap<&[u8], &[u8]> {
    let end = payload.iter().position(|b| *b == b';');
    let control = &payload[..end.unwrap_or(payload.len())];
    let keys = control.split(|b| *b == b',').filter_map(|pair| {
        let at = pair.iter().position(|b| *b == b'=')?;
        Some((&pair[..at], &pair[at + 1..]))
    });
    keys.collect()
}

/// Whether the data is in a file or in memory. All that isn't known counts as that.
pub(crate) fn is_elsewhere(payload: &[u8]) -> bool {
    keys(payload).get(&b"t"[..]).is_some_and(|t| *t != b"d")
}

/// The ID of an image whose data is somewhere on this computer
fn file_of(payload: &[u8]) -> Option<String> {
    let id = keys(payload).get(&b"i"[..]).copied().unwrap_or(b"0");
    is_elsewhere(payload).then(|| String::from_utf8_lossy(id).into_owned())
}
