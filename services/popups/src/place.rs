//! Where on the screen something goes.

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub type Point = (f64, f64);

impl Rect {
    /// Where something would be on a screen whose left and right are exchanged
    pub fn turned(self, screen: Rect) -> Rect {
        Rect {
            x: 2.0 * screen.x + screen.w - self.x - self.w,
            ..self
        }
    }

    /// With its two axes exchanged, for menus whose items are next to each other: what was at the right is below
    pub fn exchanged(self) -> Rect {
        Rect {
            x: self.y,
            y: self.x,
            w: self.h,
            h: self.w,
        }
    }

    pub fn has(&self, (x, y): Point) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

/// Nobody moves in a straight line.
const SLACK: f64 = 12.0;

/// Whether someone who moved from one point to another is on the way to an open submenu: the
/// second one is in the triangle between the first and the side of the submenu that is closer.
pub fn aims_at(from: Point, to: Point, menu: Rect) -> bool {
    let side = match menu.x >= from.0 {
        true => menu.x,
        false => menu.x + menu.w,
    };
    let (all, done) = (side - from.0, to.0 - from.0);
    // It has to get closer, too.
    if all == 0.0 || done / all <= 0.0 || done / all > 1.0 {
        return false;
    }
    let at = |corner: f64| from.1 + (corner - from.1) * done / all;
    let slack = SLACK.min(done.abs());
    (at(menu.y) - slack..=at(menu.y + menu.h) + slack).contains(&to.1)
}

/// How close to the edges of the screen it may be.
pub const EDGE: f64 = 8.0;

/// Between a button and its menu
pub const GAP: f64 = 4.0;

/// How far the first item is from the top of its menu, as `p-menu` says
const INSET: f64 = 6.0;

fn clamp(at: f64, length: f64, start: f64, screen: f64) -> f64 {
    at.min(start + screen - EDGE - length).max(start + EDGE)
}

/// Below something, or above it if there is more space.
pub fn below(anchor: Rect, size: (f64, f64), screen: Rect) -> (f64, f64) {
    let gap = if anchor.h > 0.0 { GAP } else { 0.0 };
    let after = anchor.y + anchor.h + gap;
    let before = anchor.y - gap - size.1;
    let bottom = screen.y + screen.h;
    let space = bottom - EDGE - anchor.y - anchor.h;
    let y = match after + size.1 > bottom - EDGE && anchor.y - screen.y - EDGE > space {
        true => before,
        false => after,
    };
    (
        clamp(anchor.x, size.0, screen.x, screen.w),
        clamp(y, size.1, screen.y, screen.h),
    )
}

/// As far down as something can start that still has its end on the screen
pub fn up_to_the_end(y: f64, height: f64, screen: Rect) -> f64 {
    clamp(y, height, screen.y, screen.h)
}

/// How much of a menu that someone has moved can always be reached
const REST: f64 = 40.0;

/// Where a menu goes that someone has moved. Its title stays on the screen, or it couldn't come back.
pub fn within((x, y): Point, screen: Rect) -> Point {
    let least = |at: f64, start: f64, length: f64| at.min(start + length - REST).max(start);
    (least(x, screen.x, screen.w), least(y, screen.y, screen.h))
}

/// Next to an item of a menu: to the right, unless there is no space.
pub fn beside(item: Rect, size: (f64, f64), screen: Rect) -> (f64, f64) {
    let right = item.x + item.w + 1.0;
    let left = item.x - size.0 - 1.0;
    let x = match right + size.0 > screen.x + screen.w - EDGE && left >= screen.x + EDGE {
        true => left,
        false => right,
    };
    (
        clamp(x, size.0, screen.x, screen.w),
        clamp(item.y - INSET, size.1, screen.y, screen.h),
    )
}

/// Below an item of a menu whose items go from top to bottom, or above it: what [`beside`] does, turned
pub fn beside_turned(item: Rect, (w, h): (f64, f64), screen: Rect) -> Point {
    let (y, x) = beside(item.exchanged(), (h, w), screen.exchanged());
    (x, y)
}

/// [`below`] if the interface is turned: at the right of what has opened it, or else at its left
pub fn below_turned(anchor: Rect, (w, h): (f64, f64), screen: Rect) -> Point {
    let (y, x) = below(anchor.exchanged(), (h, w), screen.exchanged());
    (x, y)
}

/// [`aims_at`] for such a menu
pub fn aims_at_turned(from: Point, to: Point, menu: Rect) -> bool {
    aims_at((from.1, from.0), (to.1, to.0), menu.exchanged())
}

/// Where [`below`] or [`beside`] puts something if people read from right to left: it ends where the other begins, and submenus open
/// to the left.
pub fn turned(
    place: fn(Rect, (f64, f64), Rect) -> Point,
    anchor: Rect,
    size: (f64, f64),
    screen: Rect,
) -> Point {
    let (x, y) = place(anchor.turned(screen), size, screen);
    let (w, h) = size;
    (Rect { x, y, w, h }.turned(screen).x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_the_way_to_a_submenu() {
        let menu = Rect {
            x: 300.0,
            y: 100.0,
            w: 200.0,
            h: 300.0,
        };
        let from = (200.0, 110.0);
        assert!(aims_at(from, (230.0, 150.0), menu));
        assert!(aims_at(from, (205.0, 112.0), menu));
        // Down, away, or too steep
        assert!(!aims_at(from, (200.0, 140.0), menu));
        assert!(!aims_at(from, (190.0, 140.0), menu));
        assert!(!aims_at(from, (205.0, 160.0), menu));
        // One to the left
        let from = (600.0, 390.0);
        assert!(aims_at(from, (560.0, 350.0), menu));
        assert!(!aims_at(from, (620.0, 350.0), menu));
    }

    #[test]
    fn submenus_below_items() {
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let screen = rect(0.0, 0.0, 1000.0, 800.0);
        let size = (300.0, 200.0);
        let item = rect(400.0, 100.0, 28.0, 180.0);
        assert_eq!(beside_turned(item, size, screen), (394.0, 281.0));
        // Above, if there is no space
        let item = rect(400.0, 500.0, 28.0, 180.0);
        assert_eq!(beside_turned(item, size, screen), (394.0, 299.0));
        let menu = rect(394.0, 281.0, 300.0, 200.0);
        assert!(aims_at_turned((410.0, 200.0), (450.0, 230.0), menu));
        assert!(!aims_at_turned((410.0, 200.0), (450.0, 200.0), menu));
    }

    #[test]
    fn menus_next_to_buttons() {
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let screen = rect(0.0, 0.0, 1000.0, 800.0);
        let size = (100.0, 200.0);
        let button = rect(400.0, 100.0, 24.0, 90.0);
        assert_eq!(below_turned(button, size, screen), (428.0, 100.0));
        // At its left, if there is no space
        let button = rect(950.0, 700.0, 24.0, 90.0);
        assert_eq!(below_turned(button, size, screen), (846.0, 592.0));
    }

    #[test]
    fn menus_open_to_the_left() {
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let screen = rect(1000.0, 0.0, 1000.0, 800.0);
        let size = (200.0, 300.0);
        let button = rect(1500.0, 50.0, 80.0, 30.0);
        assert_eq!(turned(below, button, size, screen), (1380.0, 84.0));
        let click = rect(1500.0, 50.0, 0.0, 0.0);
        assert_eq!(turned(below, click, size, screen), (1300.0, 50.0));
        let item = rect(1500.0, 100.0, 190.0, 28.0);
        assert_eq!(turned(beside, item, size, screen), (1299.0, 94.0));
        // There is only space at the right.
        let item = rect(1100.0, 100.0, 190.0, 28.0);
        assert_eq!(turned(beside, item, size, screen), (1291.0, 94.0));
    }

    #[test]
    fn menus_stay_on_the_screen() {
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let screen = rect(0.0, 0.0, 1000.0, 800.0);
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
            (291.0, 94.0)
        );
        assert_eq!(
            beside(rect(700.0, 700.0, 190.0, 28.0), size, screen),
            (499.0, 492.0)
        );
        assert_eq!(within((-30.0, 20.0), screen), (0.0, 20.0));
        assert_eq!(within((990.0, 900.0), screen), (960.0, 760.0));
        assert_eq!(up_to_the_end(20.0, 300.0, screen), 20.0);
        assert_eq!(up_to_the_end(700.0, 300.0, screen), 492.0);
        // On one to the left of the main one
        let screen = rect(-600.0, 0.0, 600.0, 500.0);
        assert_eq!(
            below(rect(-50.0, 450.0, 40.0, 30.0), size, screen),
            (-208.0, 146.0)
        );
        assert_eq!(
            beside(rect(-250.0, 100.0, 190.0, 28.0), size, screen),
            (-451.0, 94.0)
        );
    }
}
