//! `tabs`: the row of them. Their pages are ours, and begin a bit above the end of this, so the tab that is chosen covers the
//! line around the page.

use super::*;

fn widths(d: &Drawing) -> Vec<i32> {
    let choices = d.props.choices().into_iter();
    choices
        .map(|(_, label)| d.text_size(label)[0] + 2 * d.px(8.0))
        .collect()
}

/// How much the one that is chosen is larger at each side
fn more(d: &Drawing) -> i32 {
    d.px(2.0)
}

/// Those that aren't chosen
pub fn places(d: &Drawing) -> Vec<[i32; 4]> {
    let more = more(d);
    let mut x = more;
    let all = widths(d).into_iter().map(|width| {
        let place = [x, more, width, (d.size[1] - 2 * more).max(1)];
        x += width;
        place
    });
    all.collect()
}

pub fn size(d: &Drawing) -> [i32; 2] {
    let more = more(d);
    [widths(d).iter().sum::<i32>() + 2 * more, d.height() + more]
}

pub fn draw(d: &mut Drawing) {
    let more = more(d);
    let chosen = |d: &Drawing, value: &str| Some(value) == d.value;
    // The one that is chosen covers those next to it.
    for is_front in [false, true] {
        let all = places(d).into_iter().zip(d.props.choices()).enumerate();
        for (i, (place, (value, label))) in all {
            if chosen(d, value) != is_front {
                continue;
            }
            let [x, y, width, height] = place;
            let outer = match is_front {
                true => [x - more, 0, width + 2 * more, d.size[1]],
                false => place,
            };
            match d.is_dark {
                // Windows only has bright ones.
                true => {
                    let state = match (d.state(i), is_front) {
                        (NORMAL | DISABLED, true) => 5,
                        (HOT, true) => 6,
                        (state, _) => state,
                    };
                    if let Some((class, part)) = tool::flat(d, 1, state) {
                        d.part(class, part, outer);
                    }
                }
                false => {
                    let state = match (d.state(i), is_front) {
                        (DISABLED, _) => 4,
                        (_, true) => 3,
                        (HOT, _) => 2,
                        _ => 1,
                    };
                    d.part(Class::Tab, (1, state), outer);
                }
            }
            let up = if is_front { more / 2 } else { 0 };
            d.text(label, d.ink(), Align::Center, [x, y - up, width, height]);
            if is_front {
                d.focus([x + 1, y + 1, width - 2, height - 2]);
            }
        }
    }
}

pub fn hit(d: &Drawing, x: i32, y: i32) -> Option<usize> {
    whole(d, x, y)?;
    let mut all = places(d).into_iter();
    all.position(|[left, _, width, _]| x >= left && x < left + width)
}
