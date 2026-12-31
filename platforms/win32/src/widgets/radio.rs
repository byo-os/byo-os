//! `radio-group`: one of several, each with a circle, below or next to each other

use super::*;

const PART: i32 = 2;

/// Where each of them is
pub fn places(d: &Drawing) -> Vec<[i32; 4]> {
    let glyph = checkbox::glyph(d, PART);
    let is_inline = d.props.has("inline");
    let (mut x, mut y) = (0, 0);
    let mut places = Vec::new();
    for (_, label) in d.props.choices() {
        let [width, height] = d.text_size(label);
        let (width, height) = (glyph + d.px(6.0) + width, height.max(glyph) + d.px(4.0));
        places.push([x, y, width, height]);
        match is_inline {
            true => x += width + d.px(12.0),
            false => y += height + d.px(2.0),
        }
    }
    places
}

pub fn size(d: &Drawing) -> [i32; 2] {
    let places = places(d);
    let right = places.iter().map(|[x, _, w, _]| x + w).max();
    let bottom = places.iter().map(|[_, y, _, h]| y + h).max();
    [right.unwrap_or(0), bottom.unwrap_or(0)]
}

pub fn draw(d: &mut Drawing) {
    let glyph = checkbox::glyph(d, PART);
    let gap = d.px(4.0);
    let choices = d.props.choices();
    let has_value = choices.iter().any(|(value, _)| Some(*value) == d.value);
    for (i, ([x, y, w, h], (value, label))) in places(d).into_iter().zip(choices).enumerate() {
        let is_chosen = Some(value) == d.value;
        let state = d.state(i) + if is_chosen { 4 } else { 0 };
        let circle = [x, y + (h - glyph) / 2, glyph, glyph];
        d.part(Class::Button, (PART, state), circle);
        let rest = [x + glyph + gap, y, w - glyph - gap, h];
        d.text(label, d.ink(), Align::Start, rest);
        if is_chosen || !has_value && i == 0 {
            d.focus(rest);
        }
    }
}

pub fn hit(d: &Drawing, x: i32, y: i32) -> Option<usize> {
    let mut all = places(d).into_iter();
    all.position(|[left, top, w, h]| x >= left && y >= top && x < left + w && y < top + h)
}
