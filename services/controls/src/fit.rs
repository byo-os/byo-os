//! Which bars of a scroll-view are needed. Those that are always there take space, so they go away
//! if there is nothing to scroll, but not at every small change.

/// How wide a scroll bar is that takes space
const BAR: f64 = 16.0;
/// Less than this is only rounding.
const LITTLE: f64 = 1.0;

/// How large things are: from top to bottom, and from left to right
type Size = (f64, f64);

#[derive(Debug, Clone, Copy, PartialEq)]
struct Sizes {
    content: Size,
    view: Size,
}

/// What has to be done after something was measured
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Nothing,
    /// Other bars are there than before.
    Changed,
    /// They may not be needed any more, if that is still so in a while.
    Wait,
    /// One is needed, unless the window gets higher in a moment.
    Hold,
}

/// Which bars there are. There are none before anything was measured.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fit {
    /// The one at the right, and the one at the bottom
    pub bars: (bool, bool),
    last: Option<Sizes>,
    is_waiting: bool,
    /// The window may get higher before that.
    is_held: bool,
    /// A bar was taken away, and nothing was measured since then.
    is_tried: bool,
    /// That didn't work: without the bar, it doesn't fit, but with it, it does. Text around a picture that
    /// gets higher when it is wider is like that.
    is_back: bool,
    /// The sizes for which that is so, which isn't tried again.
    stuck_at: Option<Sizes>,
}

impl Fit {
    /// Something has another size. `axes` are those that can be scrolled at all, and `takes_space` says whether the
    /// bars do. With `fits`, the window gets as high as all of it if it can.
    pub fn measure(
        &mut self,
        content: Size,
        view: Size,
        axes: (bool, bool),
        takes_space: bool,
        fits: bool,
    ) -> Step {
        // It isn't shown.
        if view.0 <= 0.0 || view.1 <= 0.0 {
            return Step::Nothing;
        }
        let sizes = Sizes { content, view };
        self.last = Some(sizes);
        let is_over = (
            axes.0 && content.0 > view.0 + LITTLE,
            axes.1 && content.1 > view.1 + LITTLE,
        );
        if !takes_space {
            *self = Self {
                bars: is_over,
                last: self.last,
                ..Self::default()
            };
            return Step::Nothing;
        }
        let was_tried = std::mem::take(&mut self.is_tried);
        let bars = (self.bars.0 || is_over.0, self.bars.1 || is_over.1);
        if fits && bars != self.bars {
            self.is_tried = was_tried;
            return match std::mem::replace(&mut self.is_held, true) {
                true => Step::Nothing,
                false => Step::Hold,
            };
        }
        if bars != self.bars {
            self.bars = bars;
            self.is_back = was_tried;
            self.stuck_at = None;
            return Step::Changed;
        }
        if self.needless() == (false, false) {
            return Step::Nothing;
        }
        if std::mem::take(&mut self.is_back) {
            self.stuck_at = Some(sizes);
        }
        if self.is_waiting || self.stuck_at == Some(sizes) {
            return Step::Nothing;
        }
        self.is_waiting = true;
        Step::Wait
    }

    /// Whether a view of this size may be this one, whose size isn't known at first
    pub fn is_view(&self, size: Size) -> bool {
        let is_same = |a: f64, b: f64| b <= 0.0 || (a - b).abs() <= LITTLE;
        let last = self.last.map(|sizes| sizes.view);
        last.is_none_or(|view| is_same(view.0, size.0) && is_same(view.1, size.1))
    }

    /// The bars that could go away
    fn needless(&self) -> (bool, bool) {
        let Some(Sizes { content, view }) = self.last else {
            return (false, false);
        };
        let fits = |more: f64| {
            (
                content.0 <= view.0 + more + LITTLE,
                content.1 <= view.1 + more + LITTLE,
            )
        };
        // Each may only be needed because of the space that the other one takes.
        if self.bars == (true, true) && fits(BAR) == (true, true) {
            return self.bars;
        }
        let fits = fits(0.0);
        (self.bars.0 && fits.0, self.bars.1 && fits.1)
    }

    /// It was waited for long enough. Returns whether other bars are there now.
    pub fn settle(&mut self, axes: (bool, bool)) -> bool {
        self.is_waiting = false;
        if std::mem::take(&mut self.is_held)
            && let Some(Sizes { content, view }) = self.last
            && self.measure(content, view, axes, true, false) == Step::Changed
        {
            return true;
        }
        self.is_waiting = false;
        let needless = self.needless();
        if needless == (false, false) || self.stuck_at.is_some() && self.stuck_at == self.last {
            return false;
        }
        self.bars = (self.bars.0 && !needless.0, self.bars.1 && !needless.1);
        self.is_tried = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: (bool, bool) = (true, false);

    fn high(fit: &mut Fit, content: f64, width: f64) -> Step {
        fit.measure((content, width), (100.0, width), DOWN, true, false)
    }

    #[test]
    fn bars_only_while_needed() {
        let mut fit = Fit::default();
        assert_eq!(high(&mut fit, 90.0, 300.0), Step::Nothing);
        assert_eq!(fit.bars, (false, false));
        assert_eq!(high(&mut fit, 120.0, 300.0), Step::Changed);
        assert_eq!(fit.bars, DOWN);
        assert_eq!(high(&mut fit, 130.0, 284.0), Step::Nothing);
        // It waits, and is still there if more comes.
        assert_eq!(high(&mut fit, 95.0, 284.0), Step::Wait);
        assert_eq!(high(&mut fit, 98.0, 284.0), Step::Nothing);
        assert_eq!(high(&mut fit, 110.0, 284.0), Step::Nothing);
        assert!(!fit.settle(DOWN));
        assert_eq!(high(&mut fit, 95.0, 284.0), Step::Wait);
        assert!(fit.settle(DOWN));
        assert_eq!(fit.bars, (false, false));
        assert_eq!(high(&mut fit, 95.0, 300.0), Step::Nothing);
    }

    #[test]
    fn wider_can_be_higher() {
        let mut fit = Fit::default();
        assert_eq!(high(&mut fit, 105.0, 300.0), Step::Changed);
        assert_eq!(high(&mut fit, 98.0, 284.0), Step::Wait);
        assert!(fit.settle(DOWN));
        // Without the bar, it doesn't fit, so this isn't tried forever.
        assert_eq!(high(&mut fit, 105.0, 300.0), Step::Changed);
        assert_eq!(high(&mut fit, 98.0, 284.0), Step::Nothing);
        assert_eq!(high(&mut fit, 98.0, 284.0), Step::Nothing);
        assert!(!fit.settle(DOWN));
        // Something else may fit.
        assert_eq!(high(&mut fit, 60.0, 284.0), Step::Wait);
        assert!(fit.settle(DOWN));
    }

    #[test]
    fn two_bars_can_need_each_other() {
        let mut fit = Fit::default();
        let both = (true, true);
        let view = (300.0, 300.0);
        assert_eq!(
            fit.measure((500.0, 295.0), view, both, true, false),
            Step::Changed
        );
        let view = (300.0, 284.0);
        assert_eq!(
            fit.measure((500.0, 295.0), view, both, true, false),
            Step::Changed
        );
        let view = (284.0, 284.0);
        assert_eq!(
            fit.measure((295.0, 295.0), view, both, true, false),
            Step::Wait
        );
        assert!(fit.settle(both));
        assert_eq!(fit.bars, (false, false));
    }

    #[test]
    fn bars_wait_for_the_window() {
        let mut fit = Fit::default();
        let high = |fit: &mut Fit, content: f64, view: f64| {
            fit.measure((content, 300.0), (view, 300.0), DOWN, true, true)
        };
        assert_eq!(high(&mut fit, 90.0, 90.0), Step::Nothing);
        assert_eq!(high(&mut fit, 120.0, 90.0), Step::Hold);
        assert_eq!(high(&mut fit, 125.0, 90.0), Step::Nothing);
        // It got higher.
        assert_eq!(high(&mut fit, 125.0, 125.0), Step::Nothing);
        assert!(!fit.settle(DOWN));
        assert_eq!(fit.bars, (false, false));
        // It can't.
        assert_eq!(high(&mut fit, 500.0, 125.0), Step::Hold);
        assert!(fit.settle(DOWN));
        assert_eq!(fit.bars, DOWN);
        assert!(!fit.settle(DOWN));
    }

    #[test]
    fn those_on_top_take_no_space() {
        let mut fit = Fit::default();
        let step = fit.measure((500.0, 300.0), (100.0, 300.0), DOWN, false, false);
        assert_eq!((step, fit.bars), (Step::Nothing, DOWN));
        let step = fit.measure((50.0, 300.0), (100.0, 300.0), DOWN, false, false);
        assert_eq!((step, fit.bars), (Step::Nothing, (false, false)));
        assert_eq!(
            fit.measure((9.0, 9.0), (0.0, 0.0), DOWN, true, false),
            Step::Nothing
        );
    }
}
