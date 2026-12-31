//! `select`: a box with an arrow. What one can choose is in a real menu, which `messages.rs` opens.

use super::*;

/// The whole box of one in which nobody can type, and the arrow at its right end
const READ_ONLY: i32 = 5;
const ARROW: i32 = 6;

fn arrow(d: &Drawing) -> i32 {
    d.px(17.0)
}

pub fn size(d: &Drawing) -> [i32; 2] {
    let choices = d.props.choices();
    let labels = choices.iter().map(|(_, label)| *label);
    let all = labels.chain(d.props.get("placeholder"));
    let widest = all.map(|text| d.text_size(text)[0]).max().unwrap_or(0);
    let width = match d.props.number("width") {
        Some(width) => d.px(width as f32),
        None => widest + arrow(d) + d.px(12.0),
    };
    [width, d.height()]
}

pub fn draw(d: &mut Drawing) {
    let [width, height] = d.size;
    let (state, arrow) = (d.state(0), arrow(d));
    let line = d.px(1.0);
    // Without visual styles, only the button is pressed.
    let has_box = d.theme.has_part(Class::Combobox, READ_ONLY, d.dpi);
    d.part(Class::Combobox, (READ_ONLY, state), [0, 0, width, height]);
    let (state_of_arrow, at) = match has_box {
        true => (NORMAL, [width - arrow - line, 0, arrow, height]),
        false => (
            state,
            [width - arrow - 2 * line, 2 * line, arrow, height - 4 * line],
        ),
    };
    d.part(Class::Combobox, (ARROW, state_of_arrow), at);
    let choices = d.props.choices();
    let chosen = choices.iter().find(|(value, _)| Some(*value) == d.value);
    let text = chosen
        .map(|(_, label)| *label)
        .or(d.props.get("placeholder"));
    let color = d.ink_on(Class::Combobox, (READ_ONLY, state));
    let left = d.px(5.0);
    let rest = [left, 0, width - arrow - left - line, height];
    d.text(text.unwrap_or_default(), color, Align::Start, rest);
    let inside = d.px(3.0);
    d.focus([
        inside,
        inside,
        width - arrow - 2 * inside,
        height - 2 * inside,
    ]);
}

pub fn hit(d: &Drawing, x: i32, y: i32) -> Option<usize> {
    whole(d, x, y)
}
