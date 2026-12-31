//! `checkbox`: a box with a label next to it

use super::*;

const PART: i32 = 3;

/// The side of the box, or of the circle of a radio button
pub fn glyph(d: &Drawing, part: i32) -> i32 {
    let size = d.theme.part_size(Class::Button, part, d.dpi);
    size.map_or(d.px(13.0), |[width, _]| width)
}

pub fn size(d: &Drawing) -> [i32; 2] {
    let [width, height] = d.text_size(d.props.label());
    let glyph = glyph(d, PART);
    let width = if width > 0 { width + d.px(6.0) } else { 0 };
    [glyph + width, height.max(glyph) + d.px(4.0)]
}

pub fn draw(d: &mut Drawing) {
    let [width, height] = d.size;
    let glyph = glyph(d, PART);
    let first = match d.value {
        Some("mixed") => 8,
        Some("true") => 4,
        _ => 0,
    };
    let state = first + d.state(0);
    let square = [0, (height - glyph) / 2, glyph, glyph];
    d.part(Class::Button, (PART, state), square);
    let gap = d.px(4.0);
    let rest = [glyph + gap, 0, width - glyph - gap, height];
    let label = d.props.label();
    d.text(label, d.ink(), Align::Start, rest);
    let line = d.px(1.0);
    let around = match label.is_empty() {
        true => square,
        false => [rest[0] - line, line, rest[2] + line, height - 2 * line],
    };
    d.focus(around);
}

pub fn hit(d: &Drawing, x: i32, y: i32) -> Option<usize> {
    whole(d, x, y)
}
