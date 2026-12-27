//! Small signs in the color of the text, such as a cross. Icons of a theme can have any color, which
//! is too much for something that is in each tab. They are made of views, as characters look
//! different in each font, and aren't in the middle of what they are drawn into.

use std::io;

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::bars::Em;

/// The color that they have in tabs
const USUAL: &str = "bg-fg-muted";

/// All are 12 by 12 pixels.
const SIZE: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sign {
    Cross,
    Plus,
    Grid,
    Dot,
    /// A loudspeaker
    Playing,
    Muted,
    /// Thick arrows, for round buttons in toolbars
    Back,
    Forward,
}

type Part = (&'static str, Vec<Prop>);

fn place(name: &'static str, class: &str, rect: [f64; 4]) -> Part {
    let mut props = vec![Prop::val("class", format!("absolute {class}"))];
    let names = ["left", "top", "width", "height"].into_iter();
    props.extend(
        names
            .zip(rect)
            .map(|(n, value)| Prop::val(n, format!("{value}"))),
    );
    (name, props)
}

/// A line that is turned around its middle, which is at `x` and `y`. `color` is a class.
fn line(name: &'static str, length: f64, at: (f64, f64), turn: i32, color: &str) -> Part {
    thick_line(name, (length, 1.5), at, turn, color)
}

fn thick_line(
    name: &'static str,
    (length, thick): (f64, f64),
    (x, y): (f64, f64),
    turn: i32,
    color: &str,
) -> Part {
    // Edges are only smooth within a view, so there is a transparent border around it.
    let around = 1.0;
    let left = x - length / 2.0 - around;
    let top = y - thick / 2.0 - around;
    // Layout rounds to whole pixels, so the rest is only moved.
    let size = [
        left.floor(),
        top.floor(),
        length + 2.0 * around,
        thick + 2.0 * around,
    ];
    let look = format!("rounded-full border border-transparent {color}");
    let (name, mut props) = place(name, &look, size);
    props.extend([
        Prop::val("translate-x", format!("{:.2}", left - left.floor())),
        Prop::val("translate-y", format!("{:.2}", top - top.floor())),
        Prop::val("rotate", format!("{turn}deg")),
    ]);
    (name, props)
}

impl Sign {
    /// What a `button` can have: `sign=close` or `sign=add`
    pub fn of_button(name: &str) -> Option<Self> {
        match name {
            "close" => Some(Self::Cross),
            "add" => Some(Self::Plus),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Cross => "cross",
            Self::Plus => "plus",
            Self::Grid => "grid",
            Self::Dot => "dot",
            Self::Playing => "playing",
            Self::Muted => "muted",
            Self::Back => "back",
            Self::Forward => "forward",
        }
    }

    fn parts(self, color: &str) -> Vec<Part> {
        let middle = (SIZE / 2.0, SIZE / 2.0);
        match self {
            Self::Cross => vec![
                line("a", 11.0, middle, 45, color),
                line("b", 11.0, middle, -45, color),
            ],
            Self::Plus => vec![
                line("a", 11.0, middle, 0, color),
                line("b", 11.0, middle, 90, color),
            ],
            Self::Grid => {
                let square = "rounded-[1.5px] border-[1.25px] border-fg-muted";
                let at = |name, x, y| place(name, square, [x, y, 5.0, 5.0]);
                vec![
                    at("a", 0.0, 0.0),
                    at("b", 7.0, 0.0),
                    at("c", 0.0, 7.0),
                    at("d", 7.0, 7.0),
                ]
            }
            Self::Dot => vec![place(
                "a",
                "rounded-full rounded-always bg-fg-muted",
                [3.0, 3.0, 6.0, 6.0],
            )],
            Self::Back | Self::Forward => {
                // Where it points to, which way that is, and the middle of its two short sides
                let (tip, way) = match self {
                    Self::Back => (0.5, 1.0),
                    _ => (11.5, -1.0),
                };
                let (long, short) = ((10.5, 2.5), (8.0, 2.5));
                let half = 2.5;
                vec![
                    thick_line("a", long, (tip + way * 6.0, 6.0), 0, color),
                    thick_line(
                        "b",
                        short,
                        (tip + way * (half + 0.8), 6.0 - half),
                        -45 * way as i32,
                        color,
                    ),
                    thick_line(
                        "c",
                        short,
                        (tip + way * (half + 0.8), 6.0 + half),
                        45 * way as i32,
                        color,
                    ),
                ]
            }
            Self::Playing | Self::Muted => {
                vec![place("a", "bg-fg-muted", [0.0, 4.0, 3.0, 4.0])]
            }
        }
    }

    /// `part` makes the IDs of what it consists of.
    pub fn draw(
        self,
        em: &mut Em,
        is_there: bool,
        part: impl Fn(&str) -> String,
    ) -> io::Result<()> {
        self.draw_in(em, is_there, USUAL, part)
    }

    /// `color` is a class for the lines of a cross or a plus. The others only have one color.
    pub fn draw_in<W: io::Write>(
        self,
        em: &mut Emitter<W>,
        is_there: bool,
        color: &str,
        part: impl Fn(&str) -> String,
    ) -> io::Result<()> {
        let look = match is_there {
            true => "relative w-3 h-3 shrink-0 pointer-events-none",
            false => "hidden",
        };
        let look = [Prop::val("class", look)];
        em.upsert_with("view", &part(""), &look, |em| {
            for (name, props) in self.parts(color) {
                em.upsert("view", &part(name), &props)?;
            }
            match self {
                Self::Playing | Self::Muted => self.draw_sound(em, part),
                _ => Ok(()),
            }
        })
    }

    /// What is in front of the loudspeaker, and its cone. Both are parts of larger shapes.
    fn draw_sound<W: io::Write>(
        self,
        em: &mut Emitter<W>,
        part: impl Fn(&str) -> String,
    ) -> io::Result<()> {
        // Half of a square that stands on its corner
        let (name, cone) = place("b", "overflow-clip", [1.0, 1.0, 5.0, 10.0]);
        em.upsert_with("view", &part(name), &cone, |em| {
            let (name, mut props) = place("c", "bg-fg-muted rotate-45", [1.0, 1.0, 7.0, 7.0]);
            props.extend(["translate-x", "translate-y"].map(|n| Prop::val(n, "0.5")));
            em.upsert("view", &part(name), &props)
        })?;
        if self == Self::Muted {
            for (name, props) in [
                line("d", 5.5, (9.5, 6.0), 45, USUAL),
                line("e", 5.5, (9.5, 6.0), -45, USUAL),
            ] {
                em.upsert("view", &part(name), &props)?;
            }
            return Ok(());
        }
        // Half of a circle
        let (name, wave) = place("d", "overflow-clip", [8.0, 1.0, 4.0, 10.0]);
        em.upsert_with("view", &part(name), &wave, |em| {
            let look = "rounded-full border-[1.25px] border-fg-muted";
            let (name, props) = place("e", look, [-4.0, 1.0, 8.0, 8.0]);
            em.upsert("view", &part(name), &props)
        })
    }
}
