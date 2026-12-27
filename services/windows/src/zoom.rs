//! Zoom: a window gets as large as what is in it, so that as little as possible has to be scrolled, and
//! gets its old size back the next time. The compositor knows how large that is, see `?measure` with `fit`.

use super::*;
use crate::flights::Way;

/// Smaller differences don't count.
const ABOUT: f64 = 2.0;

/// What the button for the size does, and two clicks on the title
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Zoom {
    /// It fits to what is in the window.
    #[default]
    Fit,
    /// It fills the screen.
    Fill,
}

#[derive(Default)]
pub struct Zooms {
    next: u64,
    /// The windows that the compositor was asked about
    asked: HashMap<u64, String>,
    /// Where they were, what they became, and the size that they had for the theme
    zoomed: HashMap<String, (Area, Size, Option<Size>)>,
}

fn is_about(a: Size, b: Size) -> bool {
    (a.w - b.w).abs() <= ABOUT && (a.h - b.h).abs() <= ABOUT
}

impl Daemon {
    /// Make a window as large as its content or the screen, or as it was.
    pub fn zoom(&mut self, id: &str) -> io::Result<()> {
        let window = &self.windows[id];
        let fills = self.look.zoom == Zoom::Fill || window.fills;
        if fills || window.mode != Mode::Floating || !window.resizable || window.is_wrapped() {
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
        self.zooms.next += 1;
        self.zooms.asked.insert(self.zooms.next, id.to_owned());
        let content = format!("{}-content", window.prefix);
        let seq = self.zooms.next;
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
