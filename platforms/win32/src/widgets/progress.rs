//! `progress-bar`: how far something is, or that nobody knows

use super::*;

/// How long the moving part takes to get across, in seconds
const ROUND: f32 = 2.0;

/// How much of the bar the moving part is
const PART: f32 = 0.3;

fn above(d: &Drawing) -> i32 {
    let has_text = d.props.get("label").is_some() || d.props.get("detail").is_some();
    if has_text {
        d.text_size("")[1] + d.px(4.0)
    } else {
        0
    }
}

fn thick(d: &Drawing) -> i32 {
    d.px(match d.props.get("size") {
        Some("sm") => 8.0,
        Some("lg") => 20.0,
        Some("xl") => 24.0,
        _ => 15.0,
    })
}

pub fn size(d: &Drawing) -> [i32; 2] {
    [d.px(160.0), above(d) + thick(d)]
}

pub fn draw(d: &mut Drawing) {
    let [width, height] = d.size;
    let top = above(d);
    if top > 0 {
        let color = d.ink();
        let line = top - d.px(4.0);
        let detail = d.props.get("detail").unwrap_or_default();
        let taken = d.text_size(detail)[0] + d.px(8.0);
        d.text(
            d.props.label(),
            color,
            Align::Start,
            [0, 0, width - taken, line],
        );
        d.text(detail, color, Align::End, [0, 0, width, line]);
    }
    let thick = thick(d).min(height - top);
    d.part(Class::Progress, (1, 1), [0, top, width, thick]);
    let state = match d.props.get("state") {
        Some("error") => 2,
        Some("paused") => 3,
        _ => 1,
    };
    let (from, to) = match d.value.and_then(|v| v.parse::<f32>().ok()) {
        Some(value) => (0.0, value.clamp(0.0, 1.0)),
        // It doesn't move while something is wrong.
        None if state != 1 => (0.0, 1.0),
        None => {
            let at = (d.time / ROUND).fract() * (1.0 + PART) - PART;
            (at.max(0.0), (at + PART).min(1.0))
        }
    };
    let line = d.px(1.0);
    let room = (width - 2 * line) as f32;
    let [from, to] = [from, to].map(|part| (part * room).round() as i32);
    let at = [line + from, top + line, to - from, thick - 2 * line];
    d.part(Class::Progress, (5, state), at);
}

/// Nobody can do anything with it.
pub fn hit(_: &Drawing, _: i32, _: i32) -> Option<usize> {
    None
}
