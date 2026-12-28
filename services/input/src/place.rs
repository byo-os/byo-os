//! Where on the screen the window with candidates goes: below the caret, or above it.

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// How close to the edges of the screen it may be
pub const EDGE: f64 = 8.0;

/// Between the line and the window. What is being composed is underlined.
const GAP: f64 = 6.0;

/// About as high as a line
const LINE: f64 = 24.0;

impl Rect {
    /// The caret in something that doesn't say where it is, as well as anyone can guess
    pub fn last_line(self) -> Self {
        let h = self.h.min(LINE);
        Self {
            y: self.y + self.h - h,
            h,
            ..self
        }
    }

    pub fn moved(self, x: f64, y: f64) -> Self {
        Self {
            x: self.x + x,
            y: self.y + y,
            ..self
        }
    }

    /// Where nothing is known at all
    pub fn bottom_of((w, h): (f64, f64)) -> Self {
        Self {
            x: w / 3.0,
            y: (h - 4.0 * LINE).max(0.0),
            w: 0.0,
            h: LINE,
        }
    }
}

/// The corner of something of that size, and whether it is above the caret. Once it is, it stays there, so that it
/// doesn't jump when it gets smaller.
pub fn at_caret(
    caret: Rect,
    size: (f64, f64),
    screen: (f64, f64),
    was_above: bool,
) -> (f64, f64, bool) {
    let below = caret.y + caret.h + GAP;
    let above = caret.y - GAP - size.1;
    let has_space = below + size.1 <= screen.1 - EDGE;
    let has_more_above = caret.y > screen.1 - caret.y - caret.h;
    let is_above = (was_above && above >= EDGE) || (!has_space && has_more_above);
    let clamp = |at: f64, length: f64, screen: f64| at.min(screen - EDGE - length).max(EDGE);
    let y = if is_above { above } else { below };
    (
        clamp(caret.x, size.0, screen.0),
        clamp(y, size.1, screen.1),
        is_above,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_on_the_screen() {
        let screen = (1000.0, 800.0);
        let caret = |x, y| Rect {
            x,
            y,
            w: 1.0,
            h: 20.0,
        };
        let size = (200.0, 300.0);
        assert_eq!(
            at_caret(caret(50.0, 100.0), size, screen, false),
            (50.0, 126.0, false)
        );
        assert_eq!(
            at_caret(caret(50.0, 700.0), size, screen, false),
            (50.0, 394.0, true)
        );
        assert_eq!(at_caret(caret(990.0, 100.0), size, screen, false).0, 792.0);
        // It has become smaller, and would fit below.
        let small = (200.0, 40.0);
        assert_eq!(
            at_caret(caret(50.0, 700.0), small, screen, true),
            (50.0, 654.0, true)
        );
        // Too high for either side
        assert_eq!(
            at_caret(caret(0.0, 300.0), (200.0, 780.0), screen, false),
            (8.0, 12.0, false)
        );
    }

    #[test]
    fn without_a_caret() {
        let terminal = Rect {
            x: 10.0,
            y: 40.0,
            w: 800.0,
            h: 600.0,
        };
        assert_eq!(terminal.last_line().y, 616.0);
        assert_eq!(terminal.last_line().h, 24.0);
        assert_eq!(Rect::bottom_of((900.0, 600.0)).y, 504.0);
    }
}
