//! Where on the screen something goes.

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// How close to the edges of the screen it may be.
pub const EDGE: f64 = 8.0;

/// Between a button and its menu
const GAP: f64 = 4.0;

/// How far the first item is from the top of its menu, with its border
const INSET: f64 = 5.0;

fn clamp(at: f64, length: f64, screen: f64) -> f64 {
    at.min(screen - EDGE - length).max(EDGE)
}

/// Below something, or above it if there is more space.
pub fn below(anchor: Rect, size: (f64, f64), screen: (f64, f64)) -> (f64, f64) {
    let gap = if anchor.h > 0.0 { GAP } else { 0.0 };
    let after = anchor.y + anchor.h + gap;
    let before = anchor.y - gap - size.1;
    let space = screen.1 - EDGE - anchor.y - anchor.h;
    let y = match after + size.1 > screen.1 - EDGE && anchor.y - EDGE > space {
        true => before,
        false => after,
    };
    (
        clamp(anchor.x, size.0, screen.0),
        clamp(y, size.1, screen.1),
    )
}

/// Next to an item of a menu: to the right, unless there is no space.
pub fn beside(item: Rect, size: (f64, f64), screen: (f64, f64)) -> (f64, f64) {
    let right = item.x + item.w + 1.0;
    let left = item.x - size.0 - 1.0;
    let x = match right + size.0 > screen.0 - EDGE && left >= EDGE {
        true => left,
        false => right,
    };
    (
        clamp(x, size.0, screen.0),
        clamp(item.y - INSET, size.1, screen.1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_stay_on_the_screen() {
        let screen = (1000.0, 800.0);
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let size = (200.0, 300.0);
        assert_eq!(
            below(rect(50.0, 50.0, 80.0, 30.0), size, screen),
            (50.0, 84.0)
        );
        assert_eq!(
            below(rect(50.0, 700.0, 80.0, 30.0), size, screen),
            (50.0, 396.0)
        );
        // A click in the corner
        assert_eq!(
            below(rect(990.0, 790.0, 0.0, 0.0), size, screen),
            (792.0, 490.0)
        );
        // Too high for either side
        let high = below(rect(0.0, 300.0, 80.0, 30.0), (200.0, 700.0), screen);
        assert_eq!(high, (8.0, 92.0));
        assert_eq!(
            beside(rect(100.0, 100.0, 190.0, 28.0), size, screen),
            (291.0, 95.0)
        );
        assert_eq!(
            beside(rect(700.0, 700.0, 190.0, 28.0), size, screen),
            (499.0, 492.0)
        );
    }
}
