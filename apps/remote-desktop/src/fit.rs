//! Where the other screen is in the window.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    /// The other screen gets the size of the window.
    Match,
    /// All of it can be seen.
    #[default]
    Fit,
    /// A pixel is a pixel. If it is larger than the window, it moves with the pointer.
    Actual,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    /// Its own size, in its logical pixels
    pub size: (f64, f64),
    /// How much larger it is than that
    pub scale: f64,
}

/// `at` is where the pointer is in the view.
pub fn place(mode: Mode, view: (f64, f64), size: (f64, f64), at: (f64, f64)) -> Place {
    if view.0 < 1.0 || view.1 < 1.0 || size.0 < 1.0 || size.1 < 1.0 {
        return Place::default();
    }
    let fit = (view.0 / size.0).min(view.1 / size.1);
    let scale = match mode {
        Mode::Fit => fit,
        // Until the other one has got the new size, it isn't made larger.
        Mode::Match => fit.min(1.0),
        Mode::Actual => 1.0,
    };
    let side = |view: f64, size: f64, at: f64| {
        let free = view - size * scale;
        let part = if free < 0.0 {
            (at / view).clamp(0.0, 1.0)
        } else {
            0.5
        };
        (free * part).round()
    };
    Place {
        x: side(view.0, size.0, at.0),
        y: side(view.1, size.1, at.1),
        size,
        scale,
    }
}

impl Place {
    /// What is there on the other screen
    pub fn there(&self, x: f64, y: f64) -> (f64, f64) {
        let side = |at: f64, from: f64, size: f64| match self.scale > 0.0 {
            true => ((at - from) / self.scale).clamp(0.0, (size - 1.0).max(0.0)),
            false => 0.0,
        };
        (side(x, self.x, self.size.0), side(y, self.y, self.size.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_of_it_in_the_middle() {
        let place = place(Mode::Fit, (1000.0, 500.0), (400.0, 400.0), (0.0, 0.0));
        assert_eq!((place.x, place.y, place.scale), (250.0, 0.0, 1.25));
        assert_eq!(place.there(250.0, 125.0), (0.0, 100.0));
        assert_eq!(place.there(0.0, 9999.0), (0.0, 399.0));
    }

    #[test]
    fn larger_ones_follow_the_pointer() {
        let at = |x| place(Mode::Actual, (500.0, 500.0), (1500.0, 300.0), (x, 0.0));
        assert_eq!(
            (at(0.0).x, at(250.0).x, at(500.0).x),
            (0.0, -500.0, -1000.0)
        );
        assert_eq!(at(0.0).y, 100.0);
        // Everything can be reached.
        assert_eq!(at(500.0).there(500.0, 100.0), (1499.0, 0.0));
    }

    #[test]
    fn nothing_to_show_yet() {
        let place = place(Mode::Fit, (0.0, 0.0), (400.0, 400.0), (0.0, 0.0));
        assert_eq!(place.there(3.0, 3.0), (0.0, 0.0));
    }
}
