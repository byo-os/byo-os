//! Windows with `fit-height`, which are as high as what is in them wants to be. The view that the app draws into asks the
//! compositor for that (`fit` in its `events`), so apps don't have to guess. Their `height` only counts if nothing says that.
//! See "Windows as high as their content" in `WINDOWS.md`.

use super::*;
use crate::controls::Opening;
use crate::flights::Pace;
use crate::origin::Origin;
use crate::views::{FRAME, MOVES};

/// How long a new window waits for that before one sees it. It mostly takes two frames.
const WAITS: Duration = Duration::from_millis(250);

/// Nothing is higher, whatever anyone says.
const HIGHEST: f64 = 100_000.0;

impl Window {
    /// Whether its height is that of its content. If people can choose the size, it isn't.
    pub fn fits(&self) -> bool {
        self.wants_fit && (!self.resizable || self.is_wrapped())
    }

    /// How high its content wants to be, if that is known and counts
    pub fn own_height(&self) -> Option<f64> {
        self.fit.filter(|_| self.fits())
    }

    /// Whether it is new, and nobody knows yet how high it should be
    pub fn waits_for_fit(&self) -> bool {
        self.settles.is_some() && self.own_height().is_none()
    }

    /// How high its content is laid out on a desktop
    pub fn content_height(&self) -> f64 {
        let tall = self.tall.filter(|_| self.waits_for_fit());
        tall.map_or(self.size.h, |tall| tall.max(self.size.h))
    }

    /// Its size on a phone, where there is this much space for it. What is too wide is drawn smaller there, so more
    /// of its height fits. While it isn't known, it is as high as it can be.
    pub fn size_within(&self, most: Size) -> Size {
        let endless = self.waits_for_fit().then_some(f64::INFINITY);
        let Some(fit) = self.own_height().or(endless) else {
            return self.size;
        };
        let scale = (most.w / self.size.w.max(1.0)).clamp(0.05, 1.0);
        Size {
            h: fit.min((most.h / scale).floor()).max(1.0),
            ..self.size
        }
    }
}

impl Daemon {
    /// Give a window on a desktop the height of its content, if that is known. A sheet has to have its place first.
    /// Whoever calls this has to draw it.
    pub fn use_fit(&mut self, id: &str) {
        let window = &self.windows[id];
        if window.phone.is_some() || window.mode != Mode::Floating {
            return;
        }
        let Some(fit) = window.own_height() else {
            return;
        };
        let h = match self.knows_screen() {
            true => fit.min(self.most(window).h.floor()),
            false => fit,
        };
        let Size { h, .. } = window.clamp(Size { h, ..window.size });
        self.windows.get_mut(id).expect("it is there").size.h = h;
    }

    /// `!fit`: the compositor says how high the content of a window wants to be.
    pub fn fit_event(&mut self, part: &str, props: &[Prop]) -> io::Result<bool> {
        let Some((prefix, "content")) = self.split(part) else {
            return Ok(false);
        };
        let Some(id) = self.prefixes.get(prefix).cloned() else {
            return Ok(false);
        };
        let height = number(props, "height").filter(|h| h.is_finite() && *h > 0.0);
        let (Some(height), Some(window)) = (height, self.windows.get_mut(&id)) else {
            return Ok(false);
        };
        if !window.fits() {
            return Ok(false);
        }
        window.fit = Some(height.ceil().min(HIGHEST));
        if window.phone.is_some() {
            if window.settles.is_some() {
                // It is still below the screen, and comes up once it was drawn there.
                window.settles = Some(Instant::now() + FRAME);
            }
            self.lay_out(&id)?;
            self.configure_on_phone(&id)?;
            return Ok(true);
        }
        let settles = window.settles.take();
        if settles.is_some() && window.arrival.map(|(_, until)| until) == settles {
            // Nothing else has to be waited for.
            window.arrival = None;
        }
        self.follow_fit(&id, settles.is_some())?;
        Ok(true)
    }

    /// The content of a window wants another height, or there is more or less space for it. With `is_new`, nobody has
    /// seen the window yet, so it has that height at once.
    pub fn follow_fit(&mut self, id: &str, is_new: bool) -> io::Result<()> {
        let window = &self.windows[id];
        if window.own_height().is_none() || !window.is_placed || window.mode != Mode::Floating {
            // What is in it was laid out higher until now.
            return if is_new {
                self.write_position(id)
            } else {
                Ok(())
            };
        }
        if window.native.is_some() {
            return self.fit_native(id);
        }
        let (old, drawn) = (window.size, window.drawn());
        let before = (window.at, window.limit);
        let is_sheet = window.is_sheet();
        let asks = if is_sheet {
            let size = self.hang(id);
            self.windows.get_mut(id).expect("it is there").limit = size;
            size
        } else if window.is_box() {
            self.center(id)
        } else {
            self.use_fit(id);
            let window = self.windows.get_mut(id).expect("it is there");
            let size = window.size;
            if size != old {
                match is_new && window.is_placed_by_us() {
                    // As if it had been that high when we found a place for it
                    true => window.at.y += ((old.h - size.h) / 2.0).round(),
                    false => self.keep_visible(id, old, None),
                }
                self.keep_inside(id, Some(size));
            }
            None
        };
        let window = &self.windows[id];
        let size = window.size;
        if !is_new && size == old && (window.at, window.limit) == before {
            return Ok(());
        }
        if size != old {
            let can_grow = !is_new && (is_sheet || self.can_grow(id));
            let window = self.windows.get_mut(id).expect("it is there");
            match can_grow {
                true => window.grow(drawn, Instant::now()),
                false => window.growth = None,
            }
        }
        self.write_position(id)?;
        self.save(id)?;
        self.tell_fitted(id, asks)
    }

    /// Tell the app the size of such a window. It has that already, so nothing waits for an answer, unless it also
    /// has to be narrower.
    pub fn tell_fitted(&mut self, id: &str, asks: Option<Size>) -> io::Result<()> {
        let size = asks.unwrap_or(self.windows[id].size);
        self.configure(id, Some(size))?;
        if asks.is_none() {
            self.windows.get_mut(id).expect("it is there").wanted = None;
        }
        Ok(())
    }

    /// Nobody should see a new window with another height than its own, so it is there a moment later. A sheet
    /// does the same by itself, as it only comes out then.
    pub fn hide_until_fit(&mut self, id: &str, now: Instant) {
        let window = &self.windows[id];
        let is_seen = self.knows_screen() && self.spaces.is_shown(window.space);
        let can_hide = window.is_placed && !window.is_sheet() && !window.minimized;
        let Some(until) = window.settles.filter(|_| is_seen && can_hide) else {
            return;
        };
        let window = self.windows.get_mut(id).expect("it is there");
        if let Some((_, at)) = &mut window.arrival {
            let later = until.saturating_duration_since((*at).max(now));
            *at += later;
            if let Some((_, end)) = &mut window.pace {
                *end += later;
            }
            return;
        }
        // Those that open at once still do.
        window.arrival = Some((Origin::Usual(Opening::None), until));
        window.pace = Some((Pace::AtOnce, until + MOVES));
        let shift = self.wanted_shift(id);
        let window = self.windows.get_mut(id).expect("it is there");
        window.shift = window.paced(shift);
    }

    /// Whether a window is about to say how high it wants to be, and until when it waits for that
    pub fn expect_fit(&mut self, id: &str, now: Instant) {
        let window = self.windows.get_mut(id).expect("it is there");
        let waits = window.fits() && window.fit.is_none() && window.mode == Mode::Floating;
        window.settles = waits.then_some(now + WAITS);
    }

    /// Have what is in a window that waits be laid out as high as it can be. If it had only the height that it begins
    /// with, there would be scroll bars for a moment, and these make texts narrower and higher.
    pub fn lay_out_tall(&mut self, id: &str) {
        let window = &self.windows[id];
        let is_known = window.waits_for_fit() && window.is_placed && self.knows_screen();
        let tall = is_known.then(|| self.most(window).h.floor());
        self.windows.get_mut(id).expect("it is there").tall = tall;
    }

    /// Nothing has said how high a window should be, or it was drawn below the screen of a phone. So it is seen now.
    pub fn stop_waiting(&mut self, id: &str) -> io::Result<()> {
        let knows_screen = self.knows_screen();
        let window = self.windows.get_mut(id).expect("it is there");
        (window.settles, window.tall) = (None, None);
        if window.phone.is_some() {
            self.lay_out(id)?;
            return self.configure_on_phone(id);
        }
        let is_free = window.is_placed && window.mode == Mode::Floating;
        let asks = if !is_free || !knows_screen {
            None
        } else if window.is_sheet() {
            let size = self.hang(id);
            self.windows.get_mut(id).expect("it is there").limit = size;
            size
        } else if window.is_box() {
            self.center(id)
        } else {
            self.fit(id)
        };
        self.write_position(id)?;
        match asks {
            Some(_) => self.configure(id, asks),
            None => Ok(()),
        }
    }
}
