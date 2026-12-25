//! What one can do to text, whichever way one asks for it.
//!
//! As in AppKit, keys don't edit text themselves. They are bound to verbs, which
//! others can send as messages, too: `.move field by=word to=backward extend`.

use byo::protocol::{MessageKind, Prop};

use crate::edit::{Editor, Step};
use crate::{flag, prop};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// Move the caret. With `extend`, the selection goes along.
    Move {
        by: Step,
        forwards: bool,
        extend: bool,
    },
    /// Delete the selection, or else as far as that.
    Delete {
        by: Step,
        forwards: bool,
    },
    /// Select the unit that the caret is in.
    Select(Step),
    Cut,
    Copy,
    Paste,
    Undo,
    Redo,
}

/// The names of all verbs, as messages.
pub const NAMES: [&str; 8] = [
    "move", "delete", "select", "cut", "copy", "paste", "undo", "redo",
];

impl Verb {
    /// The verb that a message stands for. `None` if there is none like it.
    pub fn from_message(kind: &MessageKind, props: &[Prop]) -> Option<Self> {
        let by = |default| match prop(props, "by") {
            None => Some(default),
            Some("character") => Some(Step::Character),
            Some("word") => Some(Step::Word),
            // There is only one line so far.
            Some("line" | "all") => Some(Step::All),
            Some(_) => None,
        };
        let forwards = |default| match prop(props, "to") {
            None => Some(default),
            Some("forward" | "right") => Some(true),
            Some("backward" | "left") => Some(false),
            Some(_) => None,
        };
        Some(match kind.as_str() {
            "move" => Self::Move {
                by: by(Step::Character)?,
                forwards: forwards(true)?,
                extend: flag(props, "extend"),
            },
            "delete" => Self::Delete {
                by: by(Step::Character)?,
                forwards: forwards(false)?,
            },
            "select" => Self::Select(by(Step::All)?),
            "cut" => Self::Cut,
            "copy" => Self::Copy,
            "paste" => Self::Paste,
            "undo" => Self::Undo,
            "redo" => Self::Redo,
            _ => return None,
        })
    }

    /// The verb that a key is bound to.
    pub fn from_key(props: &[Prop]) -> Option<Self> {
        let key = prop(props, "key")?;
        let extend = flag(props, "mod-shift");
        let (ctrl, alt) = (flag(props, "mod-ctrl"), flag(props, "mod-alt"));
        let meta = flag(props, "mod-meta");
        // On a Mac, Option goes by words and Command to the end. Elsewhere, Control
        // goes by words.
        let by = match (ctrl || alt, meta) {
            (_, true) => Step::All,
            (true, _) => Step::Word,
            _ => Step::Character,
        };
        let to = |by, forwards| Self::Move {
            by,
            forwards,
            extend,
        };
        Some(match key {
            "ArrowLeft" => to(by, false),
            "ArrowRight" => to(by, true),
            "Home" => to(Step::All, false),
            "End" => to(Step::All, true),
            "Backspace" => Self::Delete {
                by,
                forwards: false,
            },
            "Delete" => Self::Delete { by, forwards: true },
            _ if (ctrl || meta) && !alt => match (key.to_lowercase().as_str(), extend) {
                ("a", false) => Self::Select(Step::All),
                ("x", false) => Self::Cut,
                ("c", false) => Self::Copy,
                ("v", false) => Self::Paste,
                ("z", false) => Self::Undo,
                ("z", true) | ("y", false) => Self::Redo,
                _ => return None,
            },
            _ => return None,
        })
    }

    /// Do it. Returns what was copied. `secret` text can't be, and doesn't say where its words
    /// are.
    pub fn perform(
        self,
        editor: &mut Editor,
        seat: &str,
        clipboard: &str,
        secret: bool,
    ) -> Option<String> {
        let step = |by| match by {
            Step::Word if secret => Step::All,
            by => by,
        };
        let range = editor.seat(seat).range();
        match self {
            Self::Move {
                by,
                forwards,
                extend,
            } => editor.move_caret(seat, step(by), forwards, extend),
            Self::Delete { by, forwards } => editor.delete(seat, step(by), forwards),
            Self::Select(by) => match step(by) {
                Step::Word => {
                    let head = editor.seat(seat).head;
                    editor.select_word(seat, head);
                }
                Step::Character | Step::All => editor.select_all(seat),
            },
            Self::Cut | Self::Copy => {
                if range.is_empty() || secret {
                    return None;
                }
                let copied = editor.text()[range].to_owned();
                if self == Self::Cut {
                    editor.delete(seat, Step::Character, false);
                }
                return Some(copied);
            }
            Self::Paste => editor.insert(seat, clipboard, 0, 0),
            Self::Undo => editor.undo(seat),
            Self::Redo => editor.redo(seat),
        }
        None
    }
}
