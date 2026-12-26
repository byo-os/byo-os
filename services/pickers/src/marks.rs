//! What someone has drawn on a page. Lengths are in its own units: pixels of a picture, or 1/96 inch.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use byo::Command;
use byo::parser::parse;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};

use crate::color::Color;
use crate::letters;

/// More than anyone draws, but few enough for a broken file to do no harm
const MOST_MARKS: usize = 10_000;
const MOST_POINTS: usize = 100_000;

/// How wide a note is, and the space around its text, for letters of one unit
pub const NOTE: f64 = 14.0;
pub const NOTE_SPACE: f64 = 0.7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Pen,
    /// Wide, and one sees through it
    Marker,
    Line,
    Arrow,
    Rect,
    Oval,
    Text,
    /// Text on a yellow paper
    Note,
    /// A number in a circle
    Number,
    /// What is below can't be recognized any more
    Blur,
    Pixels,
    /// Nothing of what is below is left
    Cover,
    Signature,
}

pub const KINDS: [(Kind, &str); 13] = [
    (Kind::Pen, "pen"),
    (Kind::Marker, "marker"),
    (Kind::Line, "line"),
    (Kind::Arrow, "arrow"),
    (Kind::Rect, "rect"),
    (Kind::Oval, "oval"),
    (Kind::Text, "text"),
    (Kind::Note, "note"),
    (Kind::Number, "number"),
    (Kind::Blur, "blur"),
    (Kind::Pixels, "pixels"),
    (Kind::Cover, "cover"),
    (Kind::Signature, "signature"),
];

impl Kind {
    pub fn parse(name: &str) -> Option<Self> {
        KINDS.iter().find(|(_, n)| *n == name).map(|k| k.0)
    }

    pub fn name(self) -> &'static str {
        KINDS.iter().find(|(k, _)| *k == self).map_or("", |k| k.1)
    }

    /// It removes what is below it.
    pub fn hides(self) -> bool {
        matches!(self, Self::Blur | Self::Pixels | Self::Cover)
    }

    /// It is between two corners.
    pub fn is_box(self) -> bool {
        self.hides() || matches!(self, Self::Rect | Self::Oval)
    }

    pub fn is_stroke(self) -> bool {
        matches!(self, Self::Pen | Self::Marker | Self::Signature)
    }

    pub fn has_text(self) -> bool {
        matches!(self, Self::Text | Self::Note)
    }

    /// It has two ends.
    pub fn is_line(self) -> bool {
        matches!(self, Self::Line | Self::Arrow)
    }
}

/// A place, and how hard the pen was pressed there, where 1 is the usual
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
    pub press: f64,
}

impl Spot {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y, press: 1.0 }
    }

    pub fn distance(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

/// Left, top, width and height
pub type Rect = [f64; 4];

#[derive(Debug, Clone)]
pub struct Mark {
    /// Only as long as this program runs
    pub number: u64,
    pub kind: Kind,
    /// Those of a pen. Everything else has one, with its two corners or ends, or with its place.
    pub strokes: Vec<Vec<Spot>>,
    pub color: Color,
    /// How wide lines are, or how large letters are
    pub width: f64,
    pub is_filled: bool,
    pub text: String,
}

impl PartialEq for Mark {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.strokes == other.strokes
            && self.color == other.color
            && self.width == other.width
            && self.is_filled == other.is_filled
            && self.text == other.text
    }
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// The rectangle around two points
pub fn between(a: Spot, b: Spot) -> Rect {
    [
        a.x.min(b.x),
        a.y.min(b.y),
        (a.x - b.x).abs(),
        (a.y - b.y).abs(),
    ]
}

fn distance_to_line(at: Spot, a: Spot, b: Spot) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length = dx * dx + dy * dy;
    let along = match length > 0.0 {
        true => (((at.x - a.x) * dx + (at.y - a.y) * dy) / length).clamp(0.0, 1.0),
        false => 0.0,
    };
    at.distance(Spot::new(a.x + dx * along, a.y + dy * along))
}

impl Mark {
    pub fn new(kind: Kind, strokes: Vec<Vec<Spot>>, color: Color, width: f64) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            kind,
            strokes,
            color,
            width,
            is_filled: false,
            text: String::new(),
        }
    }

    fn spots(&self) -> impl Iterator<Item = &Spot> {
        self.strokes.iter().flatten()
    }

    pub fn first(&self) -> Spot {
        self.spots().next().copied().unwrap_or(Spot::new(0.0, 0.0))
    }

    pub fn last(&self) -> Spot {
        self.spots().last().copied().unwrap_or(Spot::new(0.0, 0.0))
    }

    /// The rectangle around its points, without how wide the lines are
    pub fn frame(&self) -> Rect {
        let first = self.first();
        match self.kind {
            Kind::Text => {
                let (width, height) = letters::size(&self.text, self.width, None);
                [first.x, first.y, width.max(self.width * 0.5), height]
            }
            Kind::Note => {
                let space = self.width * NOTE_SPACE * 2.0;
                let inside = self.width * NOTE;
                let (_, height) = letters::size(&self.text, self.width, Some(inside));
                [first.x, first.y, inside + space, height + space]
            }
            Kind::Number => {
                let size = self.width * 1.9;
                [first.x - size / 2.0, first.y - size / 2.0, size, size]
            }
            _ => {
                let edges = self.spots().fold(
                    [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
                    |[l, t, r, b], s| [l.min(s.x), t.min(s.y), r.max(s.x), b.max(s.y)],
                );
                let [left, top, right, bottom] = edges;
                match left <= right {
                    true => [left, top, right - left, bottom - top],
                    false => [0.0; 4],
                }
            }
        }
    }

    /// Everything that is drawn is in this.
    pub fn bounds(&self) -> Rect {
        let more = match self.kind {
            Kind::Arrow => self.width * 3.0,
            Kind::Number | Kind::Note | Kind::Text => self.width * 0.25,
            _ if self.kind.hides() => 0.0,
            // A pen that is pressed hard draws wider lines.
            Kind::Pen | Kind::Signature => self.width * 1.2,
            _ => self.width * 0.6,
        };
        let [left, top, width, height] = self.frame();
        [
            left - more,
            top - more,
            width + 2.0 * more,
            height + 2.0 * more,
        ]
    }

    /// Whether a point is on it, or at most `near` from it
    pub fn is_at(&self, at: Spot, near: f64) -> bool {
        let near_line = near + self.width / 2.0;
        let [left, top, width, height] = self.frame();
        let is_inside = (left - near..=left + width + near).contains(&at.x)
            && (top - near..=top + height + near).contains(&at.y);
        if self.kind.is_stroke() || self.kind.is_line() {
            let is_on = |stroke: &Vec<Spot>| match &stroke[..] {
                [one] => one.distance(at) <= near_line,
                spots => spots
                    .windows(2)
                    .any(|w| distance_to_line(at, w[0], w[1]) <= near_line),
            };
            return self.strokes.iter().any(is_on);
        }
        // One can't grab the empty space in a frame, as something else may be there.
        if matches!(self.kind, Kind::Rect | Kind::Oval) && !self.is_filled {
            let is_deep = at.x > left + near_line
                && at.x < left + width - near_line
                && at.y > top + near_line
                && at.y < top + height - near_line;
            return is_inside && !is_deep;
        }
        is_inside
    }

    pub fn shift(&mut self, x: f64, y: f64) {
        for spot in self.strokes.iter_mut().flatten() {
            spot.x += x;
            spot.y += y;
        }
    }

    /// Fit it into another frame.
    pub fn fit_into(&mut self, from: Rect, to: Rect) {
        let scale = |from: f64, to: f64| if from > 0.0 { to / from } else { 1.0 };
        let (across, down) = (scale(from[2], to[2]), scale(from[3], to[3]));
        for spot in self.strokes.iter_mut().flatten() {
            spot.x = to[0] + (spot.x - from[0]) * across;
            spot.y = to[1] + (spot.y - from[1]) * down;
        }
        if self.kind.has_text() || self.kind == Kind::Number {
            // Letters keep their shape.
            self.width = (self.width * down).max(1.0);
            let [left, top, ..] = self.frame();
            self.shift(to[0] - left, to[1] - top);
        }
    }

    fn write(&self, page: &mut Page) {
        let spot = |s: &Spot| match s.press == 1.0 {
            true => format!("{},{}", round(s.x), round(s.y)),
            false => format!("{},{},{}", round(s.x), round(s.y), round(s.press)),
        };
        let strokes = self.strokes.iter();
        let strokes = strokes.map(|s| s.iter().map(spot).collect::<Vec<_>>().join(" "));
        let mut props = vec![
            val("at", strokes.collect::<Vec<_>>().join(";")),
            val("color", self.color.hex()),
            val("width", round(self.width).to_string()),
        ];
        props.extend(self.is_filled.then(|| flag("fill")));
        props.extend((!self.text.is_empty()).then(|| val("text", &*self.text)));
        page.put(self.kind.name(), "_", &props);
    }

    fn read(kind: &str, props: &[byo::Prop]) -> Option<Self> {
        let kind = Kind::parse(kind)?;
        let mut count = 0;
        let mut strokes = Vec::new();
        for stroke in get(props, "at")?.split(';') {
            let mut spots = Vec::new();
            for spot in stroke.split_whitespace() {
                let parts: Vec<f64> = spot.split(',').map_while(|n| n.parse().ok()).collect();
                let (&x, &y) = (parts.first()?, parts.get(1)?);
                let press = parts.get(2).copied().unwrap_or(1.0);
                let is_sane = [x, y, press].iter().all(|n| n.abs() < 1e6);
                count += 1;
                if !is_sane || count > MOST_POINTS {
                    return None;
                }
                spots.push(Spot { x, y, press });
            }
            if !spots.is_empty() {
                strokes.push(spots);
            }
        }
        let is_whole = match kind {
            _ if kind.is_box() || kind.is_line() => strokes.first()?.len() == 2,
            _ => !strokes.is_empty(),
        };
        let color = get(props, "color").and_then(Color::parse);
        let width = number(props, "width").filter(|w| (0.0..1e4).contains(w));
        let mark = Self {
            is_filled: has(props, "fill"),
            text: get(props, "text").unwrap_or_default().to_owned(),
            ..Self::new(
                kind,
                strokes,
                color.unwrap_or(Color::BLACK),
                width.unwrap_or(2.0),
            )
        };
        is_whole.then_some(mark)
    }
}

/// The marks of a page as text, in the order that they are drawn in, which [`read`] understands
pub fn write(number: u32, marks: &[Mark]) -> String {
    let mut page = Page::new(());
    page.put("page", "_", &[val("number", number.to_string())]);
    marks.iter().for_each(|m| m.write(&mut page));
    String::from_utf8_lossy(&page.commands).trim().to_owned()
}

/// A single one, without the page
pub fn write_one(mark: &Mark) -> String {
    let mut page = Page::new(());
    mark.write(&mut page);
    String::from_utf8_lossy(&page.commands).trim().to_owned()
}

/// By page. Texts of several pages can simply be put behind each other. What makes no sense is left out.
pub fn read(text: &str) -> BTreeMap<u32, Vec<Mark>> {
    let mut pages: BTreeMap<u32, Vec<Mark>> = BTreeMap::new();
    let mut page = 1;
    let Ok(commands) = parse(text) else {
        return pages;
    };
    for command in commands {
        let Command::Upsert { kind, props, .. } = command else {
            continue;
        };
        if &*kind == "page" {
            page = number(&props, "number").map_or(1, |n| (n as u32).max(1));
            // Also one without any marks counts, as there may have been some.
            pages.insert(page, Vec::new());
        } else if let Some(mark) = Mark::read(&kind, &props) {
            let marks = pages.entry(page).or_default();
            if marks.len() < MOST_MARKS {
                marks.push(mark);
            }
        }
    }
    pages
}

/// What was done, to undo it
#[derive(Default)]
pub struct History {
    before: Vec<Vec<Mark>>,
    after: Vec<Vec<Mark>>,
    /// What could be done again before the last change
    spare: Vec<Vec<Mark>>,
}

impl History {
    const MOST: usize = 200;

    /// Before something changes
    pub fn note(&mut self, now: &[Mark]) {
        self.spare = std::mem::take(&mut self.after);
        self.before.push(now.to_vec());
        if self.before.len() > Self::MOST {
            self.before.remove(0);
        }
    }

    /// Whether it didn't change after all, so that there is nothing to undo
    pub fn forget(&mut self, now: &[Mark]) -> bool {
        let is_same = self.before.last().is_some_and(|b| b == now);
        if is_same {
            self.before.pop();
            self.after = std::mem::take(&mut self.spare);
        }
        is_same
    }

    pub fn undo(&mut self, now: &mut Vec<Mark>) -> bool {
        let Some(before) = self.before.pop() else {
            return false;
        };
        self.after.push(std::mem::replace(now, before));
        true
    }

    pub fn redo(&mut self, now: &mut Vec<Mark>) -> bool {
        let Some(after) = self.after.pop() else {
            return false;
        };
        self.before.push(std::mem::replace(now, after));
        true
    }

    pub fn can(&self) -> (bool, bool) {
        (!self.before.is_empty(), !self.after.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(kind: Kind, spots: &[(f64, f64)]) -> Mark {
        let spots = spots.iter().map(|(x, y)| Spot::new(*x, *y)).collect();
        Mark::new(kind, vec![spots], Color::BLACK, 2.0)
    }

    #[test]
    fn there_and_back() {
        let mut pen = mark(Kind::Pen, &[(1.0, 2.5), (-3.0, 4.0)]);
        pen.strokes[0][1].press = 0.5;
        pen.strokes.push(vec![Spot::new(9.0, 9.0)]);
        let mut text = mark(Kind::Text, &[(5.0, 5.0)]);
        text.text = "“a\" 'b'\n} +page _ \\ \u{1b}\\".into();
        text.color = Color::parse("#ff000080").unwrap();
        let mut oval = mark(Kind::Oval, &[(5.0, 5.0), (1.0, 1.0)]);
        oval.is_filled = true;
        let marks = vec![pen, text, oval];
        let data = write(3, &marks);
        assert!(!data.contains('\u{1b}'));
        let both = format!("{data}\n{}", write(5, &[]));
        let pages = read(&both);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[&3], marks);
        assert!(pages[&5].is_empty());
    }

    #[test]
    fn broken_ones_are_left_out() {
        let odd = "+line _ at='1,2' +rect _ +pen _ at='1' +what _ at='1,2' +pen _ at='1,NaN' \
                   +pen _ at='1e9,1' +pen _ at='1,2'";
        assert_eq!(read(odd)[&1].len(), 1);
        assert!(read("+pen {").is_empty());
        assert!(read("").is_empty());
    }

    #[test]
    fn where_one_can_grab_them() {
        let line = mark(Kind::Line, &[(0.0, 0.0), (100.0, 100.0)]);
        assert!(line.is_at(Spot::new(50.0, 52.0), 2.0));
        assert!(!line.is_at(Spot::new(90.0, 10.0), 2.0));
        let mut frame = mark(Kind::Rect, &[(100.0, 100.0), (0.0, 0.0)]);
        assert!(frame.is_at(Spot::new(0.0, 50.0), 2.0));
        assert!(!frame.is_at(Spot::new(50.0, 50.0), 2.0));
        frame.is_filled = true;
        assert!(frame.is_at(Spot::new(50.0, 50.0), 2.0));
        let dot = mark(Kind::Pen, &[(5.0, 5.0)]);
        assert!(dot.is_at(Spot::new(6.0, 5.0), 1.0));
    }

    #[test]
    fn other_sizes() {
        let mut pen = mark(Kind::Pen, &[(10.0, 10.0), (20.0, 30.0)]);
        pen.fit_into(pen.frame(), [0.0, 0.0, 100.0, 10.0]);
        assert_eq!(pen.frame(), [0.0, 0.0, 100.0, 10.0]);
        // A line that is straight has no height, which stays that way.
        let mut flat = mark(Kind::Line, &[(0.0, 5.0), (10.0, 5.0)]);
        flat.fit_into(flat.frame(), [0.0, 5.0, 20.0, 40.0]);
        assert_eq!(flat.frame(), [0.0, 5.0, 20.0, 0.0]);
        let mut number = mark(Kind::Number, &[(50.0, 50.0)]);
        number.fit_into(number.frame(), [0.0, 0.0, 7.6, 7.6]);
        assert!((number.width - 4.0).abs() < 1e-9);
        assert!(number.frame()[0].abs() < 1e-9);
    }

    #[test]
    fn undoing() {
        let mut history = History::default();
        let mut marks = Vec::new();
        history.note(&marks);
        marks.push(mark(Kind::Pen, &[(1.0, 1.0)]));
        history.note(&marks);
        assert!(history.forget(&marks) && !history.forget(&marks));
        assert_eq!(history.can(), (true, false));
        assert!(history.undo(&mut marks) && marks.is_empty());
        assert!(!history.undo(&mut marks));
        assert!(history.redo(&mut marks) && marks.len() == 1);
        assert!(history.undo(&mut marks));
        history.note(&marks);
        // Only pressing something doesn't take that away.
        assert!(history.forget(&marks));
        assert_eq!(history.can(), (false, true));
        history.note(&marks);
        assert!(!history.redo(&mut marks));
    }
}
