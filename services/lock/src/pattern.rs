//! A pattern: nine dots, and a line that someone draws through some of them.

use byo_kit::tr;
use std::fmt::Write as _;

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, number};

use crate::talk::Secret;

/// How long each side is
pub const SIDE: f64 = 246.0;
const CELL: f64 = SIDE / 3.0;
/// How close to the middle of a dot one has to get. There has to be space to pass between two.
const NEAR: f64 = CELL * 0.34;
/// What a finger covers between two events is looked at in steps of this.
const STEP: f64 = 4.0;
const LINE: f64 = 6.0;

/// What someone has drawn, as the numbers of the dots from 0 to 8
#[derive(Default)]
pub struct Pattern {
    dots: Vec<u8>,
    /// Where the finger is, as long as there is one
    at: Option<(f64, f64)>,
    pointer: Option<String>,
}

fn middle(dot: u8) -> (f64, f64) {
    let (column, row) = (f64::from(dot % 3), f64::from(dot / 3));
    ((column + 0.5) * CELL, (row + 0.5) * CELL)
}

/// The dot that is exactly between two others
fn between(a: u8, b: u8) -> Option<u8> {
    let (x, y) = (a % 3 + b % 3, a / 3 + b / 3);
    let is_dot = a != b && x % 2 == 0 && y % 2 == 0;
    is_dot.then_some(y / 2 * 3 + x / 2)
}

/// What a finger has done
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drawn {
    /// It wasn't about this.
    Nothing,
    Changed,
    /// The finger is gone.
    Done,
}

impl Pattern {
    pub fn clear(&mut self) {
        self.dots.iter_mut().for_each(|d| *d = 0);
        *self = Self::default();
    }

    pub fn count(&self) -> usize {
        self.dots.len()
    }

    /// What is checked. The same dots in another order are something else.
    pub fn text(&self) -> Secret {
        let mut text = Secret::new(String::with_capacity(9));
        for dot in &self.dots {
            let _ = write!(text, "{dot}");
        }
        text
    }

    fn add(&mut self, dot: u8) {
        if self.dots.contains(&dot) {
            return;
        }
        // The line goes through the one in between, so that belongs to it, too.
        let passed = self.dots.last().and_then(|last| between(*last, dot));
        if let Some(passed) = passed.filter(|p| !self.dots.contains(p)) {
            self.dots.push(passed);
        }
        self.dots.push(dot);
    }

    fn move_to(&mut self, x: f64, y: f64) {
        let from = self.at.replace((x, y)).unwrap_or((x, y));
        let steps = ((x - from.0).hypot(y - from.1) / STEP)
            .ceil()
            .clamp(1.0, 500.0);
        for step in 1..=steps as u32 {
            let part = f64::from(step) / steps;
            let (x, y) = (from.0 + (x - from.0) * part, from.1 + (y - from.1) * part);
            let near = (0..9).find(|dot| {
                let (mx, my) = middle(*dot);
                (x - mx).hypot(y - my) <= NEAR
            });
            if let Some(dot) = near {
                self.add(dot);
            }
        }
    }

    /// An event of the view with the dots
    pub fn event(&mut self, kind: &str, props: &[Prop]) -> Drawn {
        let pointer = get(props, "pointer-id").unwrap_or_default();
        let (Some(x), Some(y)) = (number(props, "x"), number(props, "y")) else {
            if kind == "pointercancel" && self.pointer.is_some() {
                self.clear();
                return Drawn::Changed;
            }
            return Drawn::Nothing;
        };
        let is_ours = self.pointer.as_deref() == Some(pointer);
        match kind {
            "pointerdown" if self.pointer.is_none() => {
                if get(props, "button").unwrap_or("0") != "0" {
                    return Drawn::Nothing;
                }
                self.clear();
                self.pointer = Some(pointer.to_owned());
                self.move_to(x, y);
                Drawn::Changed
            }
            "pointermove" if is_ours => {
                self.move_to(x, y);
                Drawn::Changed
            }
            "pointerup" if is_ours => {
                self.move_to(x, y);
                (self.at, self.pointer) = (None, None);
                match self.dots.is_empty() {
                    true => Drawn::Changed,
                    false => Drawn::Done,
                }
            }
            "pointercancel" if is_ours => {
                self.clear();
                Drawn::Changed
            }
            _ => Drawn::Nothing,
        }
    }

    /// The dots and the line, in a view with this ID that gets the events. `dot` and `line` are the colors, and `is_off` while it is checked.
    pub fn draw(&self, id: &str, (dot, line): (&str, &str), is_off: bool, page: &mut Page) {
        let faint = if is_off { "opacity-50" } else { "" };
        let props = [
            val(
                "class",
                format!("relative shrink-0 w-[{SIDE}px] h-[{SIDE}px] select-none {faint}"),
            ),
            val(
                "events",
                "pointerdown, pointermove, pointerup, pointercancel",
            ),
            val("touch-action", "none"),
            // Translators: What someone draws with a finger to unlock the screen
            val("aria-label", tr!("Pattern")),
        ];
        page.put_with("view", id, &props, |page| {
            let places: Vec<_> = self
                .dots
                .iter()
                .map(|d| middle(*d))
                .chain(self.at)
                .collect();
            let places = if self.dots.is_empty() {
                &[]
            } else {
                &places[..]
            };
            for (i, ends) in places.windows(2).enumerate() {
                let ((ax, ay), (bx, by)) = (ends[0], ends[1]);
                let (dx, dy) = (bx - ax, by - ay);
                let long = dx.hypot(dy);
                let turn = dy.atan2(dx).to_degrees();
                // It turns around its middle.
                let (left, top) = ((ax + bx - long) / 2.0, (ay + by - LINE) / 2.0);
                let class = format!(
                    "absolute left-[{left:.1}px] top-[{top:.1}px] w-[{long:.1}px] h-[{LINE}px] \
                     rounded-full rotate-[{turn:.1}] {line} pointer-events-none"
                );
                page.view(&format!("{id}-line-{i}"), &class, |_| ());
            }
            for n in 0..9 {
                let is_on = self.dots.contains(&n);
                let (size, color) = if is_on { (24.0, line) } else { (14.0, dot) };
                let (x, y) = middle(n);
                let (left, top) = (x - size / 2.0, y - size / 2.0);
                let class = format!(
                    "absolute left-[{left:.1}px] top-[{top:.1}px] w-[{size}px] h-[{size}px] \
                     rounded-full {color} pointer-events-none"
                );
                page.view(&format!("{id}-dot-{n}"), &class, |_| ());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moves a finger through the middles of these dots.
    pub fn draw(pattern: &mut Pattern, dots: &[u8]) -> Drawn {
        let event = |pattern: &mut Pattern, kind: &str, dot: u8| {
            let (x, y) = middle(dot);
            pattern.event(kind, &[val("x", x.to_string()), val("y", y.to_string())])
        };
        event(pattern, "pointerdown", dots[0]);
        for dot in &dots[1..] {
            event(pattern, "pointermove", *dot);
        }
        event(pattern, "pointerup", dots[dots.len() - 1])
    }

    #[test]
    fn drawing() {
        let mut pattern = Pattern::default();
        assert_eq!(draw(&mut pattern, &[0, 1, 2, 5, 8]), Drawn::Done);
        assert_eq!(*pattern.text(), "01258");
        // All in one go, and what is in between counts
        draw(&mut pattern, &[0, 2, 8]);
        assert_eq!(*pattern.text(), "01258");
        draw(&mut pattern, &[1, 3]);
        assert_eq!(*pattern.text(), "13");
        // One that is there already is passed.
        draw(&mut pattern, &[4, 0, 8]);
        assert_eq!(*pattern.text(), "408");
        // A second finger changes nothing.
        let at = |id: &str| [val("x", "41"), val("y", "41"), val("pointer-id", id)];
        pattern.event("pointerdown", &at("1"));
        assert_eq!(pattern.event("pointerdown", &at("2")), Drawn::Nothing);
        assert_eq!(pattern.event("pointerup", &at("2")), Drawn::Nothing);
        assert_eq!(pattern.event("pointercancel", &at("1")), Drawn::Changed);
        assert_eq!(pattern.count(), 0);
    }

    #[test]
    fn dots_between_others() {
        assert_eq!(between(0, 2), Some(1));
        assert_eq!(between(0, 8), Some(4));
        assert_eq!(between(1, 7), Some(4));
        assert_eq!(between(0, 5), None);
        assert_eq!(between(0, 1), None);
        assert_eq!(between(3, 3), None);
    }
}
