//! `segmented`: one of several, as buttons in a toolbar

use super::*;

/// Where each begins and how wide it is. They share the space that there is.
pub fn places(d: &Drawing) -> Vec<(i32, i32)> {
    let wanted = widths(d);
    let more = (d.size[0] - wanted.iter().sum::<i32>()) / (wanted.len() as i32).max(1);
    let mut x = 0;
    let mut places = Vec::new();
    for width in wanted {
        let width = (width + more).max(1);
        places.push((x, width));
        x += width;
    }
    places
}

fn widths(d: &Drawing) -> Vec<i32> {
    let choices = d.props.choices().into_iter();
    choices
        .map(|(_, label)| d.text_size(label)[0] + 2 * d.px(10.0))
        .collect()
}

pub fn size(d: &Drawing) -> [i32; 2] {
    [widths(d).iter().sum(), d.height()]
}

pub fn draw(d: &mut Drawing) {
    let height = d.size[1];
    let line = d.px(2.0);
    let all = places(d).into_iter().zip(d.props.choices()).enumerate();
    for (i, ((x, width), (value, label))) in all {
        let is_chosen = Some(value) == d.value;
        let state = match (d.state(i), is_chosen) {
            (NORMAL | DISABLED, true) => 5,
            (HOT, true) => 6,
            (state, _) => state,
        };
        if let Some((class, part)) = tool::flat(d, 1, state) {
            d.part(class, part, [x, 0, width, height]);
        }
        let inner = [x + line, line, width - 2 * line, height - 2 * line];
        d.text(label, d.ink(), Align::Center, inner);
        if is_chosen {
            d.focus(inner);
        }
    }
}

pub fn hit(d: &Drawing, x: i32, y: i32) -> Option<usize> {
    whole(d, x, y)?;
    let mut all = places(d).into_iter();
    all.position(|(left, width)| x >= left && x < left + width)
}
