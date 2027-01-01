//! Where the part of a picture is that stays, and what happens to it while someone drags its edges.

use crate::look::{Crop, WHOLE};
use byo_kit::tr_later;

/// How close to an edge or corner the pointer has to be, in pixels
const NEAR: f64 = 14.0;

/// The smallest part of a side
const LEAST: f64 = 0.04;

/// Shapes that people can choose: `value=label`, and how wide they are for their height
pub const SHAPES: [(&str, &str, f64); 7] = [
    // Translators: A picture can be cut to any shape
    ("free", tr_later!("Freeform"), 0.0),
    ("original", tr_later!("shape", "Original"), 0.0),
    ("square", tr_later!("Square"), 1.0),
    ("5:4", "5:4", 1.25),
    ("4:3", "4:3", 4.0 / 3.0),
    ("3:2", "3:2", 1.5),
    ("16:9", "16:9", 16.0 / 9.0),
];

/// A rectangle in pixels
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    /// As large as possible in the middle of some space, with something around it.
    pub fn fit(size: (f64, f64), space: (f64, f64), margin: f64) -> Self {
        let free = |side: f64| (side - 2.0 * margin).max(1.0);
        let (width, height) = (size.0.max(1.0), size.1.max(1.0));
        let scale = (free(space.0) / width).min(free(space.1) / height);
        let (width, height) = (width * scale, height * scale);
        Self {
            x: (space.0 - width) / 2.0,
            y: (space.1 - height) / 2.0,
            width,
            height,
        }
    }

    /// Where a part of it is
    pub fn part(&self, crop: Crop) -> Self {
        Self {
            x: self.x + crop.x * self.width,
            y: self.y + crop.y * self.height,
            width: crop.width * self.width,
            height: crop.height * self.height,
        }
    }
}

/// What someone holds: the edges that move, -1 for left and top and 1 for right and bottom. Without any, it is all of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Handle {
    pub x: i8,
    pub y: i8,
}

/// What is below the pointer. With a shape that stays, only corners can be dragged.
pub fn hit(rect: Rect, (x, y): (f64, f64), has_shape: bool) -> Option<Handle> {
    let side = |at: f64, start: f64, length: f64| {
        // In a small one, both would be near.
        let near = NEAR.min(length / 3.0);
        match at - start {
            at if at < -NEAR || at > length + NEAR => None,
            at if at < near => Some(-1),
            at if at > length - near => Some(1),
            _ => Some(0),
        }
    };
    let handle = Handle {
        x: side(x, rect.x, rect.width)?,
        y: side(y, rect.y, rect.height)?,
    };
    let is_edge = (handle.x == 0) != (handle.y == 0);
    match is_edge && has_shape {
        true => Some(Handle { x: 0, y: 0 }),
        false => Some(handle),
    }
}

/// The pointer for that
pub fn cursor(handle: Handle) -> &'static str {
    match (handle.x, handle.y) {
        (0, 0) => "move",
        (_, 0) => "ew-resize",
        (0, _) => "ns-resize",
        (x, y) if x == y => "nwse-resize",
        _ => "nesw-resize",
    }
}

/// The crop after the pointer has moved by so much, as a part of the picture. `shape` is how wide it has to be for its
/// height, also in parts of the picture.
pub fn drag(old: Crop, handle: Handle, by: (f64, f64), shape: Option<f64>) -> Crop {
    if (handle.x, handle.y) == (0, 0) {
        return Crop {
            x: (old.x + by.0).clamp(0.0, (1.0 - old.width).max(0.0)),
            y: (old.y + by.1).clamp(0.0, (1.0 - old.height).max(0.0)),
            ..old
        };
    }
    // How much space there is from the edge that stays to the end
    let most = |side: i8, at: f64, length: f64| match side {
        -1 => at + length,
        1 => 1.0 - at,
        _ => length,
    };
    let (most_x, most_y) = (
        most(handle.x, old.x, old.width),
        most(handle.y, old.y, old.height),
    );
    let new = |side: i8, length: f64, by: f64, most: f64| match side {
        0 => length,
        side => (length + f64::from(side) * by).clamp(LEAST.min(most), most),
    };
    let mut width = new(handle.x, old.width, by.0, most_x);
    let mut height = new(handle.y, old.height, by.1, most_y);
    if let Some(shape) = shape {
        width = width.max(height * shape).min(most_x).min(most_y * shape);
        height = width / shape;
    }
    let start = |side: i8, at: f64, old: f64, new: f64| match side {
        -1 => at + old - new,
        _ => at,
    };
    Crop {
        x: start(handle.x, old.x, old.width, width).max(0.0),
        y: start(handle.y, old.y, old.height, height).max(0.0),
        width,
        height,
    }
}

/// The largest part in the middle of a picture with this shape, and the shape in parts of the picture. A picture that is higher
/// than wide gets the same shape upright.
pub fn shaped(name: &str, size: (f64, f64)) -> (Crop, Option<f64>) {
    let found = SHAPES.iter().find(|(n, ..)| *n == name);
    let own = size.0 / size.1;
    let shape = match found {
        Some(("original", ..)) => own,
        Some((_, _, shape)) if *shape > 0.0 && own < 1.0 => 1.0 / shape,
        Some((_, _, shape)) if *shape > 0.0 => *shape,
        _ => return (WHOLE, None),
    };
    let relative = shape / own;
    let (width, height) = (relative.min(1.0), (1.0 / relative).min(1.0));
    let crop = Crop {
        x: (1.0 - width) / 2.0,
        y: (1.0 - height) / 2.0,
        width,
        height,
    };
    (crop, Some(relative))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: Crop = Crop {
        x: 0.25,
        y: 0.25,
        width: 0.5,
        height: 0.5,
    };

    fn is_near(a: Crop, b: [f64; 4]) {
        let all = [a.x - b[0], a.y - b[1], a.width - b[2], a.height - b[3]];
        assert!(all.iter().all(|d| d.abs() < 1e-9), "{a:?} {b:?}");
    }

    #[test]
    fn in_some_space() {
        let rect = Rect::fit((400.0, 200.0), (220.0, 220.0), 10.0);
        let expected = Rect {
            x: 10.0,
            y: 60.0,
            width: 200.0,
            height: 100.0,
        };
        assert_eq!(rect, expected);
        assert_eq!(rect.part(HALF).x, 60.0);
        assert_eq!(rect.part(HALF).height, 50.0);
    }

    #[test]
    fn what_is_held() {
        let rect = Rect {
            x: 100.0,
            y: 100.0,
            width: 200.0,
            height: 100.0,
        };
        let at = |x, y| hit(rect, (x, y), false).map(|h| (h.x, h.y));
        assert_eq!(at(95.0, 95.0), Some((-1, -1)));
        assert_eq!(at(305.0, 150.0), Some((1, 0)));
        assert_eq!(at(200.0, 150.0), Some((0, 0)));
        assert_eq!(at(50.0, 150.0), None);
        let shaped = hit(rect, (305.0, 150.0), true).unwrap();
        assert_eq!(cursor(shaped), "move");
        assert_eq!(cursor(Handle { x: 1, y: -1 }), "nesw-resize");
    }

    #[test]
    fn dragging() {
        let handle = |x, y| Handle { x, y };
        is_near(
            drag(HALF, handle(0, 0), (0.5, -0.1), None),
            [0.5, 0.15, 0.5, 0.5],
        );
        is_near(
            drag(HALF, handle(-1, 0), (0.1, 9.0), None),
            [0.35, 0.25, 0.4, 0.5],
        );
        is_near(
            drag(HALF, handle(1, 1), (0.9, 0.1), None),
            [0.25, 0.25, 0.75, 0.6],
        );
        // It never turns inside out.
        is_near(
            drag(HALF, handle(-1, -1), (0.9, 0.9), None),
            [0.71, 0.71, 0.04, 0.04],
        );
        // With a shape, the other side goes along, but not further than there is space.
        is_near(
            drag(HALF, handle(1, 1), (0.2, 0.0), Some(1.0)),
            [0.25, 0.25, 0.7, 0.7],
        );
        is_near(
            drag(HALF, handle(-1, -1), (-9.0, 0.0), Some(2.0)),
            [0.0, 0.375, 0.75, 0.375],
        );
    }

    #[test]
    fn shapes() {
        let (crop, shape) = shaped("square", (400.0, 200.0));
        is_near(crop, [0.25, 0.0, 0.5, 1.0]);
        assert_eq!(shape, Some(0.5));
        // Upright, as the picture is
        let (crop, _) = shaped("3:2", (100.0, 200.0));
        is_near(crop, [0.0, 0.125, 1.0, 0.75]);
        assert_eq!(shaped("original", (3.0, 7.0)), (WHOLE, Some(1.0)));
        assert_eq!(shaped("free", (3.0, 7.0)), (WHOLE, None));
    }
}
