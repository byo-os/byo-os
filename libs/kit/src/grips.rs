//! What one sees while fingers select text: grips at both ends, a magnifying glass, and a bar with what can be done.
//!
//! The text daemon has them in fields, and the browser on pages, so that they are the same everywhere. What fingers do with
//! them is up to those.

use std::f64::consts::FRAC_1_SQRT_2;
use std::io::{self, Write};

use byo::Prop;
use byo::emitter::Emitter;

use crate::device;
use crate::floating::Rect;
use crate::mirror::Writing;

/// A view for a finger, and what one sees of it
pub const TOUCHED: f64 = 44.0;
pub const KNOB: f64 = 20.0;

/// How large the magnifying glass is along a line and across, and how much larger things are in it
const LOUPE: (f64, f64) = (112.0, 38.0);
pub const LARGER: f64 = 1.25;
const INSET: f64 = 4.0;

/// Between the text and what is next to it
pub const GAP: f64 = 10.0;

/// Above windows and panels, below the keyboard on the screen and menus
const ORDER: &str = "893000";
const BAR_ORDER: &str = "893001";
const LOUPE_ORDER: &str = "893002";

/// What a grip has to hear
const EVENTS: &str =
    "pointerdown verbose,pointermove verbose,pointerup verbose,pointercancel verbose";

/// An object, and what is in it
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub kind: &'static str,
    pub id: String,
    pub props: Vec<Prop>,
    pub inside: Vec<Piece>,
}

impl Piece {
    pub fn new(kind: &'static str, id: String, props: Vec<Prop>, inside: Vec<Piece>) -> Self {
        Self {
            kind,
            id,
            props,
            inside,
        }
    }

    pub fn make<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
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

/// Have `new` there instead of `old`, in the same place.
pub fn replace<W: Write>(old: &[Piece], new: &[Piece], em: &mut Emitter<W>) -> io::Result<()> {
    let find = |all: &[Piece], id: &str| all.iter().position(|p| p.id == id);
    for piece in old.iter().filter(|p| find(new, &p.id).is_none()) {
        em.destroy(piece.kind, &piece.id)?;
    }
    for piece in new {
        match find(old, &piece.id) {
            Some(i) => piece.change(&old[i], em)?,
            None => piece.make(em)?,
        }
    }
    Ok(())
}

pub fn middle(rect: &Rect) -> (f64, f64) {
    (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

pub fn px(name: &str, value: f64) -> Prop {
    Prop::val(name.to_owned(), format!("{value:.1}"))
}

/// The smallest one with both in it
pub fn union(a: &Rect, b: &Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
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

/// The way from the end of a line at a caret to the knob of the grip, as signs along x and y. `is_start` is about what one reads
/// first, and `is_rtl` about the letter there.
pub fn way_of(writing: Writing, is_start: bool, is_rtl: bool) -> (f64, f64) {
    let along = if is_start != is_rtl { -1.0 } else { 1.0 };
    match writing {
        Writing::Horizontal => (along, 1.0),
        // The next line is at the left.
        Writing::VerticalRl => (-1.0, along),
        Writing::VerticalLr => (1.0, along),
    }
}

/// The corner of a knob that is at the text, as classes have it
fn corner((x, y): (f64, f64)) -> &'static str {
    match (x > 0.0, y > 0.0) {
        (true, true) => "tl",
        (false, true) => "tr",
        (true, false) => "bl",
        (false, false) => "br",
    }
}

/// Where the end of the line is at a caret
pub enum At {
    /// The compositor keeps it there, see “At a caret” in `TEXT.md`.
    Text([Prop; 3]),
    /// A point of what it is in
    Point(f64, f64),
}

/// A knob that a finger can move, at a caret. `way` is that to its middle, if it is for one end of something.
pub fn grip(id: String, at: At, way: Option<(f64, f64)>, writing: Writing) -> Piece {
    // From the caret to the middle of the knob
    let (by, shape) = match way {
        Some((x, y)) => (
            (x * KNOB / 2.0, y * KNOB / 2.0),
            format!("rounded-{}-none", corner((x, y))),
        ),
        // Like a drop, whose tip is turned to the text
        None => {
            let far = KNOB * FRAC_1_SQRT_2 + 1.0;
            match writing {
                Writing::Horizontal => ((0.0, far), "rounded-tl-none rotate-45".to_owned()),
                Writing::VerticalRl => ((-far, 0.0), "rounded-tr-none rotate-45".to_owned()),
                Writing::VerticalLr => ((far, 0.0), "rounded-bl-none rotate-45".to_owned()),
            }
        }
    };
    // It shouldn't take presses from the text, so more of it is at the other side of the knob.
    let out = |by: f64| by + by.signum() * 6.0 * f64::from(u8::from(by != 0.0));
    let corner = (out(by.0) - TOUCHED / 2.0, out(by.1) - TOUCHED / 2.0);
    let (from, at) = match at {
        At::Text(props) => ((0.0, 0.0), props.to_vec()),
        At::Point(x, y) => ((x, y), Vec::new()),
    };
    let mut props = vec![
        Prop::val("class", "absolute"),
        px("left", from.0 + corner.0),
        px("top", from.1 + corner.1),
        px("width", TOUCHED),
        px("height", TOUCHED),
        Prop::val("order", ORDER),
        Prop::val("touch-action", "none"),
        Prop::val("events", EVENTS),
        Prop::val("aria-hidden", "true"),
    ];
    props.extend(at);
    let knob = vec![
        Prop::val(
            "class",
            format!("absolute rounded-full skin-text-grip {shape}"),
        ),
        px("left", by.0 - KNOB / 2.0 - corner.0),
        px("top", by.1 - KNOB / 2.0 - corner.1),
        px("width", KNOB),
        px("height", KNOB),
    ];
    let knob = Piece::new("view", format!("{id}-knob"), knob, Vec::new());
    Piece::new("view", id, props, vec![knob])
}

/// How large what one sees in the magnifying glass is, before it is made larger
pub fn loupe_size(writing: Writing) -> (f64, f64) {
    let (width, height) = match writing.is_vertical() {
        true => (LOUPE.1, LOUPE.0),
        false => LOUPE,
    };
    (width - 2.0 * INSET, height - 2.0 * INSET)
}

/// A magnifying glass for what is at a caret, which has to be in the middle of `page`, see [`loupe_size`].
pub fn loupe(id: String, writing: Writing, caret: &Rect, finger: (f64, f64), page: Piece) -> Piece {
    let inner = loupe_size(writing);
    let (width, height) = (inner.0 + 2.0 * INSET, inner.1 + 2.0 * INSET);
    let size = (width * LARGER, height * LARGER);
    let (x, y) = beside(writing, caret, finger, size);
    // Views are cut off at a rectangle, so nothing may get to the round corners.
    let inner = vec![
        Prop::val("class", "absolute overflow-clip"),
        px("left", INSET),
        px("top", INSET),
        px("width", inner.0),
        px("height", inner.1),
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
    Piece::new("view", id, glass, vec![inner])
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

/// A place for the bar around what is selected: above, or else below the grips, or else on it. `seen` is the part of all
/// of the text that one sees.
pub fn bar_place(around: &Rect, seen: &Rect, size: (f64, f64)) -> (f64, f64) {
    let screen = screen(middle(around));
    let x = within(
        middle(around).0 - size.0 / 2.0,
        size.0,
        screen.x,
        screen.width,
    );
    let above = around.y - GAP - size.1;
    if above >= screen.y + GAP / 2.0 {
        return (x, above);
    }
    let below = around.y + around.height + KNOB * 1.5 + GAP;
    if below + size.1 + GAP <= screen.y + screen.height {
        return (x, below);
    }
    let middle = middle(seen).1 - size.1 / 2.0;
    (x, within(middle, size.1, screen.y, screen.height))
}

/// Something in the bar
pub struct Item<'a> {
    pub name: &'a str,
    pub label: &'a str,
    /// The last one only has a sign, and shows the menu with everything.
    pub is_more: bool,
}

/// The bar with what can be done. Each thing in it is called `<id>-<name>`, and gets `!click`. Without a place, nobody sees it
/// yet, as one has to know how large it is. `events` are for the whole bar.
pub fn bar<'a>(
    id: String,
    items: impl IntoIterator<Item = Item<'a>>,
    place: Option<&[Prop]>,
    events: Option<&str>,
) -> Piece {
    let items = items.into_iter().map(|item| {
        let id = format!("{id}-{}", item.name);
        let inside = match item.is_more {
            false => Piece::new(
                "text",
                format!("{id}-text"),
                vec![
                    Prop::val("content", item.label.to_owned()),
                    Prop::val(
                        "class",
                        "text-sm skin-menu-item-label whitespace-nowrap select-none",
                    ),
                ],
                Vec::new(),
            ),
            true => Piece::new(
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
            Prop::val("aria-label", item.label.to_owned()),
        ];
        Piece::new("view", id, props, vec![inside])
    });
    let class = "dir-auto flow-auto flex flex-row items-center skin-menu";
    let inner = Piece::new(
        "view",
        format!("{id}-items"),
        vec![Prop::val("class", class), Prop::val("role", "toolbar")],
        items.collect(),
    );
    let mut props = vec![Prop::val("order", BAR_ORDER)];
    props.extend(events.map(|events| Prop::val("events", events.to_owned())));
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
    Piece::new("view", id, props, vec![inner])
}
