//! The button for the size, and zoom: a window gets as large as what is in it, so that as little as possible has to be
//! scrolled, and gets its old size back the next time. The compositor knows how large that is, see `?measure` with `fit`.

use super::*;
use crate::flights::Way;

/// Smaller differences don't count.
const ABOUT: f64 = 2.0;

/// What the button for the size does
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Zoom {
    /// The window has the whole screen, in a space for itself.
    #[default]
    Full,
    /// It fills the screen, next to the panels.
    Fill,
    /// It fits to what is in the window.
    Fit,
}

impl Window {
    /// What the button for the size does with this one. Windows that belong to another one don't leave it alone, and one that
    /// can only get so large wouldn't fill a screen.
    pub fn size_button(&self) -> Zoom {
        match self.look.zoom {
            Zoom::Full if self.max.w > 0.0 || self.max.h > 0.0 => Zoom::Fit,
            Zoom::Full if self.parent.is_some() => Zoom::Fill,
            zoom => zoom,
        }
    }

    /// What it does with Alt (Option), which is the opposite: a window that would only get larger gets the full screen, and
    /// the other way round. Those that aren't for the full screen do something else.
    fn other_size(&self) -> Zoom {
        let can_be_full = self.max.w <= 0.0 && self.max.h <= 0.0 && self.parent.is_none();
        match self.size_button() {
            Zoom::Fill | Zoom::Fit if can_be_full => Zoom::Full,
            Zoom::Full | Zoom::Fit => Zoom::Fill,
            Zoom::Fill => Zoom::Fit,
        }
    }
}

#[derive(Default)]
pub struct Zooms {
    next: u64,
    /// The windows that the compositor was asked about
    asked: HashMap<u64, String>,
    /// Where they were, what they became, and the size that they had for the theme
    zoomed: HashMap<String, (Area, Size, Option<Size>)>,
}

impl Zooms {
    /// The number of a question to the compositor, also if it is about something else
    pub fn next_seq(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

fn is_about(a: Size, b: Size) -> bool {
    (a.w - b.w).abs() <= ABOUT && (a.h - b.h).abs() <= ABOUT
}

impl Daemon {
    /// Someone has pressed the button for the size.
    pub fn press_size(&mut self, id: &str, has_alt: bool) -> io::Result<()> {
        let window = &self.windows[id];
        if window.mode == Mode::Fullscreen {
            return self.leave_full_screen(id);
        }
        let does = match has_alt {
            true => window.other_size(),
            false => window.size_button(),
        };
        match does {
            Zoom::Full => self.set_mode(id, Mode::Fullscreen),
            Zoom::Fill => self.toggle_maximized(id),
            Zoom::Fit => self.fit_to_content(id),
        }
    }

    /// Two clicks on the title bar never lead to another space.
    pub fn zoom_by_title(&mut self, id: &str) -> io::Result<()> {
        match self.look.zoom {
            Zoom::Fit => self.fit_to_content(id),
            Zoom::Full | Zoom::Fill => self.toggle_maximized(id),
        }
    }

    /// Others want that, such as the menu Window.
    pub fn zoom(&mut self, id: &str) -> io::Result<()> {
        match self.look.zoom {
            Zoom::Fill => self.toggle_maximized(id),
            Zoom::Full | Zoom::Fit => self.fit_to_content(id),
        }
    }

    /// Make a window as large as its content, or the screen if that has no size, or as it was.
    fn fit_to_content(&mut self, id: &str) -> io::Result<()> {
        let window = &self.windows[id];
        let is_free = window.mode == Mode::Floating && window.native.is_none();
        if window.fills || !is_free || !window.resizable || window.is_wrapped() {
            return self.toggle_maximized(id);
        }
        let size = window.wanted.unwrap_or(window.size);
        if let Some((mut old, zoomed, usual)) = self.zooms.zoomed.remove(id)
            && is_about(size, zoomed)
        {
            self.windows.get_mut(id).expect("it is there").usual = usual;
            // The theme may be another one since.
            if let Some(size) = self.size_in_theme(id) {
                old.size = size;
            }
            return self.set_area(id, old);
        }
        let window = &self.windows[id];
        let content = format!("{}-content", window.prefix);
        let seq = self.zooms.next_seq();
        self.zooms.asked.insert(seq, id.to_owned());
        Emitter::new(&mut self.out)
            .frame(|em| em.request("measure", seq, &content, &[Prop::flag("fit")]))
    }

    /// The compositor says how large it should be.
    pub fn measured(&mut self, seq: u64, props: &[Prop]) -> io::Result<()> {
        let Some(id) = self.zooms.asked.remove(&seq) else {
            return Ok(());
        };
        let Some(window) = self.windows.get(&id) else {
            return Ok(());
        };
        if window.mode != Mode::Floating {
            return Ok(());
        }
        let (w, h) = (number(props, "width"), number(props, "height"));
        let (Some(w), Some(h)) = (w, h) else {
            // Nothing in it says how large it should be, such as in a map.
            return self.toggle_maximized(&id);
        };
        let (at, size) = (window.at, window.wanted.unwrap_or(window.size));
        let most = self.most(window);
        let new = window.clamp(Size {
            w: w.min(most.w),
            h: h.min(most.h),
        });
        if is_about(new, size) {
            // More of it can't be seen.
            return Ok(());
        }
        let free = self.free(window.space);
        let bar = window.bar();
        // The corner stays where it is, if there is enough space.
        let shift =
            |at: f64, new: f64, start: f64, all: f64| at.min(start + all - new).max(start).round();
        let place = Point {
            x: shift(at.x, new.w, free.at.x, free.size.w),
            y: shift(at.y, new.h + bar, free.at.y, free.size.h),
        };
        let old = Area { at, size };
        let window = self.windows.get_mut(&id).expect("it is there");
        let usual = window.usual;
        window.stop_following();
        self.zooms.zoomed.insert(id.clone(), (old, new, usual));
        self.set_area(
            &id,
            Area {
                at: place,
                size: new,
            },
        )
    }

    /// Move a floating window, and ask its app for another size.
    fn set_area(&mut self, id: &str, to: Area) -> io::Result<()> {
        let from = self.seen(id, Instant::now());
        let drawn = self.windows[id].frame().size;
        let window = self.windows.get_mut(id).expect("checked by the caller");
        window.at = to.at;
        let frame = Area {
            at: to.at,
            size: Size {
                w: to.size.w,
                h: to.size.h + self.windows[id].bar(),
            },
        };
        self.fly(id, Way::Resizes, from, frame);
        self.start_morph(id, from, drawn);
        self.write_position(id)?;
        self.save(id)?;
        self.configure(id, Some(to.size))
    }

    pub fn forget_zoom(&mut self, id: &str) {
        self.zooms.zoomed.remove(id);
        self.zooms.asked.retain(|_, w| w != id);
    }
}
