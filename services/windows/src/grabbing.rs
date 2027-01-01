//! Moving windows, and changing their size, with a pointer.

use std::io::{self};
use std::time::Instant;

use byo::emitter::Emitter;
use byo::protocol::Prop;

use super::{CLICK, Daemon, Drag};
use crate::edges::{Held, Pull};
use crate::outlines::{Outline, To};
use crate::window::{BAR, Edges, Mode, Point};

impl Daemon {
    /// Let a window follow the pointer of a seat until its button is released.
    ///
    /// If this is at `pending`, it may still be a click on something, until the pointer moves.
    pub(super) fn grab(
        &mut self,
        id: &str,
        seat: &str,
        edges: Option<Edges>,
        pending: Option<Point>,
    ) -> io::Result<()> {
        if self.windows[id].is_box() {
            return Ok(());
        }
        // A sheet can't be moved alone.
        let id = match edges {
            None => &*self.with_sheet(id),
            Some(_) if self.windows[id].is_sheet() => return Ok(()),
            Some(_) => id,
        };
        // Until the pointer moves, two clicks may still mean something else.
        if pending.is_none() && self.windows[id].native.is_some() {
            return self.drag_native(id, edges);
        }
        if let Some(old) = self.drags.remove(seat).map(|d| d.window) {
            // Such as with another finger.
            self.let_go(&old);
            if old != id {
                self.write_position(&old)?;
                self.configure(&old, None)?;
            }
        }
        let window = self.windows.get_mut(id).expect("checked by the caller");
        if edges.is_some() && (window.mode != Mode::Floating || !window.can_resize()) {
            return Ok(());
        }
        window.is_grabbed = true;
        window.resizing = edges.is_some();
        let pull = edges.map(|edges| Pull::new(edges, window.size));
        (window.dragged, window.dropped) = (pull, None);
        let drag = Drag {
            window: id.to_owned(),
            edges,
            from: pending,
            at: window.at,
            size: window.size,
            pointer: pending.unwrap_or_default(),
            is_pending: pending.is_some(),
            courses: Default::default(),
            has_crossed: false,
            was_floating: window.mode == Mode::Floating,
            outline: None,
        };
        self.drags.insert(seat.to_owned(), drag);
        let root = format!("{}-root", window.prefix);
        Emitter::new(&mut self.out).frame(|em| {
            window.write_position(em)?;
            match pending {
                Some(_) => Ok(()),
                None => em.message("capture", &root, &[] as &[Prop]),
            }
        })
    }

    pub(super) fn drag(&mut self, seat: &str, to: Point, held: Held) -> io::Result<()> {
        let Some(drag) = self.drags.get_mut(seat) else {
            return Ok(());
        };
        drag.pointer = to;
        let from = *drag.from.get_or_insert(to);
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let id = drag.window.clone();
        let is_native = self.windows.get(&id).is_some_and(|w| w.native.is_some());
        if is_native && dx.abs().max(dy.abs()) >= CLICK {
            return self.hand_drag_over(seat, &id);
        }
        let Some(window) = self.windows.get_mut(&id) else {
            return Ok(());
        };
        if drag.is_pending {
            if dx.abs().max(dy.abs()) < CLICK {
                return Ok(());
            }
            drag.is_pending = false;
            let root = format!("{}-root", window.prefix);
            Emitter::new(&mut self.out).frame(|em| em.message("capture", &root, &[] as &[Prop]))?;
        }
        if drag.edges.is_some() {
            // It may have got another mode meanwhile.
            return match window.mode {
                Mode::Floating => self.pull(seat, Point { x: dx, y: dy }, held),
                _ => Ok(()),
            };
        }
        if window.mode != Mode::Floating {
            if dx.abs().max(dy.abs()) < 8.0 {
                return Ok(());
            }
            // It gets smaller, and stays below the pointer.
            let size = window.floating.1;
            let part = ((to.x - window.at.x) / window.size.w.max(1.0)).clamp(0.0, 1.0);
            let at = Point {
                x: from.x - size.w * part,
                y: from.y - BAR / 2.0,
            };
            drag.at = at;
            self.tear_off(&id, at);
            self.leave_full(&id);
            self.restack()?;
            self.configure(&id, (size.w > 0.0).then_some(size))?;
        }
        if self.drag_across(&id, to)
            && let Some(drag) = self.drags.get_mut(seat)
        {
            drag.has_crossed = true;
        }
        let free = self.free(self.windows[&id].space);
        let start = self.drags[seat].at;
        let to_there = Point {
            x: start.x + dx,
            y: start.y + dy,
        };
        let at = self.stop_at_edges(seat, to_there, held);
        // The bar has to stay within reach.
        let lowest = free.at.y + (free.size.h - BAR).max(0.0);
        let at = Point {
            x: at.x.round(),
            y: at.y.round().clamp(free.at.y, lowest),
        };
        let has_outline = self.has_outline(seat);
        let window = self.windows.get_mut(&id).expect("it is there");
        let snaps = window.resizable && !window.is_dialog;
        if has_outline {
            let mut area = window.outer();
            area.at.x += at.x - window.at.x;
            area.at.y += at.y - window.at.y;
            let to = To::Place(at);
            self.show_outline(seat, Outline { to, area })?;
        } else {
            window.drag_to(at);
            self.write_position(&id)?;
        }
        match snaps {
            true => self.show_snap(&id, seat, to),
            false => Ok(()),
        }
    }

    /// Someone doesn't drag it any more. Others still may.
    pub(super) fn let_go(&mut self, id: &str) {
        let mut drags = self.drags.values().filter(|d| d.window == id);
        let is_resizing = drags.clone().any(|d| d.edges.is_some());
        let is_grabbed = drags.next().is_some();
        if let Some(window) = self.windows.get_mut(id) {
            (window.is_grabbed, window.resizing) = (is_grabbed, is_resizing);
            window.dropped = (!is_resizing).then(Instant::now);
        }
    }

    pub(super) fn drop(&mut self, seat: &str) -> io::Result<()> {
        self.follow_outline(seat)?;
        let Some(drag) = self.drags.remove(seat) else {
            return Ok(());
        };
        let id = drag.window;
        self.let_go(&id);
        let Some(window) = self.windows.get_mut(&id) else {
            return Ok(());
        };
        if drag.is_pending {
            // It has hardly moved.
            return self.write_position(&id);
        }
        let was_resizing = drag.edges.is_some();
        let has_moved = drag.from.is_some_and(|from| from != drag.pointer);
        if has_moved {
            window.returns = None;
            let size = window.wanted;
            if was_resizing {
                window.stop_following();
            }
            self.see_whether_inside(&id, size);
        }
        let Some(window) = self.windows.get_mut(&id) else {
            return Ok(());
        };
        let snaps = !was_resizing && window.resizable && !window.is_dialog && has_moved;
        // What was shown goes away in any case, also if it is back where it was.
        let mode = self.end_snap(seat)?;
        if snaps {
            let seen = self.seen(&id, Instant::now());
            let window = self.windows.get_mut(&id).expect("it is there");
            if let Some(mode) = mode {
                // It goes back there, but not to another screen.
                if !drag.has_crossed {
                    window.at = drag.at;
                }
                return self.set_mode_from(&id, mode, seen);
            }
        }
        self.write_position(&id)?;
        self.save(&id)?;
        self.configure(&id, None)?;
        let sheets = self.sheets_of(&id);
        sheets.iter().try_for_each(|s| self.configure(s, None))
    }
}
