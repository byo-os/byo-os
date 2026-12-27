//! Pulling at the top of what scrolls to have it look for something new. See “Pull to refresh” in
//! `CONTROLS.md`.
//!
//! The compositor already lets fingers pull further than the start, and says how far that is. So this only
//! shows a sign there, and keeps some space for it as long as the app is busy.

use std::collections::HashMap;
use std::io;

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::state::ControlState;

/// How far one has to pull, in pixels
const FAR: f64 = 72.0;

/// How long an app has to say that it is busy, in milliseconds. If it doesn't, it is done already.
pub const WAITS: u32 = 1000;

/// Given to a scroll-view after someone has pulled, until the app says something
pub const ASKED: &str = "asked";

/// How many lines the sign has
pub const LINES: usize = 8;

/// How the sign turns while the app is busy: once a second, and for longer than anyone waits
const TURNS: &str = "600turn";
const TURN: &str = "rotate 600s linear";

/// Whether people can pull at it
pub fn can(props: &HashMap<String, String>) -> bool {
    props.get("refreshes").is_some_and(|v| v != "false")
}

pub fn is_busy(props: &HashMap<String, String>) -> bool {
    props.contains_key(ASKED) || props.get("refreshing").is_some_and(|v| v != "false")
}

/// What the space above the content looks like
pub fn space(state: &ControlState) -> [Prop; 2] {
    let height = if is_busy(&state.props) { "48" } else { "0" };
    [
        Prop::val("height", height),
        Prop::val("transition", "height 250ms ease-out"),
    ]
}

/// What the sign in it looks like after someone has pulled so far
pub fn sign(state: &ControlState, pulled: f64) -> [Prop; 3] {
    let part = (pulled / FAR).clamp(0.0, 1.0);
    let is_busy = is_busy(&state.props);
    let shown = if is_busy { 1.0 } else { part };
    let look = format!(
        "relative w-5 h-5 shrink-0 opacity-{}",
        (shown * 100.0).round()
    );
    // It turns as far as someone pulls, and by itself after that.
    let turn = match is_busy {
        true => TURNS.to_owned(),
        false => format!("{}", (part * 180.0).round()),
    };
    [
        Prop::val("class", look),
        Prop::val("rotate", turn),
        match is_busy {
            true => Prop::val("transition", TURN),
            false => Prop::remove("transition"),
        },
    ]
}

/// The class of a line, and that of the part of it that one sees
pub fn line(i: usize) -> (String, String) {
    let turn = i * 360 / LINES;
    let faint = 30 + 70 * i / (LINES - 1);
    (
        format!("absolute left-[9px] top-0 w-[2px] h-5 rotate-[{turn}]"),
        format!("w-full h-[6px] rounded-full bg-fg-muted opacity-{faint}"),
    )
}

/// Show how far someone has pulled, or that the app is busy.
pub fn patch<W: io::Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
    pulled: f64,
) -> io::Result<()> {
    if !can(&state.props) {
        return Ok(());
    }
    let id = &state.id_prefix;
    em.patch("view", &format!("{id}-pull"), &space(state))?;
    em.patch("view", &format!("{id}-pull-sign"), &sign(state, pulled))
}

/// How far fingers have pulled each scroll-view
#[derive(Default)]
pub struct Pulls(HashMap<String, f64>);

/// What comes of it
#[derive(Debug, PartialEq)]
pub enum Pull {
    /// Show that it is pulled so far.
    To(f64),
    /// The app should look for something new.
    Refresh,
}

impl Pulls {
    /// Something was scrolled by fingers, and is so far beyond its start now.
    pub fn moved(&mut self, view: &str, phase: &str, beyond: f64) -> Option<Pull> {
        let beyond = beyond.max(0.0);
        match phase {
            "move" => {
                let old = match beyond > 0.0 {
                    true => self.0.insert(view.to_owned(), beyond),
                    false => self.0.remove(view),
                };
                (old.unwrap_or(0.0) != beyond).then_some(Pull::To(beyond))
            }
            "end" => {
                let pulled = self.0.remove(view)?;
                Some(match pulled >= FAR {
                    true => Pull::Refresh,
                    false => Pull::To(0.0),
                })
            }
            _ => None,
        }
    }

    pub fn forget(&mut self, view: &str) {
        self.0.remove(view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn far_enough() {
        let mut pulls = Pulls::default();
        assert_eq!(pulls.moved("v", "move", 0.0), None);
        assert_eq!(pulls.moved("v", "move", 30.0), Some(Pull::To(30.0)));
        assert_eq!(pulls.moved("v", "end", 30.0), Some(Pull::To(0.0)));
        pulls.moved("v", "move", 80.0);
        // Back again
        pulls.moved("v", "move", 20.0);
        assert_eq!(pulls.moved("v", "end", 0.0), Some(Pull::To(0.0)));
        pulls.moved("v", "move", 80.0);
        assert_eq!(pulls.moved("v", "end", 80.0), Some(Pull::Refresh));
        assert_eq!(pulls.moved("v", "end", 80.0), None);
        // It springs back by itself.
        assert_eq!(pulls.moved("v", "", 80.0), None);
    }
}
