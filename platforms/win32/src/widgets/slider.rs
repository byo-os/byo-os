//! `slider`: a line with a thumb, with a label and its value above

use super::*;

struct Places {
    /// How high the texts above it are, with what is below them
    above: i32,
    thumb: [i32; 2],
    /// The number of the part: with lines below it, the thumb points down.
    part: i32,
}

fn places(d: &Drawing) -> Places {
    let has_text = d.props.get("label").is_some() || d.props.get("text").is_some();
    let above = if has_text {
        d.text_size("")[1] + d.px(3.0)
    } else {
        0
    };
    let part = if has_lines(d) { 4 } else { 3 };
    let size = d.theme.part_size(Class::Trackbar, part, d.dpi);
    Places {
        above,
        thumb: size.unwrap_or([d.px(11.0), d.px(21.0)]),
        part,
    }
}

fn has_lines(d: &Drawing) -> bool {
    d.props.number("ticks").is_some_and(|n| n >= 1.0) || d.props.number("mark").is_some()
}

pub fn size(d: &Drawing) -> [i32; 2] {
    let places = places(d);
    let lines = if has_lines(d) { d.px(6.0) } else { 0 };
    [d.px(160.0), places.above + places.thumb[1] + lines]
}

/// How far a value is on the way to the end
fn part_of(d: &Drawing, value: f64) -> f64 {
    let (min, max) = d.props.range();
    if max > min {
        ((value - min) / (max - min)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub fn draw(d: &mut Drawing) {
    let places = places(d);
    let [width, height] = d.size;
    let [w, h] = places.thumb;
    let top = places.above;
    if top > 0 {
        let color = d.ink();
        let line = top - d.px(3.0);
        let text = d.props.get("text").unwrap_or_default();
        let taken = d.text_size(text)[0] + d.px(8.0);
        d.text(
            d.props.label(),
            color,
            Align::Start,
            [0, 0, width - taken, line],
        );
        d.text(text, color, Align::End, [0, 0, width, line]);
    }
    let length = (width - w).max(0);
    let x_of = |part: f64| (part * f64::from(length)).round() as i32;
    let value = d.value.and_then(|v| v.parse().ok());
    let value = part_of(d, value.unwrap_or(d.props.range().0));
    let thick = d.px(4.0);
    d.part(
        Class::Trackbar,
        (1, 1),
        [0, top + (h - thick) / 2, width, thick],
    );
    // More than there are pixels would only be a bar.
    let ticks = d.props.number("ticks").unwrap_or(0.0).max(0.0) as i32;
    let count = ticks.min(length / 3);
    let mut lines: Vec<f64> = (0..count)
        .map(|i| {
            if count == 1 {
                0.5
            } else {
                f64::from(i) / f64::from(count - 1)
            }
        })
        .collect();
    lines.extend(d.props.number("mark").map(|mark| part_of(d, mark)));
    let line = d.px(1.0);
    for part in lines {
        let at = [x_of(part) + w / 2, top + h + line, line, d.px(4.0)];
        d.part(Class::Trackbar, (9, 1), at);
    }
    let state = match d.state(0) {
        // Here, 4 is the focus.
        DISABLED => 5,
        state => state,
    };
    d.part(
        Class::Trackbar,
        (places.part, state),
        [x_of(value), top, w, h],
    );
    d.focus([0, top, width, height - top]);
}

pub fn hit(d: &Drawing, x: i32, y: i32) -> Option<usize> {
    whole(d, x, y).filter(|_| y >= places(d).above)
}

/// The value at a point
pub fn value_at(d: &Drawing, x: f32) -> f64 {
    let [w, _] = places(d).thumb;
    let (min, max) = d.props.range();
    let length = (d.size[0] - w).max(1);
    let part = (f64::from(x) - f64::from(w) / 2.0) / f64::from(length);
    min + part.clamp(0.0, 1.0) * (max - min)
}
