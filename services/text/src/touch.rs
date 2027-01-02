//! What fingers do with text: put the caret somewhere, select, and move both ends of what is selected.
//!
//! - A tap puts the caret exactly there. One where the caret is already, or on what is selected, shows the bar.
//! - More taps select the word, the sentence, the paragraph and everything. The last one can go on as a drag.
//! - A finger that is held selects the word, and more words when it is moved. Where there is none, it takes the caret.
//! - A finger that moves to the side, where nothing scrolls, takes the caret along without having to be on it.
//! - The caret and both ends of a selection have grips. Several fingers can move several of them.
//! - While a finger moves the caret, a tap of another one begins to select from there, or stops that. If that one is
//!   moved as well, it takes the other end.
//!
//! The compositor decides when a finger scrolls instead (see “Fingers and pens” in `INPUT.md`), and keeps grips at their place in the
//! text (see “At a caret” in `TEXT.md`). In a window that stands for a phone, the mouse is a finger, and says so.

use std::io::{self, Write};
use std::ops::Range;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::device;
use byo_kit::floating::Rect;
use byo_kit::mirror::Writing;
use byo_kit::{tr_later, tr_now};

use crate::edit::Step;
use crate::field::Field;
use crate::verb::Verb;
use crate::{Daemon, Handled, flag, number, place, prop};

/// How far a finger moves by accident, as in the compositor
const STILL: f64 = 8.0;

/// Taps belong together if there is less time and space between them.
const AGAIN: Duration = Duration::from_millis(400);
const CLOSE: f64 = 24.0;

/// There may be another tap until then, in milliseconds, so the bar waits.
const BAR_WAITS: &str = "300";

/// So close to the edge where the next lines are, a finger scrolls, by one line in this time, in milliseconds.
const ZONE: f64 = 20.0;
const SCROLLS: &str = "70";

/// A view for a finger, and what one sees of it
const TOUCHED: f64 = 44.0;
const KNOB: f64 = 12.0;

/// From the edge of the line to the middle of what a finger can touch, which is more outside than on the letters
const DOT_AWAY: f64 = 11.0;

/// How much of the line next to a caret belongs to that
const CARET: f64 = 28.0;

/// How large the magnifying glass is along a line and across, and how much larger things are in it
const LOUPE: (f64, f64) = (112.0, 38.0);
const LARGER: f64 = 1.25;
const INSET: f64 = 4.0;

/// Between the text and what is next to it
const GAP: f64 = 10.0;

/// Above windows and panels, below the keyboard on the screen and menus
const ORDER: &str = "893000";
const BAR_ORDER: &str = "893001";
const LOUPE_ORDER: &str = "893002";

/// Name, label and verb of what is in the bar. The last one shows the menu with everything.
const ITEMS: [(&str, &str, Option<Verb>); 6] = [
    ("cut", tr_later!("Cut"), Some(Verb::Cut)),
    ("copy", tr_later!("Copy"), Some(Verb::Copy)),
    ("paste", tr_later!("Paste"), Some(Verb::Paste)),
    (
        "all",
        tr_later!("Select All"),
        Some(Verb::Select(Step::All)),
    ),
    ("deselect", tr_later!("Deselect"), Some(Verb::Deselect)),
    ("more", tr_later!("More"), None),
];

/// What is only in the menu if the screen is too narrow for all of it, as with long words: the first one first
const LESS: [&str; 3] = ["all", "deselect", "paste"];

/// One of the two ends of a selection. The caret is the head.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Anchor,
    Head,
}

impl End {
    fn other(self) -> Self {
        match self {
            Self::Anchor => Self::Head,
            Self::Head => Self::Anchor,
        }
    }

    fn grip(self) -> &'static str {
        match self {
            Self::Anchor => "grip-anchor",
            Self::Head => "grip-head",
        }
    }
}

/// What a finger is doing
#[derive(Debug, Clone, PartialEq, Eq)]
enum Does {
    /// It may still become anything.
    Tap,
    /// It was held on what is selected.
    Hold,
    /// It moves the caret.
    Caret { was_held: bool },
    /// It moves one end of what is selected.
    Move(End),
    /// It selects whole words, beginning with this one.
    Words { from: Range<usize>, was_held: bool },
    /// It was put there while another one moves something. If it stops that from selecting, it does so once it is lifted.
    Second { stops: bool },
}

/// Where the caret is that a finger moves
#[derive(Debug, Clone, Copy, PartialEq)]
enum Grabs {
    /// The compositor hasn't said that yet.
    Unknown,
    /// It was there when the finger began to move, and stays as far from it.
    At((f64, f64)),
    /// Below the finger
    Here,
}

#[derive(Debug, Clone)]
struct Finger {
    pointer: String,
    /// The object that hears of it
    on: String,
    start: (f64, f64),
    at: (f64, f64),
    has_moved: bool,
    does: Does,
    /// Where it was when it began to move, as it doesn't count how far it has to go for that
    from: (f64, f64),
    grabs: Grabs,
    /// The compositor was asked what is there, and whether it has to be asked again after that
    is_asking: bool,
    is_late: bool,
}

impl Finger {
    fn is_moving(&self) -> bool {
        matches!(
            self.does,
            Does::Caret { .. } | Does::Move(_) | Does::Words { .. }
        )
    }

    fn is_on_text(&self) -> bool {
        self.on.ends_with("-root")
    }

    /// What of the selection it moves
    fn end(&self) -> End {
        match self.does {
            Does::Move(end) => end,
            _ => End::Head,
        }
    }
}

/// The last tap, and how many there were at once
struct Tap {
    at: (f64, f64),
    when: Instant,
    count: usize,
}

/// What has to be known for the bar to have a place: the field, both ends of what is selected, and how large it is itself
#[derive(Default)]
struct Measured([Option<Option<Rect>>; 4]);

enum Bar {
    /// It is there, but nobody sees it yet.
    New(u64, Measured),
    /// Where it is, and at which caret it stays
    Shown(Vec<Prop>),
}

impl Bar {
    fn is(&self, number: u64) -> bool {
        matches!(self, Self::New(own, _) if *own == number)
    }
}

/// An object, and what is in it
#[derive(Debug, Clone, PartialEq)]
struct Piece {
    kind: &'static str,
    id: String,
    props: Vec<Prop>,
    inside: Vec<Piece>,
}

impl Piece {
    fn new(kind: &'static str, id: String, props: Vec<Prop>, inside: Vec<Piece>) -> Self {
        Self {
            kind,
            id,
            props,
            inside,
        }
    }

    fn make<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if self.inside.is_empty() {
            return em.upsert(self.kind, &self.id, &self.props);
        }
        em.upsert_with(self.kind, &self.id, &self.props, |em| {
            self.inside.iter().try_for_each(|piece| piece.make(em))
        })
    }

    /// Only say what is different. An object that stays keeps the finger that is on it.
    fn change<W: Write>(&self, old: &Self, em: &mut Emitter<W>) -> io::Result<()> {
        if self == old {
            return Ok(());
        }
        let ids = |piece: &Self| {
            piece
                .inside
                .iter()
                .map(|p| p.id.clone())
                .collect::<Vec<_>>()
        };
        let gone = old.props.iter().filter(|p| {
            let is_same = |new: &&Prop| new.key() == p.key();
            !self.props.iter().any(|new| is_same(&new))
        });
        let mut props: Vec<Prop> = gone.map(|p| Prop::remove(p.key().to_owned())).collect();
        let new = self.props.iter().filter(|p| !old.props.contains(p));
        props.extend(new.cloned());
        let is_same = ids(self) == ids(old);
        em.patch_with(self.kind, &self.id, &props, |em| {
            if is_same {
                let both = self.inside.iter().zip(&old.inside);
                return both
                    .into_iter()
                    .try_for_each(|(new, old)| new.change(old, em));
            }
            for piece in &old.inside {
                em.destroy(piece.kind, &piece.id)?;
            }
            self.inside.iter().try_for_each(|piece| piece.make(em))
        })
    }
}

/// What is in the magnifying glass
struct Loupe {
    /// The text, and where that and the caret are
    text: String,
    whole: Rect,
    caret: Rect,
    /// Where the finger is
    finger: (f64, f64),
}

/// What the fingers of a seat do in a field
pub struct Touch {
    seat: String,
    writing: Writing,
    fingers: Vec<Finger>,
    last: Option<Tap>,
    /// There are grips.
    is_shown: bool,
    /// Someone has begun to select, so the caret isn't moved, but one end of nothing yet.
    is_selecting: bool,
    bar: Option<Bar>,
    /// So many of [`LESS`] don't fit into it.
    left_out: usize,
    /// The bar is for this selection.
    bar_is_for: (usize, usize),
    /// There was one when a grip was pressed, so a tap on that takes it away.
    had_bar: bool,
    loupe: Option<Loupe>,
    /// What one sees of the field
    seen: Option<Rect>,
    /// What the last finger has moved, which has to stay in sight
    moved: Option<End>,
    drawn: Vec<Piece>,
}

impl Touch {
    fn new(seat: &str) -> Self {
        Self {
            seat: seat.to_owned(),
            writing: Writing::default(),
            fingers: Vec::new(),
            last: None,
            is_shown: false,
            is_selecting: false,
            bar: None,
            left_out: 0,
            bar_is_for: (0, 0),
            had_bar: false,
            loupe: None,
            seen: None,
            moved: Some(End::Head),
            drawn: Vec::new(),
        }
    }

    fn is_again(&self, at: (f64, f64)) -> bool {
        let last = self.last.as_ref();
        last.is_some_and(|l| l.when.elapsed() < AGAIN && distance(l.at, at) < CLOSE)
    }

    /// Count taps that belong together. Returns how many there are with this one.
    fn count(&mut self, at: (f64, f64)) -> usize {
        let count = match &self.last {
            Some(last) if self.is_again(at) => last.count + 1,
            _ => 1,
        };
        self.last = Some(Tap {
            at,
            when: Instant::now(),
            count,
        });
        count
    }

    #[cfg(test)]
    pub fn forget_taps(&mut self) {
        self.last = None;
    }

    pub fn is_of(&self, seat: &str) -> bool {
        self.seat == seat
    }

    fn finger(&mut self, pointer: &str) -> Option<&mut Finger> {
        self.fingers.iter_mut().find(|f| f.pointer == pointer)
    }
}

/// What the compositor was asked for
pub enum Asked {
    /// The character at a point, because of a finger
    Hit {
        field: String,
        seat: String,
        pointer: String,
        why: Why,
    },
    /// Where the caret is that a finger moves
    Caret { field: String, pointer: String },
    /// What one sees of the field
    Seen { field: String },
    /// Something for a bar, see [`Measured`]
    Bar {
        field: String,
        bar: u64,
        part: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Tap,
    /// So many taps
    Taps(usize),
    Hold,
    Move,
}

/// Whether a finger does it
pub fn is_finger(props: &[Prop]) -> bool {
    prop(props, "pointer-type") == Some("touch")
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn middle(rect: &Rect) -> (f64, f64) {
    (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

fn px(name: &str, value: f64) -> Prop {
    Prop::val(name.to_owned(), format!("{value:.1}"))
}

/// As a place that isn't in front of the first pixel of a screen, nor behind the last one
fn within(value: f64, size: f64, from: f64, all: f64) -> f64 {
    let least = from + GAP;
    value.min(from + all - size - GAP).max(least)
}

/// The edges of the screen that a point is on. Without one, such as in tests, all fits.
fn screen(at: (f64, f64)) -> Rect {
    let place = device::screen_at(at.0, at.1).filter(|p| p.width > 0.0);
    place.map_or(
        Rect {
            x: -1e6,
            y: -1e6,
            width: 2e6,
            height: 2e6,
        },
        |p| Rect {
            x: p.x,
            y: p.y,
            width: p.width,
            height: p.height,
        },
    )
}

/// What a finger can move: an end of what is selected, with a dot at the side of the line that it is at, or the caret, without one.
/// The line between the letters is a mark of the text itself.
fn grip(
    prefix: &str,
    client: &str,
    end: End,
    mut at: Vec<Prop>,
    writing: Writing,
    is_start: Option<bool>,
) -> Piece {
    // To the next line, along x and y
    let (x, y) = match writing {
        Writing::Horizontal => (0.0, 1.0),
        Writing::VerticalRl => (-1.0, 0.0),
        Writing::VerticalLr => (1.0, 0.0),
    };
    // How far it is from there to the middle of what a finger can touch
    let (out, size) = match is_start {
        Some(true) => (-DOT_AWAY, (TOUCHED, TOUCHED)),
        Some(false) => (DOT_AWAY, (TOUCHED, TOUCHED)),
        None if writing.is_vertical() => (0.0, (TOUCHED, CARET)),
        None => (0.0, (CARET, TOUCHED)),
    };
    let corner = (x * out - size.0 / 2.0, y * out - size.1 / 2.0);
    if is_start == Some(true) {
        at.push(Prop::flag("at-start"));
    }
    let id = format!("{prefix}-{}", end.grip());
    let mut props = vec![
        Prop::val("class", "absolute"),
        px("left", corner.0),
        px("top", corner.1),
        px("width", size.0),
        px("height", size.1),
        Prop::val("order", ORDER),
        Prop::val(
            "events",
            "pointerdown verbose,pointermove verbose,pointerup verbose,pointercancel verbose",
        ),
        Prop::val("accent-from", format!("{client}:{prefix}-root")),
        Prop::val("aria-hidden", "true"),
    ];
    props.extend(at);
    let Some(is_start) = is_start else {
        return Piece::new("view", id, props, Vec::new());
    };
    // The caret can also be held, to select a word.
    props.push(Prop::val("touch-action", "none"));
    // It covers the end of the line between the letters.
    let by = (KNOB / 2.0 - 1.0) * if is_start { -1.0 } else { 1.0 };
    let knob = vec![
        Prop::val("class", "absolute rounded-full skin-text-grip"),
        px("left", x * by - KNOB / 2.0 - corner.0),
        px("top", y * by - KNOB / 2.0 - corner.1),
        px("width", KNOB),
        px("height", KNOB),
    ];
    let knob = Piece::new("view", format!("{id}-knob"), knob, Vec::new());
    Piece::new("view", id, props, vec![knob])
}

/// Where the magnifying glass is: above the caret, so that the finger doesn't cover it, or next to the line if those go down.
/// Returns its corner. `size` is as one sees it.
fn beside(writing: Writing, caret: &Rect, finger: (f64, f64), size: (f64, f64)) -> (f64, f64) {
    let screen = screen(finger);
    let (x, y) = middle(caret);
    let clear = GAP * 2.0;
    match writing {
        Writing::Horizontal => {
            let top = caret.y.min(finger.1 - clear) - clear - size.1;
            let x = x - size.0 / 2.0;
            let x = within(x, size.0, screen.x, screen.width);
            if top >= screen.y + 2.0 {
                return (x, top);
            }
            // There is no space above it, so it goes to the side that has more.
            let is_left = finger.0 > screen.x + screen.width / 2.0;
            let side = size.0 / 2.0 + clear * 2.0;
            let x = finger.0 + if is_left { -side } else { side } - size.0 / 2.0;
            let x = within(x, size.0, screen.x, screen.width);
            (x, within(top, size.1, screen.y, screen.height))
        }
        _ => {
            let left = caret.x.min(finger.0 - clear) - clear - size.0;
            let right = (caret.x + caret.width).max(finger.0 + clear) + clear;
            let x = if left >= screen.x + 2.0 { left } else { right };
            (x, within(y - size.1 / 2.0, size.1, screen.y, screen.height))
        }
    }
}

/// A place for the bar around what is selected: above, or else below the grips, or else on it
fn bar_place(around: &Rect, seen: &Rect, size: (f64, f64), dot: f64) -> (f64, f64) {
    let screen = screen(middle(around));
    let x = within(
        middle(around).0 - size.0 / 2.0,
        size.0,
        screen.x,
        screen.width,
    );
    let above = around.y - dot - GAP - size.1;
    if above >= screen.y + GAP / 2.0 {
        return (x, above);
    }
    let below = around.y + around.height + dot + GAP;
    if below + size.1 + GAP <= screen.y + screen.height {
        return (x, below);
    }
    let middle = middle(seen).1 - size.1 / 2.0;
    (x, within(middle, size.1, screen.y, screen.height))
}

impl Field {
    fn finger(&mut self, pointer: &str) -> Option<&mut Finger> {
        self.touch.as_mut()?.finger(pointer)
    }

    /// One is on `on` from now on.
    fn put_finger(&mut self, on: String, seat: &str, pointer: &str, props: &[Prop]) {
        let touch = self.touch.get_or_insert_with(|| Touch::new(seat));
        if touch.seat != seat {
            let drawn = std::mem::take(&mut touch.drawn);
            *touch = Touch {
                drawn,
                ..Touch::new(seat)
            };
        }
        touch.writing = Writing::of(props);
        touch.fingers.retain(|f| f.pointer != pointer);
        let at = place(props);
        touch.fingers.push(Finger {
            pointer: pointer.to_owned(),
            on,
            start: at,
            at,
            has_moved: false,
            does: Does::Tap,
            from: at,
            grabs: Grabs::Unknown,
            is_asking: false,
            is_late: false,
        });
    }

    /// The caret is in the line that a finger is in, or in that of what is selected, and not at the start of the next one.
    fn put_upstream(&mut self, seat: &str, at: usize, is_upstream: bool) {
        let selection = self.editor.seat(seat);
        let (anchor, head) = (selection.anchor, selection.head);
        let is_there = head > anchor || head == anchor && head == at && is_upstream;
        self.person(seat).upstream = Some(head).filter(|_| is_there);
    }

    fn root(&self) -> String {
        format!("{}-root", self.prefix)
    }

    /// Show what is at a caret larger, as the answer to `?text-hit` says where that is.
    fn magnify(&mut self, pointer: &str, answer: &[Prop]) {
        let rect = |name| prop(answer, name).and_then(Rect::parse);
        let (Some(caret), Some(whole), Some(text)) =
            (rect("caret"), rect("text"), prop(answer, "target"))
        else {
            return;
        };
        // There is only a placeholder.
        if self.editor.text().is_empty() {
            return;
        }
        let text = text.split_once(':').map_or(text, |(_, id)| id).to_owned();
        let Some(touch) = &mut self.touch else {
            return;
        };
        let finger = touch.finger(pointer).map(|f| f.at);
        touch.loupe = finger.map(|finger| Loupe {
            text,
            whole,
            caret,
            finger,
        });
    }

    fn loupe_piece(&self, touch: &Touch) -> Option<Piece> {
        let loupe = touch.loupe.as_ref()?;
        let mut text = self.copy_of(&loupe.text)?;
        text.push(Prop::val("aria-hidden", "true"));
        let writing = touch.writing;
        let (width, height) = match writing.is_vertical() {
            true => (LOUPE.1, LOUPE.0),
            false => LOUPE,
        };
        let size = (width * LARGER, height * LARGER);
        let (x, y) = beside(writing, &loupe.caret, loupe.finger, size);
        let (caret, whole) = (middle(&loupe.caret), loupe.whole);
        let id = format!("{}-loupe", self.prefix);
        let way = match writing {
            Writing::Horizontal => "writing-horizontal",
            Writing::VerticalRl => "writing-vertical-rl",
            Writing::VerticalLr => "writing-vertical-lr",
        };
        let page = vec![
            Prop::val("class", format!("absolute {way}")),
            px("left", width / 2.0 - INSET - (caret.0 - whole.x)),
            px("top", height / 2.0 - INSET - (caret.1 - whole.y)),
            px("width", whole.width),
            px("height", whole.height),
        ];
        let text = Piece::new("text", format!("{id}-text"), text, Vec::new());
        let page = Piece::new("view", format!("{id}-page"), page, vec![text]);
        // Views are cut off at a rectangle, so nothing may get to the round corners.
        let inner = vec![
            Prop::val("class", "absolute overflow-clip"),
            px("left", INSET),
            px("top", INSET),
            px("width", width - 2.0 * INSET),
            px("height", height - 2.0 * INSET),
        ];
        let inner = Piece::new("view", format!("{id}-inner"), inner, vec![page]);
        let glass = vec![
            Prop::val(
                "class",
                "absolute pointer-events-none skin-text-loupe scale-125",
            ),
            // It gets larger around its middle.
            px("left", x + (size.0 - width) / 2.0),
            px("top", y + (size.1 - height) / 2.0),
            px("width", width),
            px("height", height),
            Prop::val("order", LOUPE_ORDER),
            Prop::val("aria-hidden", "true"),
        ];
        Some(Piece::new("view", id, glass, vec![inner]))
    }

    /// What should stay in sight, which needn't be the caret while there are fingers: where that is, or `None` if nothing should
    pub fn in_sight(&self, seat: &str) -> Option<(String, usize)> {
        let touch = self.touch.as_ref().filter(|t| t.seat == seat);
        let Some(touch) = touch else {
            return self.caret_of(seat);
        };
        // Nothing may move below a finger before it is clear what that wants, and has been done.
        if !touch.is_shown {
            return None;
        }
        match touch.moved? {
            End::Head => self.caret_of(seat),
            End::Anchor => self.place_of(self.editor.seats.get(seat)?.anchor),
        }
    }

    /// The point to ask for, as a finger that is close to an edge scrolls. Returns whether it does.
    fn aim(&self, writing: Writing, seen: Option<&Rect>, at: (f64, f64)) -> ((f64, f64), bool) {
        let Some(seen) = seen else {
            return (at, false);
        };
        let is_multiline = self.editor.is_multiline;
        // Across lines, and along them
        let across = is_multiline.then_some(ZONE);
        let along = (!is_multiline || self.is_unwrapped()).then_some(GAP);
        let (x, y) = match writing.is_vertical() {
            true => (across, along),
            false => (along, across),
        };
        let out = |value: f64, from: f64, size: f64, zone: Option<f64>| {
            let Some(zone) = zone.map(|zone| zone.min(size / 6.0)) else {
                return (value, false);
            };
            if value < from + zone {
                (value.min(from) - ZONE / 2.0, true)
            } else if value > from + size - zone {
                (value.max(from + size) + ZONE / 2.0, true)
            } else {
                (value, false)
            }
        };
        let (x, is_x) = out(at.0, seen.x, seen.width, x);
        let (y, is_y) = out(at.1, seen.y, seen.height, y);
        ((x, y), is_x || is_y)
    }
}

impl Daemon {
    /// A finger has done something in the text. `None` if that isn't for this.
    pub fn finger_event(
        &mut self,
        kind: &EventKind,
        id: &str,
        seat: &str,
        props: &[Prop],
    ) -> io::Result<Option<Handled>> {
        let Some(field) = self.fields.get_mut(id).filter(|f| !f.is_disabled()) else {
            return Ok(None);
        };
        let pointer = prop(props, "pointer-id").unwrap_or("1").to_owned();
        let button = prop(props, "button");
        match kind {
            EventKind::PointerDown if button == Some("2") => {
                if field.has_no_menu() {
                    return Ok(None);
                }
                // It may have been for the edge of the screen, or for the window.
                let was_waiting = field.pressed.remove(seat).is_some();
                if field.finger(&pointer).is_none() {
                    field.put_finger(field.root(), seat, &pointer, props);
                }
                let is_new = field
                    .finger(&pointer)
                    .is_some_and(|f| f.does == Does::Tap && !f.has_moved);
                if is_new {
                    self.ask_finger(id, &pointer, Why::Hold, place(props))?;
                }
                self.take_focus(id, seat, was_waiting).map(Some)
            }
            // That was for holding it. It is still there.
            EventKind::PointerUp if button == Some("2") => Ok(Some(Handled::Seen)),
            EventKind::PointerDown if button == Some("0") => {
                let on = field.root();
                self.finger_down(id, on, seat, &pointer, props).map(Some)
            }
            EventKind::PointerMove => {
                if field.finger(&pointer).is_none() {
                    return Ok(None);
                }
                self.finger_moves(id, &pointer, place(props))?;
                Ok(Some(Handled::Yes))
            }
            EventKind::PointerUp => {
                if field.finger(&pointer).is_none() {
                    return Ok(None);
                }
                self.finger_up(id, &pointer, false)?;
                Ok(Some(Handled::Yes))
            }
            EventKind::PointerCancel | EventKind::LostPointerCapture => {
                field.pressed.remove(seat);
                if field.finger(&pointer).is_some() {
                    self.finger_up(id, &pointer, true)?;
                }
                Ok(Some(Handled::Yes))
            }
            // Taps are counted here, as there can be more than two.
            EventKind::DblClick => Ok(Some(Handled::Yes)),
            _ => Ok(None),
        }
    }

    fn finger_down(
        &mut self,
        id: &str,
        on: String,
        seat: &str,
        pointer: &str,
        props: &[Prop],
    ) -> io::Result<Handled> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(Handled::No);
        };
        field.put_finger(on, seat, pointer, props);
        let Some(touch) = &mut field.touch else {
            return Ok(Handled::No);
        };
        // Another one moves the caret, or an end.
        if let Some(i) = touch.fingers.iter().position(Finger::is_moving) {
            let stops = touch.is_selecting;
            let first = &mut touch.fingers[i];
            if let Does::Caret { .. } = first.does {
                first.does = Does::Move(End::Head);
                touch.is_selecting = true;
            }
            if let Some(finger) = field.finger(pointer) {
                finger.does = Does::Second { stops };
            }
            self.show_touch(id)?;
            // It doesn't scroll what the other one is busy with.
            return Ok(Handled::Yes);
        }
        let at = place(props);
        let count = touch.count(at);
        if count < 2 {
            return Ok(Handled::Seen);
        }
        touch.bar = None;
        self.stop_timer(id, "bar")?;
        self.ask_finger(id, pointer, Why::Taps(count), at)?;
        self.show_touch(id)?;
        Ok(Handled::Yes)
    }

    fn finger_moves(&mut self, id: &str, pointer: &str, at: (f64, f64)) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let Some(finger) = field.finger(pointer) else {
            return Ok(());
        };
        finger.at = at;
        if !finger.has_moved {
            // Nothing else can be meant on a grip.
            let least = if finger.is_on_text() { STILL } else { 3.0 };
            if distance(finger.start, at) <= least {
                return Ok(());
            }
            finger.has_moved = true;
            finger.from = at;
        }
        match finger.does.clone() {
            Does::Hold => Ok(()),
            Does::Tap if finger.is_asking => Ok(()),
            Does::Tap => {
                let does = Does::Caret { was_held: false };
                self.take_hold(id, pointer, does, Grabs::Unknown)
            }
            Does::Second { .. } => {
                let Some(touch) = &mut field.touch else {
                    return Ok(());
                };
                let Some(first) = touch.fingers.iter_mut().find(|f| f.is_moving()) else {
                    return self.take_hold(
                        id,
                        pointer,
                        Does::Caret { was_held: false },
                        Grabs::Unknown,
                    );
                };
                let end = first.end();
                first.does = Does::Move(end);
                self.take_hold(id, pointer, Does::Move(end.other()), Grabs::Unknown)
            }
            _ => self.drag(id, pointer),
        }
    }

    /// A finger moves something from now on, wherever it goes.
    fn take_hold(&mut self, id: &str, pointer: &str, does: Does, grabs: Grabs) -> io::Result<()> {
        let client = self.client.clone();
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let prefix = field.prefix.clone();
        let Some(touch) = &mut field.touch else {
            return Ok(());
        };
        let seat = touch.seat.clone();
        touch.is_shown = true;
        touch.bar = None;
        // What was asked for before doesn't matter any more.
        let has_moved = touch
            .fingers
            .iter()
            .any(|f| f.pointer == pointer && f.has_moved);
        let Some(finger) = touch.fingers.iter_mut().find(|f| f.pointer == pointer) else {
            return Ok(());
        };
        finger.does = does;
        finger.grabs = grabs;
        let on = finger.on.clone();
        let needs_caret = grabs == Grabs::Unknown;
        let end = finger.end();
        let selection = field.editor.seat(&seat).clone();
        let (at, other) = match end {
            End::Anchor => (selection.anchor, selection.head),
            End::Head => (selection.head, selection.anchor),
        };
        let caret = field.place_of(at);
        // At the end of a line, it is there, and not at the start of the next one.
        let is_upstream = at > other || at == other && field.is_upstream(&seat, at);
        let first = self.next_hit;
        self.next_hit += 2;
        Emitter::new(&mut self.out).frame(|em| {
            em.message("capture", &on, &[Prop::val("pointer-id", pointer)])?;
            em.request("measure", first, &format!("{prefix}-root"), &[] as &[Prop])?;
            if let Some((text, index)) = caret.filter(|_| needs_caret) {
                let mut props = vec![Prop::val("index", index.to_string())];
                props.extend(is_upstream.then(|| Prop::flag("upstream")));
                em.request("measure", first + 1, &format!("{client}:{text}"), &props)?;
            }
            Ok(())
        })?;
        let (field, pointer) = (id.to_owned(), pointer.to_owned());
        self.asked.insert(
            first,
            Asked::Seen {
                field: field.clone(),
            },
        );
        if needs_caret {
            self.asked.insert(
                first + 1,
                Asked::Caret {
                    field,
                    pointer: pointer.clone(),
                },
            );
        }
        self.stop_timer(id, "bar")?;
        self.show_touch(id)?;
        match needs_caret || !has_moved {
            true => Ok(()),
            false => self.drag(id, &pointer),
        }
    }

    /// Ask for what is where a finger has moved the caret or an end to.
    fn drag(&mut self, id: &str, pointer: &str) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let touch = field.touch.as_ref();
        let (writing, seen) = touch.map(|t| (t.writing, t.seen)).unwrap_or_default();
        let Some(finger) = field.finger(pointer).filter(|f| f.is_moving()) else {
            return Ok(());
        };
        let at = match finger.grabs {
            Grabs::Unknown => return Ok(()),
            Grabs::Here => finger.at,
            Grabs::At((x, y)) => (
                x + finger.at.0 - finger.from.0,
                y + finger.at.1 - finger.from.1,
            ),
        };
        if finger.is_asking {
            finger.is_late = true;
            return Ok(());
        }
        let (at, scrolls) = field.aim(writing, seen.as_ref(), at);
        self.ask_finger(id, pointer, Why::Move, at)?;
        if scrolls {
            self.start_timer(id, "scroll", SCROLLS)?;
        }
        Ok(())
    }

    fn finger_up(&mut self, id: &str, pointer: &str, is_lost: bool) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let Some(touch) = &mut field.touch else {
            return Ok(());
        };
        let Some(i) = touch.fingers.iter().position(|f| f.pointer == pointer) else {
            return Ok(());
        };
        let finger = touch.fingers.remove(i);
        let seat = touch.seat.clone();
        let is_grip = !finger.is_on_text();
        let is_last = !touch.fingers.iter().any(Finger::is_moving);
        let had_bar = is_grip && !finger.has_moved && touch.had_bar;
        if is_last {
            touch.loupe = None;
            touch.is_selecting = false;
        }
        match finger.does {
            Does::Tap if !is_lost && !finger.has_moved && !finger.is_asking => {
                let count = touch.last.as_ref().map_or(1, |l| l.count);
                if count < 2 {
                    self.ask_finger(id, pointer, Why::Tap, finger.at)?;
                }
            }
            Does::Second { stops: true } if !is_lost && !finger.has_moved => {
                touch.is_selecting = false;
                if let Some(first) = touch.fingers.iter_mut().find(|f| f.is_moving()) {
                    first.does = Does::Caret { was_held: false };
                    let head = field.editor.seat(&seat).head;
                    field.editor.put_caret(&seat, head, false);
                    self.update(id, &seat, false)?;
                }
            }
            Does::Hold if !is_lost => self.show_bar(id)?,
            // There may be another tap.
            Does::Words {
                was_held: false, ..
            } if !finger.has_moved => {
                self.start_timer(id, "bar", BAR_WAITS)?;
            }
            _ if !is_last || !finger.is_moving() => {}
            Does::Caret { was_held } => {
                if was_held || is_grip && !finger.has_moved && !had_bar {
                    self.show_bar(id)?;
                }
            }
            _ if !had_bar => self.show_bar(id)?,
            _ => {}
        }
        if is_last {
            self.stop_timer(id, "scroll")?;
            self.offer_selection(id, &seat)?;
        }
        self.show_touch(id)
    }

    /// A finger has done something with a grip.
    pub fn grip_event(
        &mut self,
        kind: &EventKind,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<Handled>> {
        let Some((id, name)) = self.touch_part(part, "-grip-") else {
            return Ok(None);
        };
        let end = match name.as_str() {
            "anchor" => End::Anchor,
            "head" => End::Head,
            _ => return Ok(None),
        };
        let Some(field) = self.fields.get_mut(&id) else {
            return Ok(None);
        };
        // It can also be moved with a mouse.
        let pointer = prop(props, "pointer-id").unwrap_or("1").to_owned();
        let owner = field.touch.as_ref().map(|t| t.seat.clone());
        let Some(seat) = owner.filter(|s| prop(props, "seat") == Some(s)) else {
            return Ok(Some(Handled::No));
        };
        match kind {
            EventKind::PointerDown if prop(props, "button") == Some("0") => {
                let on = format!("{}-{}", field.prefix, end.grip());
                // The last tap may have put it there, below the finger.
                let at = place(props);
                if field.touch.as_ref().is_some_and(|t| t.is_again(at)) {
                    return self.finger_down(&id, on, &seat, &pointer, props).map(Some);
                }
                // It is only there so that one can take the caret up and down. Anything else is for the text.
                let is_caret = field.editor.seat(&seat).range().is_empty();
                let is_busy =
                    (field.touch.as_ref()).is_some_and(|t| t.fingers.iter().any(Finger::is_moving));
                if is_caret && !is_busy {
                    self.finger_down(&id, on, &seat, &pointer, props)?;
                    return Ok(Some(Handled::Yes));
                }
                let had_bar =
                    (field.touch.as_ref()).is_some_and(|t| matches!(t.bar, Some(Bar::Shown(_))));
                field.put_finger(on, &seat, &pointer, props);
                let is_empty = field.editor.seat(&seat).range().is_empty();
                let Some(touch) = &mut field.touch else {
                    return Ok(None);
                };
                touch.last = None;
                touch.had_bar = had_bar;
                let does = match is_empty && !touch.is_selecting {
                    true => Does::Caret { was_held: false },
                    false => Does::Move(end),
                };
                self.take_hold(&id, &pointer, does, Grabs::Unknown)?;
                Ok(Some(Handled::Yes))
            }
            _ => {
                let kind = self.finger_event(kind, &id, &seat, props)?;
                Ok(Some(kind.unwrap_or(Handled::No)))
            }
        }
    }

    fn ask_finger(
        &mut self,
        id: &str,
        pointer: &str,
        why: Why,
        (x, y): (f64, f64),
    ) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let Some(seat) = field.touch.as_ref().map(|t| t.seat.clone()) else {
            return Ok(());
        };
        if let Some(finger) = field.finger(pointer) {
            finger.is_asking = true;
            finger.is_late = false;
        }
        let line = format!("{}-line", field.prefix);
        let seq = self.next_hit;
        self.next_hit += 1;
        let asked = Asked::Hit {
            field: id.to_owned(),
            seat,
            pointer: pointer.to_owned(),
            why,
        };
        self.asked.insert(seq, asked);
        let point = [px("client-x", x), px("client-y", y)];
        Emitter::new(&mut self.out).frame(|em| em.request("text-hit", seq, &line, &point))
    }

    /// Someone has tapped something that waits for a click, as it may have been for the window, or to go back.
    pub fn tap_later(&mut self, id: &str, seat: &str, props: &[Prop]) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let at = place(props);
        let pointer = prop(props, "pointer-id").unwrap_or("1");
        field.put_finger(field.root(), seat, pointer, props);
        let count = field.touch.as_mut().map_or(1, |t| {
            t.fingers.clear();
            t.count(at)
        });
        let why = if count < 2 {
            Why::Tap
        } else {
            Why::Taps(count)
        };
        self.ask_finger(id, pointer, why, at)
    }

    /// The compositor has answered.
    pub fn answer(&mut self, asked: Asked, props: &[Prop]) -> io::Result<()> {
        match asked {
            Asked::Hit {
                field,
                seat,
                pointer,
                why,
            } => self.finger_hit(&field, &seat, &pointer, why, props),
            Asked::Caret { field: id, pointer } => {
                let Some(field) = self.fields.get_mut(&id) else {
                    return Ok(());
                };
                let Some(finger) = field.finger(&pointer).filter(|f| f.is_moving()) else {
                    return Ok(());
                };
                let caret = Rect::measured(props).map(|rect| middle(&rect));
                finger.grabs = caret.map_or(Grabs::Here, Grabs::At);
                match finger.at != finger.from {
                    true => self.drag(&id, &pointer),
                    false => Ok(()),
                }
            }
            Asked::Seen { field: id } => {
                let field = self.fields.get_mut(&id);
                if let Some(touch) = field.and_then(|f| f.touch.as_mut()) {
                    touch.seen = Rect::measured(props);
                }
                Ok(())
            }
            Asked::Bar { field, bar, part } => self.bar_measured(&field, bar, part, props),
        }
    }

    fn finger_hit(
        &mut self,
        id: &str,
        seat: &str,
        pointer: &str,
        why: Why,
        props: &[Prop],
    ) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let is_late = field.finger(pointer).is_some_and(|finger| {
            finger.is_asking = false;
            std::mem::take(&mut finger.is_late)
        });
        let index = number(props, "index").unwrap_or(0);
        let target = prop(props, "target");
        let Some(position) = target.and_then(|t| field.position(t, index)) else {
            return Ok(());
        };
        // Either tokens or text can be selected.
        field.tokens.leave();
        let is_upstream = flag(props, "upstream");
        let is_secret = field.is_secret();
        let selection = field.editor.seat(seat).clone();
        let range = selection.range();
        let Some(touch) = field.touch.as_mut().filter(|t| t.seat == seat) else {
            return Ok(());
        };
        match why {
            Why::Tap => {
                let was_new = std::mem::take(&mut field.is_entered);
                let is_on = match range.is_empty() {
                    true => position == selection.head && !was_new,
                    false => range.contains(&position) || position == range.end,
                };
                let had_bar = touch.bar.take().is_some();
                touch.is_shown = true;
                if is_on {
                    self.show_touch(id)?;
                    return if had_bar { Ok(()) } else { self.show_bar(id) };
                }
                touch.moved = Some(End::Head);
                field.editor.put_caret(seat, position, false);
            }
            Why::Taps(count) => {
                field.is_entered = false;
                let range = match is_secret {
                    true => Some(0..field.editor.text().len()),
                    false => {
                        let units = field.editor.units_at(position);
                        units.get(count - 2).or(units.last()).cloned()
                    }
                };
                touch.is_shown = true;
                // All that is selected needn't fit.
                touch.moved = None;
                let range = range.unwrap_or(position..position);
                field.editor.select(seat, range.clone());
                let is_there = touch.finger(pointer).is_some();
                field.moved(seat);
                field.put_upstream(seat, position, false);
                self.update(id, seat, false)?;
                if is_there {
                    let does = Does::Words {
                        from: range,
                        was_held: false,
                    };
                    return self.take_hold(id, pointer, does, Grabs::Here);
                }
                // There may be another tap.
                return self.start_timer(id, "bar", BAR_WAITS);
            }
            Why::Hold => {
                field.is_entered = false;
                let finger = touch.fingers.iter_mut().find(|f| f.pointer == pointer);
                let is_there = finger.is_some();
                if !range.is_empty() && (range.start..=range.end).contains(&position) {
                    touch.is_shown = true;
                    if let Some(finger) = finger {
                        finger.does = Does::Hold;
                        return self.show_touch(id);
                    }
                    return self.show_bar(id);
                }
                let word = match is_secret {
                    true => None,
                    false => field.editor.word_at(position),
                };
                touch.moved = Some(End::Head);
                touch.is_shown = true;
                let does = match word {
                    Some(from) => {
                        field.editor.select(seat, from.clone());
                        Does::Words {
                            from,
                            was_held: true,
                        }
                    }
                    None => {
                        field.editor.put_caret(seat, position, false);
                        Does::Caret { was_held: true }
                    }
                };
                field.magnify(pointer, props);
                field.moved(seat);
                field.put_upstream(seat, position, is_upstream);
                self.update(id, seat, false)?;
                return match is_there {
                    true => self.take_hold(id, pointer, does, Grabs::Here),
                    false => self.show_bar(id),
                };
            }
            Why::Move => {
                let does = field.finger(pointer).map(|f| f.does.clone());
                let (anchor, head) = match does {
                    Some(Does::Caret { .. }) => (position, position),
                    Some(Does::Move(end)) => {
                        let fixed = match end {
                            End::Anchor => selection.head,
                            End::Head => selection.anchor,
                        };
                        // There is always something selected, once there was.
                        let position = match position == fixed && !range.is_empty() {
                            true if end == End::Anchor => selection.anchor,
                            true => selection.head,
                            false => position,
                        };
                        match end {
                            End::Anchor => (position, fixed),
                            End::Head => (fixed, position),
                        }
                    }
                    Some(Does::Words { ref from, .. }) => {
                        let word = field.editor.word_at(position);
                        let word = word.unwrap_or(position..position);
                        match position < from.start {
                            true => (from.end, word.start.min(from.start)),
                            false => (from.start, word.end.max(from.end)),
                        }
                    }
                    // It was lifted.
                    _ => return Ok(()),
                };
                field.magnify(pointer, props);
                let end = match &does {
                    Some(Does::Move(end)) => *end,
                    _ => End::Head,
                };
                if let Some(touch) = &mut field.touch {
                    touch.moved = Some(end);
                }
                field.editor.put_caret(seat, anchor, false);
                field.editor.put_caret(seat, head, true);
            }
        }
        field.moved(seat);
        field.put_upstream(seat, position, is_upstream);
        self.update(id, seat, false)?;
        match is_late {
            true => self.drag(id, pointer),
            false => Ok(()),
        }
    }

    // -- the bar ----------------------------------------------------------------

    /// Show what can be done with what is selected, once it is known where there is space.
    fn show_bar(&mut self, id: &str) -> io::Result<()> {
        self.show_bar_without(id, 0)
    }

    fn show_bar_without(&mut self, id: &str, left_out: usize) -> io::Result<()> {
        let client = self.client.clone();
        let Some(field) = self.fields.get_mut(id).filter(|f| !f.has_no_menu()) else {
            return Ok(());
        };
        let Some(seat) = field.touch.as_ref().map(|t| t.seat.clone()) else {
            return Ok(());
        };
        let range = field.editor.seat(&seat).range();
        let (from, to) = (field.place_of(range.start), field.place_of(range.end));
        let first = self.next_hit;
        self.next_hit += 4;
        if let Some(touch) = &mut field.touch {
            touch.bar = Some(Bar::New(first, Measured::default()));
            touch.left_out = left_out;
            touch.bar_is_for = (range.start, range.end);
            touch.is_shown = true;
        }
        let prefix = field.prefix.clone();
        self.show_touch(id)?;
        let at = |place: Option<(String, usize)>, is_end: bool| {
            let (text, index) = place.unwrap_or_default();
            let mut props = vec![Prop::val("index", index.to_string())];
            props.extend(is_end.then(|| Prop::flag("upstream")));
            (format!("{client}:{text}"), props)
        };
        let asked = [
            (format!("{prefix}-root"), Vec::new()),
            at(from, false),
            at(to, !range.is_empty()),
            (format!("{prefix}-bar"), Vec::new()),
        ];
        Emitter::new(&mut self.out).frame(|em| {
            let mut all = asked.iter().zip(first..);
            all.try_for_each(|((target, props), seq)| em.request("measure", seq, target, props))
        })?;
        for part in 0..4 {
            let asked = Asked::Bar {
                field: id.to_owned(),
                bar: first,
                part,
            };
            self.asked.insert(first + part as u64, asked);
        }
        Ok(())
    }

    fn bar_measured(&mut self, id: &str, bar: u64, part: usize, props: &[Prop]) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let Some(touch) = &mut field.touch else {
            return Ok(());
        };
        let Some(Bar::New(_, measured)) = touch.bar.as_mut().filter(|b| b.is(bar)) else {
            return Ok(());
        };
        measured.0[part] = Some(Rect::measured(props));
        let Measured([Some(seen), Some(from), Some(to), Some(own)]) = measured else {
            return Ok(());
        };
        let (Some(seen), Some(own)) = (*seen, *own) else {
            touch.bar = None;
            return self.show_touch(id);
        };
        let left_out = touch.left_out;
        if own.width + 2.0 * GAP > screen(middle(&seen)).width && left_out < LESS.len() {
            return self.show_bar_without(id, left_out + 1);
        }
        let is_seen = |rect: &Rect| {
            let (x, y) = middle(rect);
            let far = 4.0;
            x >= seen.x - far
                && x <= seen.x + seen.width + far
                && y >= seen.y - far
                && y <= seen.y + seen.height + far
        };
        let ends = [from.filter(is_seen), to.filter(is_seen)];
        // Where one end was scrolled away, all up to the edge is selected.
        let around = match ends {
            [Some(from), Some(to)] => union(&from, &to),
            [Some(one), None] | [None, Some(one)] => one,
            [None, None] => Rect {
                height: 0.0,
                ..seen
            },
        };
        let dot = if touch.bar_is_for.0 == touch.bar_is_for.1 {
            0.0
        } else {
            KNOB
        };
        let (x, y) = bar_place(&around, &seen, (own.width, own.height), dot);
        let writing = touch.writing;
        let range = touch.bar_is_for;
        let end = match ends {
            [Some(rect), _] => Some((rect, range.0, false)),
            [_, Some(rect)] => Some((rect, range.1, range.0 != range.1)),
            _ => None,
        };
        let mut place = vec![px("left", x), px("top", y)];
        if let Some((rect, position, is_end)) = end
            && let Some((text, index)) = field.place_of(position)
        {
            // From where the line ends at that caret, as it follows that
            let from = match writing {
                Writing::Horizontal => (middle(&rect).0, rect.y + rect.height),
                Writing::VerticalRl => (rect.x, middle(&rect).1),
                Writing::VerticalLr => (rect.x + rect.width, middle(&rect).1),
            };
            place = vec![px("left", x - from.0), px("top", y - from.1)];
            place.extend(at_text(text, index, is_end));
        }
        if let Some(touch) = &mut field.touch {
            touch.bar = Some(Bar::Shown(place));
        }
        self.show_touch(id)
    }

    /// Something in the bar was chosen.
    pub fn bar_event(
        &mut self,
        kind: &EventKind,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<Handled>> {
        let Some((id, name)) = self.touch_part(part, "-bar-") else {
            return Ok(None);
        };
        let Some((name, _, verb)) = ITEMS.iter().find(|(n, ..)| *n == name) else {
            return Ok(None);
        };
        let Some(field) = self.fields.get_mut(&id) else {
            return Ok(None);
        };
        let Some(touch) = &mut field.touch else {
            return Ok(Some(Handled::No));
        };
        let seat = touch.seat.clone();
        let is_own = prop(props, "seat").is_none_or(|s| s == seat) && !flag(props, "tap");
        if *kind != EventKind::Click || !is_own {
            return Ok(Some(Handled::No));
        }
        touch.bar = None;
        touch.moved = Some(End::Head);
        let Some(verb) = verb else {
            let (x, y) = place(props);
            self.open_menu(&id, &seat, &[px("x", x), px("y", y)])?;
            self.show_touch(&id)?;
            return Ok(Some(Handled::Yes));
        };
        if *name == "all" {
            touch.moved = None;
        }
        let old = field.editor.snapshot();
        self.perform(*verb, &id, &seat, None)?;
        self.update(&id, &seat, false)?;
        self.report(&id, &seat, old, false)?;
        if *name == "all" {
            self.show_bar(&id)?;
        }
        Ok(Some(Handled::Yes))
    }

    fn bar_piece(&self, field: &Field, touch: &Touch, place: Option<&Vec<Prop>>) -> Option<Piece> {
        let selection = field.editor.seats.get(&touch.seat)?;
        let range = selection.range();
        let length = field.editor.text().len();
        let can_change = !field.editor.is_read_only;
        let can_paste = self.clipboards.contains_key(&(touch.seat.clone(), false));
        let has_some = !range.is_empty() && !field.is_secret();
        let prefix = format!("{}-bar", field.prefix);
        let left_out = &LESS[..touch.left_out];
        let items = ITEMS.iter().filter(|(name, ..)| !left_out.contains(name));
        let items = items.filter(|(name, ..)| match *name {
            "cut" => can_change && has_some,
            "copy" => has_some,
            "paste" => can_change && can_paste,
            "all" => range != (0..length),
            "deselect" => !range.is_empty(),
            _ => true,
        });
        let items = items.map(|(name, label, verb)| {
            let id = format!("{prefix}-{name}");
            let inside = match verb {
                Some(_) => Piece::new(
                    "text",
                    format!("{id}-text"),
                    vec![
                        Prop::val("content", tr_now!(label)),
                        Prop::val(
                            "class",
                            "text-sm skin-menu-item-label whitespace-nowrap select-none",
                        ),
                    ],
                    Vec::new(),
                ),
                None => Piece::new(
                    "icon",
                    format!("{id}-icon"),
                    vec![
                        Prop::val("name", "sf:ellipsis fd:view-more-symbolic"),
                        Prop::val("size", "16"),
                    ],
                    Vec::new(),
                ),
            };
            let props = vec![
                Prop::val(
                    "class",
                    "flex items-center justify-center shrink-0 block-9 px-3 skin-menu-item \
                     active:skin-menu-item-active",
                ),
                Prop::val("events", "click"),
                Prop::val("role", "button"),
                Prop::val("aria-label", tr_now!(label)),
            ];
            Piece::new("view", id, props, vec![inside])
        });
        let items = items.collect();
        let class = "dir-auto flow-auto flex flex-row items-center skin-menu";
        let inner = Piece::new(
            "view",
            format!("{prefix}-items"),
            vec![Prop::val("class", class), Prop::val("role", "toolbar")],
            items,
        );
        let mut props = vec![
            Prop::val("order", BAR_ORDER),
            Prop::val(
                "accent-from",
                format!("{}:{}-root", self.client, field.prefix),
            ),
        ];
        match place {
            Some(place) => {
                props.push(Prop::val("class", "absolute"));
                props.extend(place.iter().cloned());
            }
            None => {
                props.push(Prop::val("class", "absolute opacity-0 pointer-events-none"));
                props.extend([px("left", 0.0), px("top", 0.0)]);
            }
        }
        Some(Piece::new("view", prefix, props, vec![inner]))
    }

    // -- what one sees -----------------------------------------------------------

    /// Draw grips, the magnifying glass and the bar as they should be now.
    pub fn show_touch(&mut self, id: &str) -> io::Result<()> {
        let Some(field) = self.fields.get_mut(id) else {
            return Ok(());
        };
        let Some(touch) = &mut field.touch else {
            return Ok(());
        };
        let selection = field.editor.seats.get(&touch.seat).cloned();
        // It is about something else by now.
        let now = selection.as_ref().map(|s| (s.range().start, s.range().end));
        if touch.bar.is_some() && now != Some(touch.bar_is_for) {
            touch.bar = None;
        }
        let field = &self.fields[id];
        let Some(touch) = &field.touch else {
            return Ok(());
        };
        let is_here = field.has(&touch.seat) && !field.is_native() && !field.is_disabled();
        let mut wanted = Vec::new();
        if let Some(selection) = selection.filter(|s| is_here && s.composition.is_none())
            && touch.is_shown
        {
            wanted.extend(self.grips(field, touch, &selection));
            wanted.extend(match &touch.bar {
                Some(Bar::New(..)) => self.bar_piece(field, touch, None),
                Some(Bar::Shown(place)) => self.bar_piece(field, touch, Some(place)),
                None => None,
            });
            wanted.extend(field.loupe_piece(touch));
        }
        let seat = Some(touch.seat.clone()).filter(|_| is_here && touch.is_shown);
        self.draw_for(id, seat)?;
        let Some(touch) = self.fields.get(id).and_then(|f| f.touch.as_ref()) else {
            return Ok(());
        };
        let old = &touch.drawn;
        if *old == wanted {
            return Ok(());
        }
        let find = |all: &[Piece], id: &str| all.iter().position(|p| p.id == id);
        Emitter::new(&mut self.out).frame(|em| {
            for piece in old.iter().filter(|p| find(&wanted, &p.id).is_none()) {
                em.destroy(piece.kind, &piece.id)?;
            }
            for piece in &wanted {
                match find(old, &piece.id) {
                    Some(i) => piece.change(&old[i], em)?,
                    None => piece.make(em)?,
                }
            }
            Ok(())
        })?;
        if let Some(touch) = self.fields.get_mut(id).and_then(|f| f.touch.as_mut()) {
            touch.drawn = wanted;
        }
        Ok(())
    }

    fn grips(
        &self,
        field: &Field,
        touch: &Touch,
        selection: &crate::edit::Selection,
    ) -> Vec<Piece> {
        let range = selection.range();
        let (prefix, writing) = (&field.prefix, touch.writing);
        if range.is_empty() {
            // Nobody types there, so there is no caret to see either.
            if field.editor.is_read_only && !touch.fingers.iter().any(Finger::is_moving) {
                return Vec::new();
            }
            let Some((text, index)) = field.place_of(selection.head) else {
                return Vec::new();
            };
            let is_upstream = field.is_upstream(&touch.seat, selection.head);
            let at = at_text(text, index, is_upstream);
            return vec![grip(
                prefix,
                &self.client,
                End::Head,
                at.to_vec(),
                writing,
                None,
            )];
        }
        let ends = [(End::Anchor, selection.anchor), (End::Head, selection.head)];
        let grips = ends.into_iter().filter_map(|(end, position)| {
            let is_start = position == range.start;
            let (id, index) = field.place_of(position)?;
            let at = at_text(id, index, !is_start).to_vec();
            Some(grip(prefix, &self.client, end, at, writing, Some(is_start)))
        });
        grips.collect()
    }

    /// The caret and what is selected look different while someone uses fingers.
    fn draw_for(&mut self, id: &str, seat: Option<String>) -> io::Result<()> {
        let field = self.fields.get_mut(id).filter(|f| f.touched_by != seat);
        let Some(field) = field else {
            return Ok(());
        };
        field.touched_by = seat;
        Emitter::new(&mut self.out).frame(|em| field.update(em))
    }

    /// Something else than a finger is used, or nobody is there any more.
    pub fn end_touch(&mut self, id: &str) -> io::Result<()> {
        self.remove_touch(id)?;
        self.draw_for(id, None)
    }

    /// The same for a field that is gone
    pub fn remove_touch(&mut self, id: &str) -> io::Result<()> {
        let Some(touch) = self.fields.get_mut(id).and_then(|f| f.touch.take()) else {
            return Ok(());
        };
        if touch.drawn.is_empty() {
            return Ok(());
        }
        Emitter::new(&mut self.out).frame(|em| {
            let mut drawn = touch.drawn.iter();
            drawn.try_for_each(|piece| em.destroy(piece.kind, &piece.id))
        })
    }

    // -- timers ------------------------------------------------------------------

    fn start_timer(&mut self, id: &str, name: &str, delay: &str) -> io::Result<()> {
        let Some(field) = self.fields.get(id) else {
            return Ok(());
        };
        let timer = format!("{}-timer-{name}", field.prefix);
        Emitter::new(&mut self.out)
            .frame(|em| em.upsert("timer", &timer, &[Prop::val("delay", delay)]))
    }

    fn stop_timer(&mut self, id: &str, name: &str) -> io::Result<()> {
        let Some(field) = self.fields.get(id) else {
            return Ok(());
        };
        let timer = format!("{}-timer-{name}", field.prefix);
        Emitter::new(&mut self.out).frame(|em| em.destroy("timer", &timer))
    }

    /// Returns whether it was one of ours.
    pub fn timer_event(&mut self, part: &str) -> io::Result<bool> {
        let Some((id, name)) = self.touch_part(part, "-timer-") else {
            return Ok(false);
        };
        let touch = self.fields.get(&id).and_then(|f| f.touch.as_ref());
        let fingers = touch.map(|t| t.fingers.clone()).unwrap_or_default();
        let mut moving = fingers.iter().filter(|f| f.is_moving());
        match name.as_str() {
            "bar" if moving.next().is_none() && touch.is_some() => self.show_bar(&id)?,
            "scroll" => {
                for finger in moving {
                    self.drag(&id, &finger.pointer)?;
                }
            }
            _ => {}
        }
        Ok(true)
    }

    /// The field that one of these is for, and its name
    fn touch_part(&self, part: &str, between: &str) -> Option<(String, String)> {
        let part = part.split_once(':').map_or(part, |(_, id)| id);
        let (prefix, name) = part.rsplit_once(between)?;
        Some((self.prefixes.get(prefix)?.clone(), name.to_owned()))
    }
}

fn at_text(text: String, index: usize, is_upstream: bool) -> [Prop; 3] {
    let is_upstream = if is_upstream { "true" } else { "false" };
    [
        Prop::val("at-text", text),
        Prop::val("at-index", index.to_string()),
        Prop::val("at-upstream", is_upstream),
    ]
}

fn union(a: &Rect, b: &Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}
