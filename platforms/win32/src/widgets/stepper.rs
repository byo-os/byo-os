//! `stepper`: a value with two small arrows, one above the other

use super::*;

fn arrows(d: &Drawing) -> i32 {
    d.px(17.0)
}

pub fn size(d: &Drawing) -> [i32; 2] {
    let text = d.props.get("text").map_or(0, |text| {
        (d.text_size(text)[0] + d.px(12.0)).max(d.px(40.0))
    });
    [text + arrows(d), d.height()]
}

pub fn draw(d: &mut Drawing) {
    let [width, height] = d.size;
    let (wide, half) = (arrows(d), height / 2);
    let mut inside = 0;
    if let Some(text) = d.props.get("text") {
        // The arrows are in the frame of the text.
        let state = if d.props.has("disabled") {
            DISABLED
        } else {
            NORMAL
        };
        d.part(Class::Edit, (6, state), [0, 0, width, height]);
        inside = d.px(1.0);
        let left = d.px(5.0);
        let color = d.ink_on(Class::Edit, (1, state));
        d.text(
            text,
            color,
            Align::Start,
            [left, 0, width - wide - left, height],
        );
        let line = d.px(3.0);
        d.focus([line, line, width - wide - 2 * line, height - 2 * line]);
    } else {
        d.focus([0, 0, width, height]);
    }
    let x = width - wide;
    let wide = wide - inside;
    let up = [x, inside, wide, half - inside];
    let down = [x, half, wide, height - half - inside];
    for (i, part, at) in [(0, 1, up), (1, 2, down)] {
        let state = if next(d, i).is_some() {
            d.state(i)
        } else {
            DISABLED
        };
        d.part(Class::Spin, (part, state), at);
    }
}

pub fn hit(d: &Drawing, x: i32, y: i32) -> Option<usize> {
    whole(d, x, y)?;
    (x >= d.size[0] - arrows(d)).then_some(usize::from(y >= d.size[1] / 2))
}

/// The value after one step up or down, if there is another one
pub fn next(d: &Drawing, part: usize) -> Option<f64> {
    let value: f64 = d.value.and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let step = d.props.number("step").filter(|s| *s > 0.0).unwrap_or(1.0);
    let next = if part == 0 {
        value + step
    } else {
        value - step
    };
    let next = next
        .max(d.props.number("min").unwrap_or(f64::NEG_INFINITY))
        .min(d.props.number("max").unwrap_or(f64::INFINITY));
    // 0.1 + 0.2 isn't quite 0.3.
    let next = (next * 1e9).round() / 1e9;
    ((next - value).abs() > 1e-9).then_some(next)
}
