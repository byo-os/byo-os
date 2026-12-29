//! Buffers that clients have drawn turned or mirrored, as a screen may be built in that way.
//! The compositor turns the view that shows them, so nothing is copied.

use byo::Prop;
use smithay::reexports::wayland_server::protocol::wl_output::Transform;
use smithay::utils::{Logical, Rectangle, Size};

use crate::out::length;

/// Whether width and height are the other way around
fn is_sideways(transform: Transform) -> bool {
    use Transform::{Flipped90, Flipped270};
    matches!(
        transform,
        Transform::_90 | Transform::_270 | Flipped90 | Flipped270
    )
}

/// How large it is once it is upright, or the other way around
pub fn size(transform: Transform, size: Size<f64, Logical>) -> Size<f64, Logical> {
    match is_sideways(transform) {
        true => (size.h, size.w).into(),
        false => size,
    }
}

/// Where a part of an upright picture of the size `whole` is in the buffer
pub fn to_buffer(
    transform: Transform,
    part: Rectangle<f64, Logical>,
    whole: Size<f64, Logical>,
) -> Rectangle<f64, Logical> {
    let (x, y) = (part.loc.x, part.loc.y);
    let right = whole.w - x - part.size.w;
    let bottom = whole.h - y - part.size.h;
    let loc = match transform {
        Transform::_90 => (y, right),
        Transform::_180 => (right, bottom),
        Transform::_270 => (bottom, x),
        Transform::Flipped => (right, y),
        Transform::Flipped90 => (y, x),
        Transform::Flipped180 => (x, bottom),
        Transform::Flipped270 => (bottom, right),
        _ => (x, y),
    };
    Rectangle::new(loc.into(), size(transform, part.size))
}

/// Props of a view that shows the buffer upright in `rect`. The view is as wide and high as the buffer
/// is, and turned around its center: first mirrored, then turned clockwise.
pub fn place(transform: Transform, rect: Rectangle<f64, Logical>) -> Vec<Prop> {
    let view = size(transform, rect.size);
    let mut props = vec![
        length("left", rect.loc.x),
        length("top", rect.loc.y),
        length("width", view.w),
        length("height", view.h),
    ];
    let (degrees, is_mirrored) = match transform {
        Transform::_90 => (90, false),
        Transform::_180 => (180, false),
        Transform::_270 => (270, false),
        Transform::Flipped => (0, true),
        Transform::Flipped90 => (270, true),
        Transform::Flipped180 => (180, true),
        Transform::Flipped270 => (90, true),
        _ => return props,
    };
    if view != rect.size {
        props.push(length("translate-x", (rect.size.w - view.w) / 2.0));
        props.push(length("translate-y", (rect.size.h - view.h) / 2.0));
    }
    if degrees != 0 {
        props.push(Prop::val("rotate", degrees.to_string()));
    }
    if is_mirrored {
        props.push(Prop::val("scale-x", "-1"));
    }
    props
}

/// The side of the view that is at the bottom, as classes such as `rounded-b` name it
pub fn bottom(transform: Transform) -> char {
    match transform {
        Transform::_90 | Transform::Flipped90 => 'r',
        Transform::_180 | Transform::Flipped180 => 't',
        Transform::_270 | Transform::Flipped270 => 'l',
        _ => 'b',
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::number;

    const ALL: [Transform; 8] = [
        Transform::Normal,
        Transform::_90,
        Transform::_180,
        Transform::_270,
        Transform::Flipped,
        Transform::Flipped90,
        Transform::Flipped180,
        Transform::Flipped270,
    ];

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rectangle<f64, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn parts_of_buffers() {
        // The upper left corner of 40 × 30
        let whole = Size::from((40.0, 30.0));
        let corner = rect(0.0, 0.0, 10.0, 5.0);
        let parts = ALL.map(|t| to_buffer(t, corner, whole));
        let expected = [
            rect(0.0, 0.0, 10.0, 5.0),
            rect(0.0, 30.0, 5.0, 10.0),
            rect(30.0, 25.0, 10.0, 5.0),
            rect(25.0, 0.0, 5.0, 10.0),
            rect(30.0, 0.0, 10.0, 5.0),
            rect(0.0, 0.0, 5.0, 10.0),
            rect(0.0, 25.0, 10.0, 5.0),
            rect(25.0, 30.0, 5.0, 10.0),
        ];
        assert_eq!(parts, expected);
    }

    /// Whoever shows a view with these props has to see each part of the buffer where it belongs.
    #[test]
    fn views_show_what_is_in_the_buffer() {
        let shown = rect(100.0, 50.0, 40.0, 30.0);
        let point = rect(3.0, 7.0, 0.0, 0.0);
        for transform in ALL {
            let props = place(transform, shown);
            let get = |name| number(&props, name).unwrap_or(0.0);
            let (w, h) = (get("width"), get("height"));
            let there = to_buffer(transform, point, shown.size).loc;
            // From the center of the view, as the compositor turns it
            let (x, y) = (there.x - w / 2.0, there.y - h / 2.0);
            let x = if get("scale-x") < 0.0 { -x } else { x };
            let (x, y) = match get("rotate") as i32 {
                90 => (-y, x),
                180 => (-x, -y),
                270 => (y, -x),
                _ => (x, y),
            };
            let x = x + get("left") + w / 2.0 + get("translate-x");
            let y = y + get("top") + h / 2.0 + get("translate-y");
            assert_eq!((x, y), (103.0, 57.0), "{transform:?}");
        }
    }

    #[test]
    fn ordinary_ones_are_not_turned() {
        let props = place(Transform::Normal, rect(1.0, 2.0, 3.0, 4.0));
        assert_eq!(props.len(), 4);
        assert_eq!(bottom(Transform::Normal), 'b');
        // What is on the right goes to the bottom, a quarter clockwise.
        assert_eq!(bottom(Transform::_90), 'r');
    }
}
