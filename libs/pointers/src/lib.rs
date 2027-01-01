//! The shapes of our mouse pointers, with the names that CSS has, for any size.
//!
//! They are for the compositor, and as a theme for programs that draw pointers themselves.

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Resolvers, Tree};

#[cfg(unix)]
pub mod xcursor;

/// How wide and high all are without scaling. What is seen is smaller.
pub const SIZE: f32 = 32.0;

/// What a mouse looks like that stands for a finger. It isn't one that programs can ask for, so it isn't in [`NAMES`].
pub const FINGER: &str = "finger";

/// All that there are. Others, such as `n-resize`, are the same as one of these.
pub const NAMES: [&str; 25] = [
    "default",
    "context-menu",
    "help",
    "pointer",
    "progress",
    "wait",
    "cell",
    "crosshair",
    "text",
    "vertical-text",
    "alias",
    "copy",
    "no-drop",
    "not-allowed",
    "grab",
    "grabbing",
    "ew-resize",
    "ns-resize",
    "nesw-resize",
    "nwse-resize",
    "col-resize",
    "row-resize",
    "all-scroll",
    "zoom-in",
    "zoom-out",
];

/// The one of [`NAMES`] that looks like it
fn shape_of(name: &str) -> &str {
    match name {
        "e-resize" | "w-resize" => "ew-resize",
        "n-resize" | "s-resize" => "ns-resize",
        "ne-resize" | "sw-resize" => "nesw-resize",
        "nw-resize" | "se-resize" => "nwse-resize",
        "move" => "all-scroll",
        name => name,
    }
}

/// Colors as in CSS
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub fill: String,
    pub outline: String,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            fill: "#18181b".into(),
            outline: "#ffffff".into(),
        }
    }
}

impl Look {
    /// From red, green and blue, from 0 to 1. The outline is what can be seen best next to it.
    pub fn colored(color: [f32; 3]) -> Self {
        let [r, g, b] = color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
        let light = color[0] * 0.3 + color[1] * 0.59 + color[2] * 0.11;
        let default = Self::default();
        let outline = if light > 0.65 {
            default.fill
        } else {
            default.outline
        };
        Self {
            fill: format!("#{r:02x}{g:02x}{b:02x}"),
            outline,
        }
    }
}

pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// The pixel that points at something
    pub hotspot: (u32, u32),
    /// Red, green, blue and alpha, by which the others are multiplied
    pub pixels: Vec<u8>,
}

/// Something that is filled, and has an outline around it
fn solid(path: &str) -> String {
    format!(
        "<path d='{path}' fill='O' stroke='O' stroke-width='4.6'/>\
         <path d='{path}' fill='F' stroke='F' stroke-width='1.6'/>"
    )
}

/// Lines with an outline
fn lines(path: &str, width: f32) -> String {
    format!(
        "<path d='{path}' fill='none' stroke='O' stroke-width='{}'/>\
         <path d='{path}' fill='none' stroke='F' stroke-width='{width}'/>",
        width + 2.8
    )
}

fn turned(angle: f32, content: &str) -> String {
    format!("<g transform='rotate({angle} 16 16)'>{content}</g>")
}

fn arrow() -> String {
    solid("M7.6 5.6 L8.6 24.4 L13.4 18.2 L21.2 18.4 Z")
}

/// The arrow with something small next to it
fn arrow_with(badge: &str) -> String {
    format!("{}{badge}", arrow())
}

/// A round sign in a color, with white lines on it
fn sign(color: &str, path: &str) -> String {
    format!(
        "<circle cx='24' cy='24' r='5.4' fill='{color}' stroke='O' stroke-width='1.4'/>\
         <path d='{path}' fill='none' stroke='#fff' stroke-width='1.6'/>"
    )
}

/// Something that turns while one waits. `turn` is from 0 to 1.
fn ring(x: f32, y: f32, radius: f32, width: f32, turn: f32) -> String {
    let around = radius * std::f32::consts::TAU;
    format!(
        "<circle cx='{x}' cy='{y}' r='{radius}' fill='none' stroke='O' stroke-width='{}'/>\
         <circle cx='{x}' cy='{y}' r='{radius}' fill='none' stroke='F' stroke-opacity='.22' stroke-width='{width}'/>\
         <circle cx='{x}' cy='{y}' r='{radius}' fill='none' stroke='F' stroke-width='{width}' \
          stroke-dasharray='{} {around}' transform='rotate({} {x} {y})'/>",
        width + 2.6,
        around * 0.3,
        turn * 360.0 - 90.0,
    )
}

/// A hand, with lines for the fingers, from the first one to the thumb
fn hand(fingers: &str) -> String {
    let palm = "M11.8 18 H23.4 V21 C23.4 25 21.2 27.2 18 27.2 H17 C14.2 27.2 12.8 25.4 11.4 22.4 Z";
    let part = |color: &str, wide: f32, round: f32| {
        format!(
            "<path d='{fingers}' fill='none' stroke='{color}' stroke-width='{wide}'/>\
             <path d='{palm}' fill='{color}' stroke='{color}' stroke-width='{round}'/>"
        )
    };
    format!(
        "{}{}<path d='M14.75 14.6 V18.6 M18.05 14.6 V18.6 M21.3 15.4 V18.6' stroke='O' \
         stroke-opacity='.75' stroke-width='.7' fill='none'/>",
        part("O", 5.9, 4.8),
        part("F", 3.1, 2.0),
    )
}

/// The shape, and the point in it that counts
fn content(shape: &str, turn: f32) -> Option<(String, (f32, f32))> {
    const MIDDLE: (f32, f32) = (16.0, 16.0);
    const TIP: (f32, f32) = (6.6, 4.6);
    let two_ways = "M8 16 H24 M11.6 11.6 L7 16 L11.6 20.4 M20.4 11.6 L25 16 L20.4 20.4";
    let around_line = "M13 16 H6 M9.4 12.6 L5.8 16 L9.4 19.4 M19 16 H26 M22.6 12.6 L26.2 16 L22.6 19.4 \
                       M16 8.5 V23.5";
    let beam = "M12.6 7 C14.6 7 16 7.8 16 9.4 V22.6 C16 24.2 14.6 25 12.6 25 M19.4 7 C17.4 7 16 7.8 16 9.4 \
                M16 22.6 C16 24.2 17.4 25 19.4 25";
    let glass = "M14 7.4 A6.6 6.6 0 1 0 14 20.6 A6.6 6.6 0 1 0 14 7.4 M19 19 L25.4 25.4";
    Some(match shape {
        "default" => (arrow(), TIP),
        "context-menu" => (
            arrow_with(
                "<rect x='18.6' y='19' width='10' height='10.4' rx='2' fill='O' stroke='F' stroke-width='1.3'/>\
                 <path d='M21 22 H26.2 M21 24.3 H26.2 M21 26.6 H24.4' stroke='F' stroke-width='1.1' fill='none'/>",
            ),
            TIP,
        ),
        "help" => (
            arrow_with(&sign(
                "F",
                "M22.3 22.7 A1.8 1.8 0 1 1 24.7 24 C24.2 24.2 24 24.4 24 25 M24 26.9 h.01",
            )),
            TIP,
        ),
        "alias" => (
            arrow_with(&sign(
                "#3b82f6",
                "M21.6 26.2 C21.8 24 23 23.2 26 23.2 M24.2 21.2 L26.2 23.2 L24.2 25.2",
            )),
            TIP,
        ),
        "copy" => (
            arrow_with(&sign("#16a34a", "M24 21.3 V26.7 M21.3 24 H26.7")),
            TIP,
        ),
        "no-drop" => (arrow_with(&sign("#dc2626", "M21.5 24 H26.5")), TIP),
        "progress" => (arrow_with(&ring(23.6, 24.0, 3.8, 1.9, turn)), TIP),
        "wait" => (ring(16.0, 16.0, 7.6, 3.2, turn), MIDDLE),
        "pointer" => (
            hand("M13.1 7 V19 M16.4 13 V19 M19.7 13.6 V19 M22.8 14.8 V20 M9.2 17.6 L12.4 21.8"),
            (13.1, 5.2),
        ),
        "grab" => (
            hand("M13.1 9 V19 M16.4 7.4 V19 M19.7 8.6 V19 M22.8 11.4 V20 M8.6 16.6 L12.4 21.8"),
            MIDDLE,
        ),
        "grabbing" => (
            hand("M13.1 13.6 V19 M16.4 12.9 V19 M19.7 13.3 V19 M22.8 14.6 V20 M10.6 17.8 L12.4 21"),
            MIDDLE,
        ),
        "not-allowed" => (
            lines(
                "M16 8.4 A7.6 7.6 0 1 0 16 23.6 A7.6 7.6 0 1 0 16 8.4 M10.7 10.7 L21.3 21.3",
                2.4,
            )
            .replace("'F'", "'#dc2626'"),
            MIDDLE,
        ),
        "text" => (lines(beam, 1.5), MIDDLE),
        "vertical-text" => (turned(90.0, &lines(beam, 1.5)), MIDDLE),
        "crosshair" => (
            lines("M16 6 V13 M16 19 V26 M6 16 H13 M19 16 H26 M16 16 h.01", 1.6),
            MIDDLE,
        ),
        "cell" => (lines("M16 9 V23 M9 16 H23", 3.6), MIDDLE),
        "ew-resize" => (lines(two_ways, 2.2), MIDDLE),
        "ns-resize" => (turned(90.0, &lines(two_ways, 2.2)), MIDDLE),
        "nwse-resize" => (turned(45.0, &lines(two_ways, 2.2)), MIDDLE),
        "nesw-resize" => (turned(-45.0, &lines(two_ways, 2.2)), MIDDLE),
        "col-resize" => (lines(around_line, 1.9), MIDDLE),
        "row-resize" => (turned(90.0, &lines(around_line, 1.9)), MIDDLE),
        "all-scroll" => (
            lines(
                "M16 6 V26 M6 16 H26 M12.9 8.6 L16 5.6 L19.1 8.6 M12.9 23.4 L16 26.4 L19.1 23.4 \
                 M8.6 12.9 L5.6 16 L8.6 19.1 M23.4 12.9 L26.4 16 L23.4 19.1",
                2.0,
            ),
            MIDDLE,
        ),
        // One sees through it, as what is below is what one wants to press.
        FINGER => (
            "<circle cx='16' cy='16' r='11' fill='F' fill-opacity='.3' stroke='O' stroke-width='3'/>\
             <circle cx='16' cy='16' r='11' fill='none' stroke='F' stroke-opacity='.75' stroke-width='1.2'/>"
                .to_owned(),
            MIDDLE,
        ),
        "zoom-in" => (
            lines(&format!("{glass} M11.2 14 H16.8 M14 11.2 V16.8"), 1.9),
            (14.0, 14.0),
        ),
        "zoom-out" => (lines(&format!("{glass} M11.2 14 H16.8"), 1.9), (14.0, 14.0)),
        _ => return None,
    })
}

/// Whether it moves while nothing else does
pub fn is_animated(name: &str) -> bool {
    matches!(name, "wait" | "progress")
}

/// `turn` is from 0 to 1, for those that turn. `None` if there is no such shape.
pub fn draw(name: &str, scale: f32, look: &Look, turn: f32) -> Option<Picture> {
    let (content, hotspot) = content(shape_of(name), turn)?;
    let clean = |color: &str| color.replace(['\'', '<', '&'], "");
    let content = content
        .replace("'O'", &format!("'{}'", clean(&look.outline)))
        .replace("'F'", &format!("'{}'", clean(&look.fill)));
    let svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {SIZE} {SIZE}'>\
         <filter id='s' filterUnits='userSpaceOnUse' x='0' y='0' width='{SIZE}' height='{SIZE}'>\
         <feDropShadow dx='0' dy='.8' stdDeviation='.8' flood-color='#000' flood-opacity='.35'/></filter>\
         <g filter='url(#s)' stroke-linejoin='round' stroke-linecap='round'>{content}</g></svg>"
    );
    let tree = Tree::from_str(&svg, &Options::default(), &Resolvers::default()).ok()?;
    let size = (SIZE * scale).ceil().max(1.0) as u32;
    let mut pixels = Pixmap::new(size, size)?;
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    let place = |at: f32| ((at * scale) as u32).min(size - 1);
    Some(Picture {
        width: size,
        height: size,
        hotspot: (place(hotspot.0), place(hotspot.1)),
        pixels: pixels.take(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_can_be_drawn() {
        for name in NAMES.into_iter().chain(["move", "se-resize", FINGER]) {
            let picture = draw(name, 1.5, &Look::default(), 0.3).expect(name);
            assert_eq!((picture.width, picture.pixels.len()), (48, 48 * 48 * 4));
            let alpha = |x, y| picture.pixels[((y * 48 + x) * 4 + 3) as usize];
            // Nothing is cut off, apart from a shadow.
            let edges =
                (0..48).flat_map(|i| [alpha(i, 0), alpha(i, 47), alpha(0, i), alpha(47, i)]);
            assert!(edges.max() < Some(60), "{name} is too large");
        }
        assert!(draw("nothing", 1.0, &Look::default(), 0.0).is_none());
    }

    #[test]
    fn they_point_at_something() {
        for name in ["default", "pointer", "text", "copy"] {
            let picture = draw(name, 2.0, &Look::default(), 0.0).unwrap();
            let (x, y) = picture.hotspot;
            let pixel = &picture.pixels[((y * picture.width + x) * 4) as usize..][..4];
            assert!(pixel[3] > 200, "{name} points at nothing");
        }
    }
}
