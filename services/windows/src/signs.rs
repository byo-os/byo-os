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
    /// As high as the title bar, with triangles that point down and up
    Arrows,
    /// The same with a small and a large block
    Blocks,
    /// A line, a window and a cross without anything around them until someone points at them. Windows have no frame.
    Flat,
    /// Like squares, but with a bar at the bottom, and a triangle above it for the full size
    Wedges,
    /// Round ones with colors of their own, whose signs only show while someone points at any of them. Windows have no frame.
    Beads,
    /// One piece that hangs from the upper edge of the window, with squares that share the lines between them. Signs
    /// have a line around them, so that one can see them on anything.
    Strip,
}

/// How far a strip is from the outer edge of the window at its side
pub const STRIP_ASIDE: f64 = 7.0;

/// A line of a sign, in pixels from the top left corner of its button
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stroke {
    at: (f64, f64),
    size: (f64, f64),
    /// In degrees, around its middle
    turn: i32,
    /// It is a part of the line around the sign.
    is_line: bool,
}

/// As many as the button for the size can have, so that it can change what it shows
const MOST: usize = 12;

fn stroke(x: f64, y: f64, w: f64, h: f64) -> Stroke {
    Stroke {
        at: (x, y),
        size: (w, h),
        turn: 0,
        is_line: false,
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

/// The flat signs, which are at most 12 by 12 pixels, however large what one can press is. All lines are two pixels thick.
fn in_flat(button: &str, is_floating: bool, (w, h): (f64, f64)) -> Vec<Stroke> {
    let side = (h * 0.62).round().min(w - 4.0).min(12.0);
    let (x, y) = (((w - side) / 2.0).floor(), ((h - side) / 2.0).floor());
    match button {
        "minimize" => vec![stroke(x, y + side - 2.0, side, 2.0)],
        "maximize" if is_floating => sides([x, y, side, side], 2.0).to_vec(),
        "maximize" => {
            // One in front of another, of which one sees two sides
            let by = (side / 4.0).round();
            let small = side - by;
            let behind = [
                stroke(x + by, y, small, 2.0),
                stroke(x + side - 2.0, y + 2.0, 2.0, small - 2.0),
            ];
            let front = sides([x, y + by, small, small], 2.0);
            behind.into_iter().chain(front).collect()
        }
        _ => {
            let length = side + 2.0;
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

/// A triangle of lines, `rows` high, which is as wide as twice that
fn triangle((w, y): (f64, f64), rows: usize, points_up: bool) -> impl Iterator<Item = Stroke> {
    (0..rows).map(move |row| {
        let wide = if points_up { row } else { rows - 1 - row };
        let width = 2.0 * wide as f64 + 1.0;
        stroke(((w - width) / 2.0).floor(), y + row as f64, width, 1.0)
    })
}

/// Triangles: down to the icon that the window becomes, up to its full size, and both to go back from that
fn in_arrow(button: &str, is_floating: bool, (w, h): (f64, f64)) -> Vec<Stroke> {
    let rows = if w < 14.0 || h < 14.0 { 3 } else { 4 };
    let height = rows as f64;
    let middle = ((h - height) / 2.0).floor();
    match button {
        "minimize" => triangle((w, middle), rows, false).collect(),
        "maximize" if is_floating => triangle((w, middle), rows, true).collect(),
        "maximize" => {
            let gap = if h < 14.0 { 1.0 } else { 2.0 };
            let top = ((h - 2.0 * height - gap) / 2.0).floor().max(1.0);
            let below = triangle((w, top + height + gap), rows, false);
            triangle((w, top), rows, true).chain(below).collect()
        }
        _ => in_square(button, is_floating, (w, h)),
    }
}

/// A block in the middle: a small one for the icon, and a large one for the full size
fn in_block(button: &str, is_floating: bool, (w, h): (f64, f64)) -> Vec<Stroke> {
    let side = match button {
        "minimize" => 4.0,
        "maximize" => (h * 0.6).round().min(w - 4.0),
        _ => return in_square(button, is_floating, (w, h)),
    };
    let (x, y) = (((w - side) / 2.0).floor(), ((h - side) / 2.0).floor());
    vec![stroke(x, y, side, side)]
}

/// The four sides of an empty box
fn sides([x, y, w, h]: [f64; 4], thick: f64) -> [Stroke; 4] {
    let between = h - 2.0 * thick;
    [
        stroke(x, y, w, thick),
        stroke(x, y + h - thick, w, thick),
        stroke(x, y + thick, thick, between),
        stroke(x + w - thick, y + thick, thick, between),
    ]
}

/// What is around strokes, and then those themselves
fn outlined(strokes: Vec<Stroke>) -> Vec<Stroke> {
    let around = strokes.iter().map(|s| Stroke {
        at: (s.at.0 - 1.0, s.at.1 - 1.0),
        size: (s.size.0 + 2.0, s.size.1 + 2.0),
        is_line: true,
        ..*s
    });
    around.chain(strokes.iter().copied()).collect()
}

/// The signs in a strip: a bar, a window and a cross, 12 by 10 pixels with what is around them
fn in_strip(button: &str, is_floating: bool, (w, h): (f64, f64)) -> Vec<Stroke> {
    let (x, y) = (
        ((w - 12.0) / 2.0).round(),
        ((h - 11.0) / 2.0).floor().max(0.0),
    );
    match button {
        "minimize" => outlined(vec![stroke(x + 1.0, y + 6.0, 10.0, 3.0)]),
        "maximize" if is_floating => {
            // The line inside of it is around it, too, so that comes from wider sides below the others.
            let around = sides([x, y, 12.0, 10.0], 4.0).map(|s| Stroke { is_line: true, ..s });
            let window = sides([x + 1.0, y + 1.0, 10.0, 8.0], 2.0);
            around.into_iter().chain(window).collect()
        }
        "maximize" => {
            // One in front of another, of which one sees two sides
            let behind = outlined(vec![
                stroke(x + 4.0, y, 8.0, 2.0),
                stroke(x + 10.0, y + 2.0, 2.0, 4.0),
            ]);
            let around = sides([x, y + 2.0, 10.0, 8.0], 3.0).map(|s| Stroke { is_line: true, ..s });
            let window = sides([x + 1.0, y + 3.0, 8.0, 6.0], 1.0);
            behind.into_iter().chain(around).chain(window).collect()
        }
        _ => {
            let line = stroke((w - 12.0) / 2.0, y + 3.75, 12.0, 2.5);
            outlined([45, -45].map(|turn| Stroke { turn, ..line }).to_vec())
        }
    }
}

/// The signs with wedges, 8 by 8 pixels: a bar, a triangle that points away from it, and a cross
fn in_wedge(button: &str, is_floating: bool, (w, h): (f64, f64)) -> Vec<Stroke> {
    let (x, y) = (((w - 8.0) / 2.0).floor(), ((h - 8.0) / 2.0).floor());
    let bar = |y: f64| stroke(x, y, 8.0, 2.0);
    let wedge = |row: usize, y: f64| {
        let width = (2.0 * row as f64 + 2.0).min(8.0);
        stroke(x + (8.0 - width) / 2.0, y, width, 1.0)
    };
    match button {
        "minimize" => vec![bar(y + 6.0)],
        "maximize" if is_floating => {
            let rows = (0..5).map(|row| wedge(row, y + row as f64));
            rows.chain([bar(y + 6.0)]).collect()
        }
        "maximize" => {
            let rows = (0..5).map(|row| wedge(row, y + 7.0 - row as f64));
            rows.chain([bar(y)]).collect()
        }
        _ => {
            let line = stroke(x - 1.0, y + 3.0, 10.0, 2.0);
            [45, -45].map(|turn| Stroke { turn, ..line }).to_vec()
        }
    }
}

/// The signs in beads, which are 8 by 8 pixels at most: a cross, a line and a plus
fn in_bead(button: &str, (w, h): (f64, f64)) -> Vec<Stroke> {
    // As even as the button is, so that they are in its middle
    let side = 8.0 - (w % 2.0);
    let (x, y) = (((w - side) / 2.0).floor(), ((h - 2.0) / 2.0).floor());
    let line = stroke(x, y, side, 2.0);
    match button {
        "minimize" => vec![line],
        "maximize" => vec![line, Stroke { turn: 90, ..line }],
        _ => [45, -45].map(|turn| Stroke { turn, ..line }).to_vec(),
    }
}

impl Stroke {
    fn props(self, from: (f64, f64), class: &str) -> Vec<Prop> {
        // Edges are only smooth within a view, so one that is turned has a transparent border.
        let (around, border) = match self.turn {
            0 => (0.0, ""),
            _ => (1.0, "border border-transparent"),
        };
        let (x, y) = (self.at.0 + from.0 - around, self.at.1 + from.1 - around);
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
    /// They touch the edges of the title bar.
    pub fn is_flush(self) -> bool {
        matches!(self, Self::Arrows | Self::Blocks)
    }

    /// Windows have a frame around them, instead of a shadow and lines.
    pub fn has_frame(self) -> bool {
        !matches!(self, Self::Dots | Self::Flat | Self::Beads)
    }

    /// The space between a button and the one before it
    pub fn gap(self, before: &str, button: &str) -> f64 {
        match self {
            Self::Dots => 0.0,
            // One shouldn't close a window by accident.
            Self::Squares | Self::Wedges if before == "close" || button == "close" => 2.0,
            Self::Squares | Self::Wedges => 0.0,
            Self::Flat => 4.0,
            Self::Boxes => 3.0,
            Self::Beads => 8.0,
            Self::Arrows | Self::Blocks | Self::Strip => 0.0,
        }
    }

    fn strokes(self, button: &str, is_floating: bool, size: (f64, f64)) -> Vec<Stroke> {
        match self {
            Self::Dots => Vec::new(),
            Self::Squares => in_square(button, is_floating, size),
            Self::Flat => in_flat(button, is_floating, size),
            Self::Boxes => in_box(button, size),
            Self::Arrows => in_arrow(button, is_floating, size),
            Self::Blocks => in_block(button, is_floating, size),
            Self::Wedges => in_wedge(button, is_floating, size),
            Self::Beads => in_bead(button, size),
            Self::Strip => in_strip(button, is_floating, size),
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
    /// Draw a button in the area that it reacts in. `place` is whether it is the first and the last one.
    pub fn draw_sign<W: Write>(
        &self,
        em: &mut Emitter<W>,
        button: &str,
        reach: Reach,
        place: (bool, bool),
    ) -> io::Result<()> {
        let part = |rest: &str| format!("{}-{button}{rest}", self.prefix);
        let signs = self.look.signs;
        let (w, h) = (self.look.button_width(button), self.look.button().1);
        let is_at = self.usage.at == Some(button);
        let is_down = is_at && self.usage.is_down;
        // Themes can hide those of other windows until someone points at them.
        let is_inactive = !self.active && !self.usage.is_open;
        let mut look = "skin-window-button".to_owned();
        // It is at the other end of the title bar than the others.
        let is_first = self.look.has_menu_button() && (button == "menu" || self.is_wrapped());
        for (state, counts) in [
            ("menu", is_first),
            ("inactive", is_inactive),
            ("hover", is_at),
            ("pressed", is_down),
        ] {
            if counts {
                look += &format!(" skin-window-button-{state}");
            }
        }
        // Some themes have another color for the one that closes the window, and beads all have their own.
        if button == "close" || signs == Signs::Beads && button != "menu" {
            look += &format!(" skin-window-button-{button}");
            for (state, counts) in [
                ("inactive", is_inactive),
                ("hover", is_at),
                ("pressed", is_down),
            ] {
                if counts {
                    look += &format!(" skin-window-button-{button}-{state}");
                }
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
        // The sign for the menu is up to the theme.
        let inside = match button {
            "menu" => "items-center justify-center ",
            _ if self.look.words.on(button).is_some() => "flex-row items-center justify-center ",
            _ => "",
        };
        // Those of a strip have a line before them and below them, and the last one also after it.
        let (mut x, mut wide, mut high, mut corners) = (left, w, h, String::new());
        if signs == Signs::Strip {
            let (is_first, is_last) = place;
            x += 1.0;
            wide -= if is_last { 2.0 } else { 1.0 };
            high -= 1.0;
            for (corner, counts) in [("es", is_first), ("ee", is_last)] {
                if counts {
                    corners += &format!("rounded-{corner}-[3px] ");
                }
            }
        }
        let class = format!(
            "absolute start-[{x}px] top-[{along}px] w-[{wide}px] h-[{high}px] pointer-events-none \
             {corners}{inside}{look}"
        );
        let face = [Prop::val("class", class)];
        let draw_face = |em: &mut Emitter<W>| {
            if button == "menu" {
                let inactive = match is_inactive {
                    true => " skin-window-menu-sign-inactive",
                    false => "",
                };
                let class = format!("shrink-0 skin-window-menu-sign{inactive}");
                em.upsert("view", &part("sign"), &[Prop::val("class", class)])?;
            }
            if let Some(word) = self.look.words.on(button) {
                let mut class = "text-xs whitespace-nowrap skin-window-button-word".to_owned();
                if button == "close" {
                    class += " skin-window-button-close-word";
                }
                if is_inactive {
                    class += " skin-window-button-word-inactive";
                }
                let props = [Prop::val("content", word), Prop::val("class", class)];
                em.upsert("text", &part("word"), &props)?;
            }
            Ok(())
        };
        // They are on top of it, as its border would move them otherwise.
        let draw_strokes = |em: &mut Emitter<W>| {
            let mut strokes = signs.strokes(button, self.mode == Mode::Floating, (w, h));
            if signs == Signs::Beads && !self.usage.is_open {
                strokes.clear();
            }
            let count = match (signs, button) {
                (Signs::Beads, _) => 2,
                (Signs::Squares | Signs::Arrows, "maximize") => 8,
                (Signs::Flat, "maximize") => 6,
                (Signs::Strip, "maximize") => MOST,
                _ => strokes.len(),
            };
            // Blocks look the same when the window is as large as it can be.
            let is_large = signs == Signs::Blocks && self.mode != Mode::Floating;
            let color = match (is_inactive, is_large && button == "maximize") {
                (_, true) => "pointer-events-none skin-window-sign skin-window-sign-on",
                (true, _) => "pointer-events-none skin-window-sign skin-window-sign-inactive",
                (false, _) => "pointer-events-none skin-window-sign",
            };
            // It goes down with its button, unless that stays where it is.
            let stays = matches!(
                signs,
                Signs::Boxes | Signs::Blocks | Signs::Flat | Signs::Beads
            );
            let shift = f64::from(u8::from(is_down && !stays));
            let line = match is_inactive {
                true => "pointer-events-none skin-window-sign-line skin-window-sign-line-inactive",
                false => "pointer-events-none skin-window-sign-line",
            };
            for i in 0..count {
                let props = match strokes.get(i) {
                    Some(stroke) if stroke.is_line => {
                        stroke.props((x + shift, along + shift), line)
                    }
                    Some(stroke) => stroke.props((x + shift, along + shift), color),
                    None => vec![Prop::val("class", "hidden")],
                };
                em.upsert("view", &part(&format!("sign{i}")), &props)?;
            }
            Ok(())
        };
        em.upsert_with("view", &part(""), &area, |em| {
            em.upsert_with("view", &part("face"), &face, draw_face)?;
            match button {
                "menu" => Ok(()),
                _ if self.look.words.on(button).is_some() => Ok(()),
                _ => draw_strokes(em),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_fit_into_buttons_of_any_size() {
        for w in 11..=32 {
            for h in 11..=32 {
                let size = (f64::from(w), f64::from(h));
                for (signs, button, is_floating) in [
                    (Signs::Squares, "minimize", true),
                    (Signs::Squares, "maximize", true),
                    (Signs::Squares, "maximize", false),
                    (Signs::Squares, "close", true),
                    (Signs::Flat, "minimize", true),
                    (Signs::Flat, "maximize", true),
                    (Signs::Flat, "maximize", false),
                    (Signs::Flat, "close", true),
                    (Signs::Boxes, "minimize", true),
                    (Signs::Boxes, "maximize", true),
                    (Signs::Arrows, "minimize", true),
                    (Signs::Arrows, "maximize", true),
                    (Signs::Arrows, "maximize", false),
                    (Signs::Arrows, "close", true),
                    (Signs::Wedges, "minimize", true),
                    (Signs::Wedges, "maximize", true),
                    (Signs::Wedges, "maximize", false),
                    (Signs::Beads, "minimize", true),
                    (Signs::Beads, "maximize", true),
                    (Signs::Beads, "close", true),
                    (Signs::Blocks, "minimize", true),
                    (Signs::Blocks, "maximize", false),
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
