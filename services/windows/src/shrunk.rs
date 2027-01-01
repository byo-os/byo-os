//! Windows while a keyboard that is always there takes the lower part of their screen (`screen-inset`, see `SCREENS.md`
//! of the compositor). Those that no longer fit move up and get lower, and are as before once it is gone, unless someone
//! has moved or resized them meanwhile.

use std::io;

use crate::Daemon;
use crate::window::{Mode, Point, Size};

/// Where a window was, how large its content was, and what has become of both
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shrunk {
    before: (Point, Size),
    now: (Point, Size),
}

impl Daemon {
    /// The space on a screen may have changed because of a keyboard.
    pub fn follow_insets(&mut self) -> io::Result<()> {
        if !self.knows_screen() {
            return Ok(());
        }
        for id in self.stack.clone() {
            self.follow_inset(&id)?;
        }
        Ok(())
    }

    fn follow_inset(&mut self, id: &str) -> io::Result<()> {
        let window = &self.windows[id];
        let has_keyboard = self.display(window.space).inset > 0.0;
        if !has_keyboard && window.shrunk.is_none() {
            return Ok(());
        }
        let is_ours = window.mode == Mode::Floating && window.is_placed && !window.is_grabbed;
        let is_other = window.is_sheet() || window.is_box() || window.phone.is_some();
        if !is_ours || is_other || window.native.is_some() || window.own_height().is_some() {
            return Ok(());
        }
        let now = (window.at, window.wanted.unwrap_or(window.size));
        let before = match window.shrunk {
            Some(shrunk) if shrunk.now == now => shrunk.before,
            // Someone has changed it meanwhile, or it still was as it should be.
            _ if has_keyboard => now,
            _ => {
                self.windows.get_mut(id).expect("it is there").shrunk = None;
                return Ok(());
            }
        };
        let most = self.most(window);
        let size = match window.can_resize() {
            true => window.clamp(Size {
                w: before.1.w,
                h: before.1.h.min(most.h),
            }),
            false => before.1,
        };
        // Where it is from side to side is up to people, also if one only sees a part of it.
        let free = self.free(window.space);
        let end = free.at.y + free.size.h - size.h - window.bar();
        let at = Point {
            x: before.0.x,
            y: before.0.y.min(end.max(free.at.y)).round(),
        };
        let new = (at, size);
        let window = self.windows.get_mut(id).expect("it is there");
        window.shrunk = (new != before).then_some(Shrunk { before, now: new });
        if new == now {
            return Ok(());
        }
        window.at = at;
        self.write_position(id)?;
        self.save(id)?;
        self.configure(id, Some(size))
    }
}
