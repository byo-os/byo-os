//! Where windows are.

use std::io::{self};

use byo_kit::objects::{is, text};

use super::{CASCADE, Daemon, Reserve};
use crate::controls::Side;
use crate::window::{Area, Mode, Point, Size, Window};

/// Sheets aren't made lower than this only because of where their window is.
const LEAST_BELOW: f64 = 320.0;

impl Daemon {
    /// A panel wants more or less space, or is gone.
    pub(super) fn read_reserves(&mut self) -> io::Result<()> {
        let reserves = self.others.objects_of_type("reserve").into_iter();
        let reserves = reserves.map(|panel| Reserve {
            screen: text(panel, "screen").to_owned(),
            sides: ["left", "top", "right", "bottom"]
                .map(|side| text(panel, side).parse().unwrap_or(0.0_f64).max(0.0)),
            is_dock: is(panel, "dock"),
            side: Side::parse(text(panel, "side")),
            always: is(panel, "always"),
            over: text(panel, "over").parse().unwrap_or(0.0_f64).max(0.0),
            is_safe: is(panel, "safe"),
            is_keyboard: is(panel, "keyboard"),
            is_pulled: is(panel, "pulled"),
        });
        let reserves: Vec<Reserve> = reserves.collect();
        let start = |daemon: &Self, w: &Window| daemon.free(w.space).at.x;
        let windows = self.windows.iter();
        let starts: Vec<(String, f64)> = windows
            .filter(|(_, w)| w.mode == Mode::Floating && w.is_placed && !w.is_sheet())
            .filter(|(_, w)| w.phone.is_none())
            .map(|(id, w)| (id.clone(), start(self, w)))
            .collect();
        let old = std::mem::replace(&mut self.reserved, reserves);
        let is_same = |(a, b): (&Reserve, &Reserve)| {
            Reserve {
                over: a.over,
                ..b.clone()
            } == *a
        };
        if old.len() == self.reserved.len() && old.iter().zip(&self.reserved).all(is_same) {
            return Ok(());
        }
        self.update_look()?;
        if !self.has_desk() {
            return self.lay_out_all();
        }
        self.resize_screen(self.size)?;
        // What wasn't below a panel at the left, such as the one with menus, isn't below a new one either.
        for (id, before) in starts {
            let Some(now) = self.windows.get(&id).map(|w| start(self, w)) else {
                continue;
            };
            let window = self.windows.get_mut(&id).expect("it is there");
            if (before..now).contains(&window.at.x) {
                window.at.x = now;
                self.write_position(&id)?;
            }
        }
        self.stay_inside()
    }

    /// Where minimized windows go
    pub(super) fn dock_side(&self) -> Side {
        let dock = self.reserved.iter().find(|r| r.is_dock);
        dock.map(|d| d.side.unwrap_or(Side::of(d.sides)))
            .unwrap_or_default()
    }

    /// What is left for windows of the screen that a space is on
    pub(super) fn free(&self, space: u64) -> Area {
        // What only phones have may still be there for a moment.
        self.left_by(space, |r| !r.is_safe)
    }

    /// What is left for a window that has its frame around it, which is outside of where the window is
    pub(super) fn free_for(&self, window: &Window) -> Area {
        let Area { at, size } = self.free(window.space);
        if !window.has_frame() {
            return Area { at, size };
        }
        let (side, top) = window.look.frame();
        let bottom = window.look.frame_bottom();
        Area {
            at: Point {
                x: at.x + side,
                y: at.y + top,
            },
            size: Size {
                w: (size.w - 2.0 * side).max(0.0),
                h: (size.h - top - bottom).max(0.0),
            },
        }
    }

    /// What is left of it in the full screen
    pub(super) fn whole(&self, space: u64) -> Area {
        self.left_by(space, |r| r.always)
    }

    /// Whether a panel is on the screen that a space is on
    pub(super) fn is_beside(&self, panel: &Reserve, space: u64) -> bool {
        let id = &self.display(space).id;
        let is_main = *id == self.displays[0].id;
        panel.screen == *id || (is_main && panel.screen.is_empty())
    }

    pub(super) fn left_by(&self, space: u64, counts: impl Fn(&Reserve) -> bool) -> Area {
        let screen = self.screen(space);
        let most = |i: usize| {
            let panels = self.reserved.iter();
            let panels = panels.filter(|r| counts(r) && self.is_beside(r, space));
            panels.map(|r| r.sides[i]).fold(0.0, f64::max)
        };
        let (left, top) = (most(0), most(1));
        Area {
            at: Point {
                x: screen.at.x + left,
                y: screen.at.y + top,
            },
            size: Size {
                w: (screen.size.w - left - most(2)).max(0.0),
                h: (screen.size.h - top - most(3)).max(0.0),
            },
        }
    }

    /// How large the content of a window can be to fit on the screen.
    pub(super) fn most(&self, window: &Window) -> Size {
        if window.native.is_some() {
            // Its screen is only as large as it is. The system knows how large it can be.
            return Size {
                w: f64::INFINITY,
                h: f64::INFINITY,
            };
        }
        let Area { at, size } = self.free(window.space);
        let Size { w, h } = size;
        let h = match window.is_sheet() {
            true => (at.y + h - window.at.y).max(0.0),
            false => (h - window.bar()).max(0.0),
        };
        let look = &window.look;
        let (around, over) = match window.has_frame() {
            true if window.is_box() => (look.frame_box(), look.frame_box()),
            // It hangs below the title bar of another one.
            true if window.is_sheet() => (0.0, 0.0),
            true => (look.frame().0, (look.frame().1 + look.frame_bottom()) / 2.0),
            false => (0.0, 0.0),
        };
        Size {
            w: (w - 2.0 * around).max(0.0),
            h: (h - 2.0 * over).max(0.0),
        }
    }

    /// Put a box in the middle of the screen, and a bit above that. Returns the size that it should get if it
    /// is too large. What doesn't fit is scrolled until the app has drawn that, or always.
    pub(super) fn center(&mut self, id: &str) -> Option<Size> {
        if !self.knows_screen() {
            return None;
        }
        self.use_fit(id);
        let (free, most) = (
            self.free(self.windows[id].space),
            self.most(&self.windows[id]),
        );
        let window = self.windows.get_mut(id)?;
        let size = Size {
            w: window.size.w.min(most.w),
            h: window.size.h.min(most.h),
        };
        let frame = (free.size.w - most.w) / 2.0;
        window.at = Point {
            x: (free.at.x + frame + (most.w - size.w) / 2.0).round(),
            y: (free.at.y + frame + (most.h - size.h) * 0.4).round(),
        };
        window.is_placed = true;
        window.limit = (size != window.size).then_some(size);
        (window.resizable && window.limit.is_some()).then(|| window.clamp(size))
    }

    /// Put a sheet where its parent is. Returns the size that it should get if it is too large.
    pub(super) fn hang(&mut self, id: &str) -> Option<Size> {
        let window = &self.windows[id];
        let free = self.free(window.space);
        let parent = self.windows.get(window.parent.as_ref()?)?;
        let at = parent.place_for_sheet(window.size, free);
        let is_wider = window.size.w > parent.size.w;
        let window = self.windows.get_mut(id)?;
        (window.at, window.is_wider) = (at, is_wider);
        self.use_fit(id);
        let window = &self.windows[id];
        let mut most = self.most(window);
        // Its buttons are at the lower end, which should be above the dock. If the parent is that far down, people can
        // move it, but a tiny sheet doesn't help anyone.
        let below = free.at.y + free.size.h - at.y;
        most.h = most.h.min(below.max(LEAST_BELOW));
        let is_too_large = window.size.w > most.w || window.size.h > most.h;
        (self.knows_screen() && window.resizable && is_too_large).then(|| {
            window.clamp(Size {
                w: window.size.w.min(most.w),
                h: window.size.h.min(most.h),
            })
        })
    }

    pub(super) fn sheets_of(&self, id: &str) -> Vec<String> {
        let is_one = |w: &&String| {
            let window = &self.windows[*w];
            window.is_sheet() && window.parent.as_deref() == Some(id)
        };
        self.stack.iter().filter(is_one).cloned().collect()
    }

    /// A window is somewhere else, so its sheets are, too.
    pub(super) fn hang_sheets(&mut self, id: &str) -> io::Result<()> {
        let window = &self.windows[id];
        // The menu bar pushes them down, too.
        let glides = (window.glides() && !window.is_torn) || window.room.next().is_some();
        for sheet in self.sheets_of(id) {
            let place = |daemon: &Self| {
                let window = &daemon.windows[&sheet];
                (window.at, window.limit, window.is_wider, window.follows)
            };
            let before = place(self);
            let (old, fit) = (self.windows[&sheet].size, self.windows[&sheet].own_height());
            let size = self.hang(&sheet);
            // One that shows all that is in it keeps its height wherever its window goes, and others get what they can.
            let is_whole = fit.is_none_or(|fit| old.h >= fit);
            if let Some(window) = self.windows.get_mut(&sheet).filter(|_| is_whole) {
                window.size = old;
            }
            if let Some(window) = self.windows.get_mut(&sheet) {
                window.follows = glides;
            }
            if let Some(window) = self.windows.get_mut(&sheet).filter(|w| w.limit.is_some()) {
                window.limit = size;
            }
            let is_other = self.windows[&sheet].size != old;
            if is_other || place(self) != before {
                self.write_position(&sheet)?;
            }
            if is_other {
                self.tell_fitted(&sheet, size)?;
            }
        }
        Ok(())
    }

    /// Make a window smaller if it is too large, and its bar visible. Returns the size
    /// that it should get.
    pub(super) fn fit(&mut self, id: &str) -> Option<Size> {
        let free = self.free(self.windows[id].space);
        let most = self.most(&self.windows[id]);
        let window = self.windows.get_mut(id).expect("it is there");
        if window.mode != Mode::Floating {
            return None;
        }
        if window.native.is_some() {
            return None;
        }
        window.keep_reachable(free);
        let is_too_large = window.size.w > most.w || window.size.h > most.h;
        (window.resizable && is_too_large).then(|| {
            window.clamp(Size {
                w: window.size.w.min(most.w),
                h: window.size.h.min(most.h),
            })
        })
    }

    /// An app has made its window larger by itself, so it may go over the edges now. What was on
    /// the screen stays there, and what fits on it isn't cut off.
    pub(super) fn keep_visible(&mut self, id: &str, old: Size, new: Option<Size>) {
        let free = self.free(self.windows[id].space);
        let window = self.windows.get_mut(id).expect("it is there");
        let (size, bar) = (new.unwrap_or(window.size), window.bar());
        let shift = |at: f64, old: f64, new: f64, start: f64, all: f64| {
            let was_visible = at >= start && at + old <= start + all;
            match was_visible {
                true => at.min(start + all - new).max(start).round(),
                false => at,
            }
        };
        let (at, area) = (window.at, free.size);
        window.at = Point {
            x: shift(at.x, old.w, size.w, free.at.x, area.w),
            y: shift(at.y, old.h + bar, size.h + bar, free.at.y, area.h),
        };
    }

    /// Find a place for a new window. Returns the size that it should get if it is too large.
    pub(super) fn place(&mut self, id: &str) -> Option<Size> {
        self.use_fit(id);
        let new_size = self.fit_theme(id);
        let (free, bar) = (self.free_for(&self.windows[id]), self.windows[id].bar());
        let size = new_size.unwrap_or(self.windows[id].size);
        let parent = self.windows[id].parent.clone();
        let parent = parent.and_then(|p| self.windows.get(&p));
        let (around, around_size) = match parent {
            Some(parent) => (parent.content(), parent.size),
            None => (free.at, free.size),
        };
        let shift = match parent {
            Some(_) => 0.0,
            None => (self.placed % 8) as f64 * CASCADE - CASCADE * 2.0,
        };
        self.placed += u32::from(parent.is_none());
        let limit =
            |v: f64, size: f64, start: f64, all: f64| v.min(start + all - size).max(start).round();
        let x = around.x + (around_size.w - size.w) / 2.0 + shift;
        let y = around.y + (around_size.h - size.h - bar) / 2.0 + shift;
        let window = self.windows.get_mut(id).expect("it is there");
        window.at = Point {
            x: limit(x, size.w, free.at.x, free.size.w),
            y: limit(y, size.h + bar, free.at.y, free.size.h),
        };
        (window.is_placed, window.is_inside) = (true, true);
        new_size
    }
}
