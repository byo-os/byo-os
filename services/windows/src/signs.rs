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

const fn stroke(x: f64, y: f64, w: f64, h: f64) -> Stroke {
    Stroke {
        at: (x, y),
        size: (w, h),
        turn: 0,
    }
}

const LINE: [Stroke; 1] = [stroke(5.0, 12.0, 7.0, 2.0)];
/// A window with a title bar
const LARGE: [Stroke; 4] = [
    stroke(4.0, 3.0, 11.0, 2.0),
    stroke(4.0, 5.0, 1.0, 8.0),
    stroke(14.0, 5.0, 1.0, 8.0),
    stroke(4.0, 13.0, 11.0, 1.0),
];
/// One in front of another
const RESTORE: [Stroke; MOST] = [
    stroke(7.0, 3.0, 8.0, 2.0),
    stroke(7.0, 5.0, 1.0, 1.0),
    stroke(14.0, 5.0, 1.0, 5.0),
    stroke(12.0, 9.0, 2.0, 1.0),
    stroke(4.0, 6.0, 8.0, 2.0),
    stroke(4.0, 8.0, 1.0, 5.0),
    stroke(11.0, 8.0, 1.0, 5.0),
    stroke(4.0, 13.0, 8.0, 1.0),
];
const CROSS: [Stroke; 2] = [
    Stroke {
        turn: 45,
        ..stroke(4.0, 8.0, 12.0, 2.0)
    },
    Stroke {
        turn: -45,
        ..stroke(4.0, 8.0, 12.0, 2.0)
    },
];
/// A small box in the corner of the box
const ZOOM: [Stroke; 2] = [stroke(9.0, 2.0, 1.0, 8.0), stroke(2.0, 9.0, 7.0, 1.0)];
/// What is left of a window that is rolled up
const COLLAPSE: [Stroke; 2] = [stroke(2.0, 6.0, 12.0, 1.0), stroke(2.0, 9.0, 12.0, 1.0)];

impl Stroke {
    fn props(self, shift: f64, class: &str) -> Vec<Prop> {
        // Edges are only smooth within a view, so one that is turned has a transparent border.
        let (around, border) = match self.turn {
            0 => (0.0, ""),
            _ => (1.0, "border border-transparent"),
        };
        let mut props = vec![Prop::val("class", format!("absolute {border} {class}"))];
        for (name, value) in [
            ("left", self.at.0 + shift - around),
            ("top", self.at.1 + shift - around),
            ("width", self.size.0 + 2.0 * around),
            ("height", self.size.1 + 2.0 * around),
        ] {
            props.push(Prop::val(name, value.to_string()));
        }
        props.push(Prop::val("rotate", format!("{}deg", self.turn)));
        props
    }
}

impl Signs {
    /// How large one of the buttons is
    pub fn cell(self) -> (f64, f64) {
        match self {
            Self::Dots => (22.0, 24.0),
            Self::Squares => (20.0, 18.0),
            Self::Boxes => (16.0, 16.0),
        }
    }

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

    fn strokes(self, button: &str, is_floating: bool) -> &'static [Stroke] {
        match (self, button) {
            (Self::Squares, "minimize") => &LINE,
            (Self::Squares, "maximize") if is_floating => &LARGE,
            (Self::Squares, "maximize") => &RESTORE,
            (Self::Squares, _) => &CROSS,
            (Self::Boxes, "minimize") => &COLLAPSE,
            (Self::Boxes, "maximize") => &ZOOM,
            _ => &[],
        }
    }
}

impl Window {
    /// Draw a button, `gap` pixels after the one before it.
    pub fn draw_sign<W: Write>(
        &self,
        em: &mut Emitter<W>,
        button: &str,
        gap: f64,
    ) -> io::Result<()> {
        let part = |rest: &str| format!("{}-{button}{rest}", self.prefix);
        let signs = self.look.signs;
        let (w, h) = signs.cell();
        let is_at = self.usage.at == Some(button);
        let is_down = is_at && self.usage.is_down;
        let mut look = "skin-window-button".to_owned();
        for (state, counts) in [
            ("inactive", !self.active),
            ("hover", is_at),
            ("pressed", is_down),
        ] {
            if counts {
                look += &format!(" skin-window-button-{state}");
            }
        }
        let class = format!("relative w-[{w}px] h-[{h}px] ml-[{gap}px] shrink-0 {look}");
        let props = [
            Prop::val("class", class),
            Prop::val(
                "events",
                "pointerdown,pointerup,click,pointerenter,pointerleave",
            ),
        ];
        em.upsert_with("view", &part(""), &props, |em| {
            let strokes = signs.strokes(button, self.mode == Mode::Floating);
            let count = match (signs, button) {
                (Signs::Squares, "maximize") => MOST,
                _ => strokes.len(),
            };
            let color = match self.active {
                true => "pointer-events-none skin-window-sign",
                false => "pointer-events-none skin-window-sign skin-window-sign-inactive",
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
        })
    }
}
