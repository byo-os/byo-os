//! Sheets, and windows that people can't resize, that get another size because their app wants that,
//! such as for the next step of a wizard. The app has drawn it already, so what is in the frame has its
//! final size at once, at the top. Only the frame goes there bit by bit, and uncovers or covers it.
//! So unlike in `morph.rs`, nothing is laid out again on the way. The compositor moves the frame, from wherever it is,
//! and at once for people who want less motion.

use std::time::{Duration, Instant};

use crate::views::MOVES;
use crate::window::{Size, Window};

/// How long it takes, and how
const PACE: &str = "200ms ease-out";
/// When it is over for sure. Drawing may take longer on a slow computer, and then it does.
const SETTLES: Duration = MOVES.saturating_add(Duration::from_millis(80));

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Growth {
    /// The largest that the frame has been on the way, and will be
    room: Size,
    pub until: Instant,
}

fn larger(a: Size, b: Size) -> Size {
    Size {
        w: a.w.max(b.w),
        h: a.h.max(b.h),
    }
}

impl Window {
    /// How large what is in the frame is drawn, which is less than its size until the app has drawn one
    /// that fits on the screen.
    pub fn drawn(&self) -> Size {
        self.limit.unwrap_or(self.size)
    }

    /// The frame had room for `from`, and gets its new size now.
    pub fn grow(&mut self, from: Size, now: Instant) {
        let to = self.drawn();
        let is_known = |size: Size| size.w > 0.0 && size.h > 0.0;
        if from == to {
            // It goes on, if it was on its way there.
            return;
        }
        let room = larger(from, larger(to, self.room()));
        let until = now + SETTLES;
        self.growth = (is_known(from) && is_known(to)).then_some(Growth { room, until });
    }

    /// The space that the frame needs on its way
    pub fn room(&self) -> Size {
        self.growth
            .map_or(self.drawn(), |g| larger(g.room, self.drawn()))
    }

    /// What is in the frame isn't as large as that.
    pub fn is_cut(&self) -> bool {
        self.growth.is_some() || self.limit.is_some()
    }

    /// `transition` with these properties, too, but only on the way: everything else that changes a size
    /// or a place does so at once.
    pub fn growing(&self, transition: &str, properties: &[&str]) -> String {
        let mut all = transition.to_owned();
        for name in properties.iter().filter(|_| self.growth.is_some()) {
            all += &format!(", {name} {PACE}");
        }
        all
    }
}
