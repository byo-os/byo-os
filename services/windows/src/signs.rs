//! Buttons of windows that always show what they do, as squares or boxes in the title bar. Themes
//! ask for them, and `skin-window-button` says what they look like. The signs are made of lines, so
//! they are sharp on any screen.

use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::window::{Mode, Window};

/// What the buttons of windows are
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Signs {
    /// Dots that become shapes when someone points at them
    #[default]
    Dots,
    /// Next to each other: a line, a window and a cross
    Squares,
    /// With space between them. The one that closes the window is empty.
    Boxes,
}

/// A line of a sign, in pixels from the top left corner of its button
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stroke {
    at: (f64, f64),
    size: (f64, f64),
    /// In degrees, around its middle
    turn: i32,
}

/// As many as the button for the size can have, so that it can change what it shows
const MOST: usize = 8;

fn stroke(x: f64, y: f64, w: f64, h: f64) -> Stroke {
    Stroke {
        at: (x, y),
        size: (w, h),
        turn: 0,
    }
}

/// The signs in the squares, which are `w` by `h` pixels. Lines are one pixel thick, or two, whatever that is.
fn in_square(button: &str, is_floating: bool, (w, h): (f64, f64)) -> Vec<Stroke> {
    // The window in the one for the size, which the others are as large as
    let side = (h * 0.62).round().min(w - 4.0);
    let x = ((w - side) / 2.0).floor();
    let y = ((h - side) / 2.0).floor();
    // With a title bar
    let window = |x: f64, y: f64, side: f64| {
        [
            stroke(x, y, side, 2.0),
            stroke(x, y + 2.0, 1.0, side - 3.0),
            stroke(x + side - 1.0, y + 2.0, 1.0, side - 3.0),
            stroke(x, y + side - 1.0, side, 1.0),
        ]
    };
    match button {
        "minimize" => vec![stroke(x + 1.0, y + side - 2.0, (side * 0.64).round(), 2.0)],
        "maximize" if is_floating => window(x, y, side).to_vec(),
        "maximize" => {
            // One in front of another, of which one sees less
            let by = (side * 0.27).round().max(3.0);
            let small = side - by;
            let mut all = vec![
                stroke(x + by, y, small, 2.0),
                stroke(x + by, y + 2.0, 1.0, by - 2.0),
                stroke(x + side - 1.0, y + 2.0, 1.0, small - 3.0),
                stroke(x + small, y + small - 2.0, by - 1.0, 1.0),
            ];
            all.extend(window(x, y + by, small));
            all
        }
        _ => {
            let length = side + 1.0;
            let line = stroke((w - length) / 2.0, h / 2.0 - 1.0, length, 2.0);
            [45, -45].map(|turn| Stroke { turn, ..line }).to_vec()
        }
    }
}

/// The signs in the boxes. The one that closes the window has none.
fn in_box(button: &str, (w, h): (f64, f64)) -> Vec<Stroke> {
    match button {
        // A small box in the corner of the box
        "maximize" => {
            let (x, y) = ((w * 0.56).round(), (h * 0.56).round());
            vec![stroke(x, 2.0, 1.0, y - 1.0), stroke(2.0, y, x - 2.0, 1.0)]
        }
        // What is left of a window that is rolled up
        "minimize" => {
            let y = (h / 2.0).round() - 2.0;
            let below = y + (h * 0.19).round().max(2.0);
            vec![
                stroke(2.0, y, w - 4.0, 1.0),
                stroke(2.0, below, w - 4.0, 1.0),
            ]
        }
        _ => Vec::new(),
    }
}

impl Stroke {
    fn props(self, shift: f64, class: &str) -> Vec<Prop> {
        // Edges are only smooth within a view, so one that is turned has a transparent border.
        let (around, border) = match self.turn {
            0 => (0.0, ""),
            _ => (1.0, "border border-transparent"),
        };
        let (x, y) = (self.at.0 + shift - around, self.at.1 + shift - around);
        let mut props = vec![Prop::val("class", format!("absolute {border} {class}"))];
        for (name, value) in [
            ("left", x.floor()),
            ("top", y.floor()),
            ("width", self.size.0 + 2.0 * around),
            ("height", self.size.1 + 2.0 * around),
            // Layout rounds to whole pixels.
            ("translate-x", x - x.floor()),
            ("translate-y", y - y.floor()),
        ] {
            props.push(Prop::val(name, value.to_string()));
        }
        props.push(Prop::val("rotate", format!("{}deg", self.turn)));
        props
    }
}

impl Signs {
    /// The space between a button and the one before it
    pub fn gap(self, before: &str, button: &str) -> f64 {
        match self {
            Self::Dots => 0.0,
            // One shouldn't close a window by accident.
            Self::Squares if before == "close" || button == "close" => 2.0,
            Self::Squares => 0.0,
            Self::Boxes => 6.0,
        }
    }

    fn strokes(self, button: &str, is_floating: bool, size: (f64, f64)) -> Vec<Stroke> {
        match self {
            Self::Dots => Vec::new(),
            Self::Squares => in_square(button, is_floating, size),
            Self::Boxes => in_box(button, size),
        }
    }
}

/// How much further than a button the area around it goes that belongs to it, as small ones are hard to hit
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reach {
    pub left: f64,
    pub right: f64,
    /// Above it, and below
    pub along: f64,
}

impl Window {
    /// Draw a button in the area that it reacts in.
    pub fn draw_sign<W: Write>(
        &self,
        em: &mut Emitter<W>,
        button: &str,
        reach: Reach,
    ) -> io::Result<()> {
        let part = |rest: &str| format!("{}-{button}{rest}", self.prefix);
        let signs = self.look.signs;
        let (w, h) = self.look.button();
        let is_at = self.usage.at == Some(button);
        let is_down = is_at && self.usage.is_down;
        // Themes can hide those of other windows until someone points at them.
        let is_inactive = !self.active && !self.usage.is_open;
        let mut look = "skin-window-button".to_owned();
        for (state, counts) in [
            ("inactive", is_inactive),
            ("hover", is_at),
            ("pressed", is_down),
        ] {
            if counts {
                look += &format!(" skin-window-button-{state}");
            }
        }
        let Reach { left, right, along } = reach;
        let area = [
            Prop::val("class", "relative shrink-0"),
            Prop::val("width", (left + w + right).to_string()),
            Prop::val("height", (h + 2.0 * along).to_string()),
            Prop::val(
                "events",
                "pointerdown,pointerup,click,pointerenter,pointerleave",
            ),
        ];
        let class = format!(
            "absolute left-[{left}px] top-[{along}px] w-[{w}px] h-[{h}px] pointer-events-none {look}"
        );
        let face = [Prop::val("class", class)];
        let draw_face = |em: &mut Emitter<W>| {
            let strokes = signs.strokes(button, self.mode == Mode::Floating, (w, h));
            let count = match (signs, button) {
                (Signs::Squares, "maximize") => MOST,
                _ => strokes.len(),
            };
            let color = match is_inactive {
                true => "pointer-events-none skin-window-sign skin-window-sign-inactive",
                false => "pointer-events-none skin-window-sign",
            };
            // It goes down with its button.
            let shift = f64::from(u8::from(is_down && signs == Signs::Squares));
            for i in 0..count {
                let props = match strokes.get(i) {
                    Some(stroke) => stroke.props(shift, color),
                    None => vec![Prop::val("class", "hidden")],
                };
                em.upsert("view", &part(&format!("sign{i}")), &props)?;
            }
            Ok(())
        };
        em.upsert_with("view", &part(""), &area, |em| {
            em.upsert_with("view", &part("face"), &face, draw_face)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_fit_into_buttons_of_any_size() {
        for w in 11..=24 {
            for h in 11..=24 {
                let size = (f64::from(w), f64::from(h));
                for (signs, button, is_floating) in [
                    (Signs::Squares, "minimize", true),
                    (Signs::Squares, "maximize", true),
                    (Signs::Squares, "maximize", false),
                    (Signs::Squares, "close", true),
                    (Signs::Boxes, "minimize", true),
                    (Signs::Boxes, "maximize", true),
                ] {
                    let strokes = signs.strokes(button, is_floating, size);
                    assert!((1..=MOST).contains(&strokes.len()));
                    for stroke in strokes {
                        let ((x, y), (w, h)) = (stroke.at, stroke.size);
                        let fits = x >= 1.0 && y >= 1.0 && x + w < size.0 && y + h < size.1;
                        assert!(
                            fits && w >= 1.0 && h >= 1.0,
                            "{button} in {size:?}: {stroke:?}"
                        );
                    }
                }
            }
        }
    }
}
