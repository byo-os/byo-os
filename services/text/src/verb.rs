//! What one can do to text, whichever way one asks for it.
//!
//! As in AppKit, keys don't edit text themselves. They are bound to verbs, which
//! others can send as messages, too: `.move field by=word to=backward extend`.

use byo::protocol::{MessageKind, Prop};

use crate::edit::{Editor, Step};
use crate::rich::{BOLD, Block, CODE, ITALIC, STRIKE, STYLES, UNDERLINE};
use crate::{flag, prop};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Upper,
    Lower,
    /// The first letter of each word is large.
    Title,
}

/// At which side one begins to read a paragraph
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    /// Both, and the paragraph as a whole begins at the right or not.
    Mixed {
        is_right: bool,
    },
}

/// Letters that are read from the right, such as Hebrew, Arabic, Syriac and N’Ko
pub fn is_from_right(c: char) -> bool {
    matches!(c as u32,
        0x0590..=0x08ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x1_0800..=0x1_0fff | 0x1_e800..=0x1_efff
        | 0x200f | 0x202b | 0x202e | 0x2067)
}

impl Side {
    pub fn of(text: &str) -> Self {
        let mut letters = text
            .chars()
            .filter(|c| c.is_alphabetic() || is_from_right(*c));
        let Some(first) = letters.next() else {
            return Self::Left;
        };
        let is_right = is_from_right(first);
        if !is_right && !letters.any(is_from_right) {
            return Self::Left;
        }
        // Numbers are read from the left, also in Arabic.
        let is_from_left = |c: char| c.is_alphanumeric() && !is_from_right(c) || c.is_numeric();
        match is_right && !text.contains(is_from_left) {
            true => Self::Right,
            false => Self::Mixed { is_right },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// Move the caret. With `extend`, the selection goes along.
    Move {
        by: Step,
        forwards: bool,
        extend: bool,
    },
    /// The same, to where that is for the eye, whichever way the text goes there. Before it is done, it becomes a
    /// [`Verb::Move`] with [`Verb::seen`], unless only the compositor knows where that is.
    Side {
        by: Step,
        is_right: bool,
        extend: bool,
    },
    /// Delete the selection, or else as far as that.
    Delete {
        by: Step,
        forwards: bool,
    },
    /// The same, but it can be yanked. This isn't the clipboard.
    Kill {
        by: Step,
        forwards: bool,
    },
    /// Insert what was killed last.
    Yank,
    /// Replace what was just yanked with what was killed before that.
    YankOther,
    /// Select the unit that the caret is in.
    Select(Step),
    /// Nothing is selected any more.
    Deselect,
    /// Select from one character to another, which are counted from 0.
    Range(usize, usize),
    Insert(&'static str),
    /// A line break after the caret
    Open,
    /// Exchange what is before the caret with what is after it.
    Transpose(Step),
    /// Of what is selected, or else up to the end of the word
    Case(Case),
    /// Whether moving selects from now on
    Mark(bool),
    Cut,
    Copy,
    Paste,
    /// Without how it looked
    PastePlain,
    /// Turn styles on or off.
    Style(u8),
    /// Turn paragraphs into something, or back.
    Kind(Block),
    Undo,
    Redo,
}

/// The names of all verbs, as messages.
pub const NAMES: [&str; 17] = [
    "move",
    "delete",
    "kill",
    "yank",
    "select",
    "newline",
    "open",
    "transpose",
    "case",
    "cut",
    "copy",
    "paste",
    "undo",
    "redo",
    "format",
    "replace",
    "mark",
];

/// What the standard Edit menu calls those that are in it
pub const STANDARD: [(&str, Verb); 8] = [
    ("undo", Verb::Undo),
    ("redo", Verb::Redo),
    ("cut", Verb::Cut),
    ("copy", Verb::Copy),
    ("paste", Verb::Paste),
    ("paste-plain", Verb::PastePlain),
    (
        "delete",
        Verb::Delete {
            by: Step::Character,
            forwards: true,
        },
    ),
    ("select-all", Verb::Select(Step::All)),
];

/// The names of steps
const STEPS: [(&str, Step); 8] = [
    ("character", Step::Character),
    ("word", Step::Word),
    ("line", Step::Line),
    ("row", Step::Row),
    ("page", Step::Page),
    ("paragraph", Step::Paragraph),
    ("block", Step::Block),
    ("all", Step::All),
];

/// What someone is used to, besides whether it is a Mac
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Habit {
    #[default]
    Standard,
    Emacs,
    Vim,
}

/// The keys that people have chosen
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Keys {
    pub is_mac: bool,
    pub habit: Habit,
}

impl Keys {
    /// From the props of the `key-bindings` object
    pub fn from_props(props: &[Prop]) -> Self {
        Self {
            is_mac: prop(props, "style") == Some("mac"),
            habit: match prop(props, "text-editing") {
                Some("emacs") => Habit::Emacs,
                Some("vim") => Habit::Vim,
                _ => Habit::Standard,
            },
        }
    }
}

const fn go(by: Step, forwards: bool) -> Verb {
    Verb::Move {
        by,
        forwards,
        extend: false,
    }
}

impl Verb {
    /// The verb that a message stands for. `None` if there is none like it.
    pub fn from_message(kind: &MessageKind, props: &[Prop]) -> Option<Self> {
        let by = |default| match prop(props, "by") {
            None => Some(default),
            Some(name) => STEPS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s),
        };
        let forwards = |default| match prop(props, "to") {
            None => Some(default),
            Some("forward" | "right" | "down") => Some(true),
            Some("backward" | "left" | "up") => Some(false),
            Some(_) => None,
        };
        let side = match prop(props, "to") {
            Some("left") => Some(false),
            Some("right") => Some(true),
            _ => None,
        };
        Some(match kind.as_str() {
            "move" if side.is_some() => Self::Side {
                by: by(Step::Character)?,
                is_right: side?,
                extend: flag(props, "extend"),
            },
            "move" => Self::Move {
                by: by(Step::Character)?,
                forwards: forwards(true)?,
                extend: flag(props, "extend"),
            },
            "delete" => Self::Delete {
                by: by(Step::Character)?,
                forwards: forwards(false)?,
            },
            "kill" => Self::Kill {
                by: by(Step::Paragraph)?,
                forwards: forwards(true)?,
            },
            "yank" if flag(props, "other") => Self::YankOther,
            "yank" => Self::Yank,
            "select" if prop(props, "from").is_some() => {
                let from = prop(props, "from")?.parse().ok()?;
                let to = prop(props, "to").map_or(Some(from), |t| t.parse().ok())?;
                Self::Range(from, to)
            }
            "select" => Self::Select(by(Step::All)?),
            "newline" => Self::Insert("\n"),
            "open" => Self::Open,
            "transpose" => Self::Transpose(by(Step::Character)?),
            "case" => Self::Case(match prop(props, "to")? {
                "upper" => Case::Upper,
                "lower" => Case::Lower,
                "title" => Case::Title,
                _ => return None,
            }),
            "cut" => Self::Cut,
            "copy" => Self::Copy,
            "paste" if flag(props, "plain") => Self::PastePlain,
            "paste" => Self::Paste,
            "format" => match (prop(props, "style"), prop(props, "paragraph")) {
                (Some(style), _) => Self::Style(1 << STYLES.iter().position(|s| *s == style)?),
                (None, Some(kind)) => Self::Kind(Block::from_name(kind)?),
                _ => return None,
            },
            "undo" => Self::Undo,
            "redo" => Self::Redo,
            _ => return None,
        })
    }

    /// The verb that a key is bound to. Up, down and so on are left to the app if there is only
    /// one line.
    pub fn from_key(props: &[Prop], keys: Keys, is_multiline: bool) -> Option<Self> {
        let key = prop(props, "key")?;
        let lower = key.to_lowercase();
        let lower = lower.as_str();
        let extend = flag(props, "mod-shift");
        let (ctrl, alt) = (flag(props, "mod-ctrl"), flag(props, "mod-alt"));
        let meta = flag(props, "mod-meta");
        let bound = match (keys.habit, ctrl, alt, meta) {
            (Habit::Emacs, true, false, false) => emacs_ctrl(lower),
            (Habit::Emacs, false, true, false) => emacs_alt(key),
            // A Mac has some of them, everywhere.
            (_, true, false, false) if keys.is_mac && !extend => mac_ctrl(lower),
            _ => None,
        };
        let bound = bound.map(|verb| match verb {
            Self::Move { by, forwards, .. } if extend && !matches!(key, "<" | ">" | "{" | "}") => {
                Self::Move {
                    by,
                    forwards,
                    extend,
                }
            }
            verb => verb,
        });
        let is_vertical = |by| matches!(by, Step::Row | Step::Page);
        if let Some(verb) = bound {
            return match verb {
                Self::Move { by, .. } if is_vertical(by) && !is_multiline => None,
                Self::Open | Self::Insert(_) if !is_multiline => None,
                verb => Some(verb),
            };
        }

        // On a Mac, Option goes by words and Command to the end. Elsewhere, Control
        // goes by words.
        let by = match (ctrl || alt, meta) {
            (_, true) => Step::Line,
            (true, _) => Step::Word,
            _ => Step::Character,
        };
        let to = |by, forwards| Self::Move {
            by,
            forwards,
            extend,
        };
        // How far up and down go
        let rows = match (ctrl || alt, meta) {
            (_, true) => Step::All,
            (true, _) => Step::Block,
            _ => Step::Row,
        };
        let edge = if ctrl || meta { Step::All } else { Step::Line };
        Some(match key {
            "ArrowLeft" | "ArrowRight" => Self::Side {
                by,
                is_right: key == "ArrowRight",
                extend,
            },
            "Home" => to(edge, false),
            "End" => to(edge, true),
            "ArrowUp" if is_multiline => to(rows, false),
            "ArrowDown" if is_multiline => to(rows, true),
            "PageUp" if is_multiline => to(Step::Page, false),
            "PageDown" if is_multiline => to(Step::Page, true),
            "Enter" if is_multiline && !ctrl && !meta => Self::Insert("\n"),
            "Backspace" => Self::Delete {
                by,
                forwards: false,
            },
            "Delete" => Self::Delete { by, forwards: true },
            // With Shift, it can be another sign.
            _ if (ctrl || meta) && (alt || extend) && digit(props).is_some() => {
                Self::Kind(match (digit(props)?, alt) {
                    ('0', true) => Block::Plain,
                    (level @ '1'..='3', true) => Block::Heading(level as u8 - b'0'),
                    ('7', false) => Block::Number,
                    ('8', false) => Block::Bullet,
                    ('9', false) => Block::Quote,
                    _ => return None,
                })
            }
            _ if (ctrl || meta) && !alt => match (lower, extend) {
                ("b", false) => Self::Style(BOLD),
                ("i", false) => Self::Style(ITALIC),
                ("u", false) => Self::Style(UNDERLINE),
                ("e", false) => Self::Style(CODE),
                ("x", true) => Self::Style(STRIKE),
                ("v", true) => Self::PastePlain,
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

    /// What going to a side is in text that is read from the right, or not. `None` if that isn't the same
    /// everywhere in it, and the compositor has to say where that is.
    pub fn seen(self, side: Side) -> Option<Self> {
        let Self::Side {
            by,
            is_right,
            extend,
        } = self
        else {
            return Some(self);
        };
        let forwards = match side {
            Side::Left => is_right,
            Side::Right => !is_right,
            Side::Mixed { .. } if by == Step::Character => return None,
            // Words and lines are as in the paragraph, as on a Mac.
            Side::Mixed { is_right: starts } => is_right != starts,
        };
        Some(Self::Move {
            by,
            forwards,
            extend,
        })
    }

    /// Whether the compositor has to say where that is.
    pub fn needs_layout(self) -> Option<(Step, bool)> {
        match self {
            Self::Move { by, forwards, .. }
            | Self::Delete { by, forwards }
            | Self::Kill { by, forwards }
                if by.needs_layout() =>
            {
                Some((by, forwards))
            }
            _ => None,
        }
    }
}

fn digit(props: &[Prop]) -> Option<char> {
    prop(props, "code")?.strip_prefix("Digit")?.chars().next()
}

/// What Control does in all text on a Mac
fn mac_ctrl(key: &str) -> Option<Verb> {
    Some(match key {
        "a" => go(Step::Paragraph, false),
        "e" => go(Step::Paragraph, true),
        "f" => go(Step::Character, true),
        "b" => go(Step::Character, false),
        "n" => go(Step::Row, true),
        "p" => go(Step::Row, false),
        "d" => Verb::Delete {
            by: Step::Character,
            forwards: true,
        },
        "h" => Verb::Delete {
            by: Step::Character,
            forwards: false,
        },
        "k" => Verb::Kill {
            by: Step::Paragraph,
            forwards: true,
        },
        "y" => Verb::Yank,
        "t" => Verb::Transpose(Step::Character),
        "o" => Verb::Open,
        _ => return None,
    })
}

fn emacs_ctrl(key: &str) -> Option<Verb> {
    Some(match key {
        "w" => Verb::Kill {
            by: Step::Character,
            forwards: false,
        },
        "v" => go(Step::Page, true),
        "/" | "_" => Verb::Undo,
        "j" | "m" => Verb::Insert("\n"),
        " " | "@" => Verb::Mark(true),
        "g" => Verb::Mark(false),
        key => return mac_ctrl(key),
    })
}

fn emacs_alt(key: &str) -> Option<Verb> {
    Some(match key {
        "f" | "F" => go(Step::Word, true),
        "b" | "B" => go(Step::Word, false),
        "d" => Verb::Kill {
            by: Step::Word,
            forwards: true,
        },
        "Backspace" => Verb::Kill {
            by: Step::Word,
            forwards: false,
        },
        "w" => Verb::Copy,
        "y" => Verb::YankOther,
        "t" => Verb::Transpose(Step::Word),
        "u" => Verb::Case(Case::Upper),
        "l" => Verb::Case(Case::Lower),
        "c" => Verb::Case(Case::Title),
        "v" => go(Step::Page, false),
        "<" => go(Step::All, false),
        ">" => go(Step::All, true),
        "{" => go(Step::Block, false),
        "}" => go(Step::Block, true),
        _ => return None,
    })
}

/// Text in other letters
fn change_case(text: &str, case: Case) -> String {
    match case {
        Case::Upper => text.to_uppercase(),
        Case::Lower => text.to_lowercase(),
        Case::Title => {
            let mut is_inside = false;
            let mut out = String::new();
            for c in text.chars() {
                match std::mem::replace(&mut is_inside, c.is_alphanumeric() || c == '\'') {
                    true => out.extend(c.to_lowercase()),
                    false => out.extend(c.to_uppercase()),
                }
            }
            out
        }
    }
}

/// What was taken out of the text, or copied
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Taken {
    pub copied: Option<String>,
    /// The same as HTML, if it can have styles
    pub html: Option<String>,
    /// Also whether it was after the caret.
    pub killed: Option<(String, bool)>,
}

impl Verb {
    /// Do it, apart from what isn't about the editor only. `secret` text can't be taken, and doesn't
    /// say where its words are. `place` is what the compositor has said about where to go.
    pub fn perform(
        self,
        editor: &mut Editor,
        seat: &str,
        place: Option<usize>,
        secret: bool,
    ) -> Taken {
        let step = |by| match by {
            Step::Word if secret => Step::All,
            by => by,
        };
        let range = editor.seat(seat).range();
        let head = editor.seat(seat).head;
        // Where deleting stops
        let reach = |editor: &Editor, by, forwards| {
            if !range.is_empty() {
                return range.clone();
            }
            let other = place.unwrap_or_else(|| editor.step(head, step(by), forwards));
            head.min(other)..head.max(other)
        };
        let mut taken = Taken::default();
        match self {
            Self::Move {
                by,
                forwards,
                extend,
            } => match place {
                Some(place) => editor.put_caret(seat, place, extend),
                None => editor.move_caret(seat, step(by), forwards, extend),
            },
            Self::Side { extend, .. } => {
                editor.put_caret(seat, place.unwrap_or(head), extend);
            }
            // Before the text goes to the paragraph above, it is no item of a list any more.
            Self::Delete {
                by: Step::Character,
                forwards: false,
            } if range.is_empty()
                && head == editor.paragraph(head).start
                && editor.block(head) != Block::Plain =>
            {
                editor.change_block(seat, head, Block::Plain);
            }
            Self::Delete { by, forwards } => {
                let range = reach(editor, by, forwards);
                editor.edit(seat, range, "");
            }
            Self::Kill {
                by: Step::Character,
                ..
            } if range.is_empty() => {}
            Self::Kill { by, forwards } => {
                let mut range = reach(editor, by, forwards);
                // At its end, this takes the line break.
                if range.is_empty() && forwards {
                    range.end = editor.step(range.end, Step::Character, true);
                }
                let killed = editor.text()[range.clone()].to_owned();
                editor.edit(seat, range, "");
                taken.killed = (!secret && !killed.is_empty()).then_some((killed, forwards));
            }
            Self::Select(by) => match step(by) {
                Step::Word => editor.select_word(seat, head),
                Step::Paragraph | Step::Line => editor.select_paragraph(seat, head),
                _ => editor.select_all(seat),
            },
            Self::Deselect => editor.put_caret(seat, head, false),
            Self::Range(from, to) => {
                let (from, to) = (editor.after(0, from), editor.after(0, to));
                editor.put_caret(seat, from, false);
                editor.put_caret(seat, to, true);
            }
            Self::Insert("\n") if editor.is_rich => editor.insert_break(seat),
            Self::Insert(text) => editor.insert(seat, text, 0, 0),
            Self::Open => {
                editor.insert(seat, "\n", 0, 0);
                editor.move_caret(seat, Step::Character, false, false);
            }
            Self::Transpose(_) if secret => {}
            Self::Transpose(by) => transpose(editor, seat, by),
            Self::Case(_) if secret => {}
            Self::Case(case) => {
                let range = reach(editor, Step::Word, true);
                let text = change_case(&editor.text()[range.clone()], case);
                if text != editor.text()[range.clone()] {
                    editor.edit(seat, range, &text);
                } else {
                    editor.put_caret(seat, range.end, false);
                }
            }
            Self::Cut | Self::Copy => {
                if range.is_empty() || secret {
                    return taken;
                }
                taken.copied = Some(editor.text()[range.clone()].to_owned());
                taken.html = editor.is_rich.then(|| editor.to_html(range.clone()));
                if self == Self::Cut {
                    editor.edit(seat, range, "");
                }
            }
            Self::Style(style) => editor.toggle(seat, style),
            Self::Kind(block) => editor.set_block(seat, block),
            Self::Undo => editor.undo(seat),
            Self::Redo => editor.redo(seat),
            // These are about more than the editor.
            Self::Paste | Self::PastePlain | Self::Yank | Self::YankOther | Self::Mark(_) => {}
        }
        taken
    }
}

fn transpose(editor: &mut Editor, seat: &str, by: Step) {
    let head = editor.seat(seat).head;
    let (first, second) = if by == Step::Word {
        // The end of the next word, or of the last one
        let end = editor.step(head, Step::Word, true);
        let start = editor.step(end, Step::Word, false);
        let end = editor.step(start, Step::Word, true);
        let before = editor.step(start, Step::Word, false);
        (before..editor.step(before, Step::Word, true), start..end)
    } else {
        // At the end of a line, the last two
        let is_end = head == editor.paragraph(head).end;
        let at = match is_end {
            true => editor.step(head, Step::Character, false),
            false => head,
        };
        let before = editor.step(at, Step::Character, false);
        (before..at, at..editor.step(at, Step::Character, true))
    };
    if first.is_empty() || second.is_empty() || first.end > second.start {
        return;
    }
    let text = editor.text();
    let new = [second.clone(), first.end..second.start, first.clone()].map(|r| &text[r]);
    let new = new.concat();
    if first.start >= editor.paragraph(second.start).start || by == Step::Word {
        editor.edit(seat, first.start..second.end, &new);
    }
}
