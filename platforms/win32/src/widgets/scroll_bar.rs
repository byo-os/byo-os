//! `scroll-bar`: two buttons with arrows, and a thumb between them

use super::*;

/// The button towards the start, the track before the thumb, that after it, and the button towards the end
const LESS: usize = 0;
const PAGE_LESS: usize = 1;
const PAGE_MORE: usize = 2;
const MORE: usize = 3;
pub const THUMB: usize = 4;

/// All parts look a bit different while the pointer is on any of them.
const HOVERED: i32 = 5;
/// How many pixels a button scrolls
const STEP: f64 = 48.0;
/// How much of what one sees a press on the track goes on by
const PAGE: f64 = 0.9;
/// How many times as far away as the bar is wide the pointer can be while it drags the thumb. Then that goes back to
/// where it was, as in all windows.
const FAR: f32 = 8.0;

fn is_vertical(d: &Drawing) -> bool {
    d.props.get("direction") != Some("horizontal")
}

/// How long it is, and how wide
fn lengths(d: &Drawing) -> (i32, i32) {
    match is_vertical(d) {
        true => (d.size[1], d.size[0]),
        false => (d.size[0], d.size[1]),
    }
}

fn most(d: &Drawing) -> f64 {
    d.props.number("max").unwrap_or(0.0).max(0.0)
}

fn now(d: &Drawing) -> f64 {
    let value = d.value.and_then(|v| v.parse().ok()).unwrap_or(0.0);
    f64::clamp(value, 0.0, most(d))
}

/// Where the track and the thumb begin, and how long they are. There is no thumb if there is nothing to scroll, or no space.
struct Places {
    button: i32,
    track: i32,
    thumb: Option<(i32, i32)>,
}

fn places(d: &Drawing) -> Places {
    let (length, width) = lengths(d);
    let button = width.min(length / 2);
    let track = length - 2 * button;
    let (most, page) = (most(d), d.props.number("page").unwrap_or(0.0).max(1.0));
    let size = (f64::from(track) * page / (most + page)).round() as i32;
    let size = size.max(width / 2);
    let thumb = (most > 0.0 && size < track).then(|| {
        let way = f64::from(track - size);
        (button + (now(d) / most * way).round() as i32, size)
    });
    Places {
        button,
        track,
        thumb,
    }
}

pub fn size(d: &Drawing) -> [i32; 2] {
    let (width, length) = (d.px(17.0), d.px(51.0));
    match is_vertical(d) {
        true => [width, length],
        false => [length, width],
    }
}

pub fn draw(d: &mut Drawing) {
    let is_vertical = is_vertical(d);
    let (length, width) = lengths(d);
    let places = places(d);
    let is_hovered = d.hover.is_some() || d.pressed.is_some();
    let at = |start: i32, length: i32| match is_vertical {
        true => [0, start, width, length],
        false => [start, 0, length, width],
    };
    let state = |d: &Drawing, part: usize| match d.state(part) {
        _ if places.thumb.is_none() => DISABLED,
        NORMAL if is_hovered => HOVERED,
        state => state,
    };
    let (start, end) = (places.button, places.button + places.track);
    let (from, to) = match places.thumb {
        Some((from, size)) => (from, from + size),
        None => (end, end),
    };
    let (thumb, before, after) = match is_vertical {
        true => (3, 7, 6),
        false => (2, 5, 4),
    };
    for (which, part, start, end) in [
        (PAGE_LESS, before, start, from),
        (PAGE_MORE, after, to, end),
    ] {
        d.part(
            Class::ScrollBar,
            (part, state(d, which)),
            at(start, end - start),
        );
    }
    // All arrows are one part: four states for each way, and then those for `HOVERED`.
    for (which, way, start) in [(LESS, 0, 0), (MORE, 1, length - places.button)] {
        let way = way + if is_vertical { 0 } else { 2 };
        let state = match state(d, which) {
            HOVERED => 17 + way,
            state => 4 * way + state,
        };
        d.part(Class::ScrollBar, (1, state), at(start, places.button));
    }
    if let Some((from, size)) = places.thumb {
        d.part(Class::ScrollBar, (thumb, state(d, THUMB)), at(from, size));
    }
}

pub fn hit(d: &Drawing, x: i32, y: i32) -> Option<usize> {
    whole(d, x, y)?;
    let places = places(d);
    let (from, size) = places.thumb?;
    let along = if is_vertical(d) { y } else { x };
    Some(match along {
        at if at < places.button => LESS,
        at if at >= places.button + places.track => MORE,
        at if at < from => PAGE_LESS,
        at if at >= from + size => PAGE_MORE,
        _ => THUMB,
    })
}

/// Where along the bar the pointer has taken the thumb, and the value then
#[derive(Clone, Copy, Debug, Default)]
pub struct Grip {
    from: f32,
    value: f64,
}

pub fn grip(d: &Drawing, x: f32, y: f32) -> Grip {
    Grip {
        from: if is_vertical(d) { y } else { x },
        value: now(d),
    }
}

/// The value while the thumb is dragged to this point
pub fn value_at(d: &Drawing, grip: Grip, x: f32, y: f32) -> f64 {
    let (along, across) = if is_vertical(d) { (y, x) } else { (x, y) };
    let places = places(d);
    let Some((_, size)) = places.thumb else {
        return now(d);
    };
    let (_, width) = lengths(d);
    let middle = width as f32 / 2.0;
    if (across - middle).abs() > FAR * width as f32 {
        return grip.value;
    }
    let way = f64::from(places.track - size);
    let value = grip.value + f64::from(along - grip.from) / way * most(d);
    value.clamp(0.0, most(d))
}

/// The value after a press on a button or the track, if that is another one
pub fn next(d: &Drawing, part: usize) -> Option<f64> {
    let page = d.props.number("page").unwrap_or(0.0) * PAGE;
    let step = match part {
        LESS => -STEP,
        PAGE_LESS => -page,
        PAGE_MORE => page,
        MORE => STEP,
        _ => return None,
    };
    let before = now(d);
    let next = (before + step).clamp(0.0, most(d));
    (next != before).then_some(next)
}
