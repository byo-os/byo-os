//! What a `buffer` shows, for apps that run on another computer. Memory can't be shared with those, so its pixels are sent as
//! *feeds* of `byo-remote-frames`, in a connection of their own next to the one with the commands of the app.
//!
//! - [`far`] is where the app runs, and [`serve`] is the program around it there.
//! - [`near`] is where its windows are, and [`feeds`] runs it inside of `byo-remote-run`.
//!
//! See `FEEDS.md`.

pub mod far;
pub mod feeds;
pub mod near;
pub mod reading;
pub mod serve;

use byo::emitter::Emitter;
use byo::{Command, Prop};

/// What a buffer says about its colors that both sides need
const COLORS: [&str; 3] = ["color", "white-luminance", "max-luminance"];

/// Nobody has so many.
const MOST_BUFFERS: usize = 256;

/// How buffers are told apart
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Names {
    /// They are all from one app, which may say who it is in front of them, or not.
    Local,
    /// They are from several programs, and always have the names of those in front.
    Whole,
}

impl Names {
    fn of(self, id: &str) -> &str {
        match self {
            Self::Local => id.rsplit(':').next().unwrap_or(id),
            Self::Whole => id,
        }
    }
}

/// Commands as they are written
pub fn written(commands: &[Command]) -> Vec<u8> {
    let mut data = Vec::new();
    if !commands.is_empty() {
        let written = Emitter::new(&mut data).frame(|em| em.commands(commands));
        written.expect("there is memory");
    }
    data
}

/// Only those props that [`COLORS`] has
fn colors(props: &[Prop]) -> Vec<Prop> {
    let one = |name: &&str| {
        let value = byo_kit::props::get(props, name)?;
        (value.len() <= 40).then(|| Prop::val(*name, value))
    };
    COLORS.iter().filter_map(one).collect()
}

/// What there is without a `buffer`, but something was in it
fn without_props(kind: &byo::ByteStr, id: &byo::ByteStr) -> Command {
    Command::Patch {
        kind: kind.clone(),
        id: id.clone(),
        props: Vec::new(),
    }
}

#[cfg(test)]
mod tests;
