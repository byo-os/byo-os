//! Windows are as large as the theme needs it. Apps say how large a window should be with our own sizes. If a theme has
//! smaller text, rows and buttons, there would be a lot of space left, so windows get smaller with them, and as large as before
//! when the theme is gone. That is only for windows that nobody has resized. See "Sizes in themes" in `WINDOWS.md`.

use super::*;

/// What a `theme` object says, and what it is without a theme. The first is about how wide things are, all of
/// them about how high.
const SIZES: [(&str, f64); 4] = [
    ("font-size", 14.0),
    ("control-size", 24.0),
    ("item-size", 28.0),
    ("toolbar-size", 52.0),
];

/// Nothing gets smaller or larger than that, whatever a theme says.
const LEAST: f64 = 0.6;
const MOST: f64 = 1.5;

/// An app may round a size, such as to whole characters.
const ROUNDING: f64 = 24.0;

/// How much of our own sizes a theme needs
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Density {
    w: f64,
    h: f64,
}

impl Default for Density {
    fn default() -> Self {
        Self { w: 1.0, h: 1.0 }
    }
}

impl Density {
    fn read(theme: Option<&ObjectState>) -> Self {
        let Some(theme) = theme else {
            return Self::default();
        };
        let part = |(name, usual): (&str, f64)| {
            let size = text(theme, name).trim_end_matches("px").parse::<f64>();
            let size = size.ok().filter(|s| s.is_finite() && *s > 0.0);
            size.map_or(1.0, |s| s / usual)
        };
        let parts = SIZES.map(part);
        let all: f64 = parts.iter().sum();
        let limit = |v: f64| (v.clamp(LEAST, MOST) * 1000.0).round() / 1000.0;
        Self {
            // Text needs less space then, but not everything next to each other is text.
            w: limit((1.0 + parts[0]) / 2.0),
            h: limit(all / parts.len() as f64),
        }
    }
}

pub fn is_near(a: Size, b: Size) -> bool {
    (a.w - b.w).abs() <= ROUNDING && (a.h - b.h).abs() <= ROUNDING
}

impl Window {
    /// Whether its size can be another one than the app says. Where the content has a size in pixels, that makes no sense.
    fn follows_theme(&self) -> bool {
        self.resizable
            && !self.is_picture
            && !self.keeps_size
            && !self.is_wrapped()
            && !self.is_undecorated()
            && self.shape == Shape::Own
    }

    /// Remember the size that the app wants, as it is a new window.
    pub fn begin_to_follow(&mut self) {
        let has_size = self.size.w > 0.0 && self.size.h > 0.0;
        self.usual = (has_size && self.follows_theme()).then_some(self.size);
    }

    /// Someone, or the app, wants a size that has nothing to do with the theme.
    pub fn stop_following(&mut self) {
        (self.usual, self.followed) = (None, None);
    }

    /// Whether its size now is what the app has made of the one that the theme needs. That is so once.
    pub fn answers_theme(&mut self) -> bool {
        let own = self.size;
        self.followed.take_if(|size| is_near(*size, own)).is_some()
    }
}

impl Daemon {
    /// The sizes of the theme may be others now.
    pub fn read_density(&mut self) -> io::Result<()> {
        if !self.has_desk() {
            // Windows on a phone are as large as it is. The others hear of it when they are back.
            return Ok(());
        }
        let themes = self.others.objects_of_type("theme").into_iter();
        let density = Density::read(
            themes
                .filter(|t| is(t, "current"))
                .min_by(|a, b| a.id.cmp(&b.id)),
        );
        if density == self.density {
            return Ok(());
        }
        self.density = density;
        self.follow_all()
    }

    pub fn follow_all(&mut self) -> io::Result<()> {
        if !self.knows_screen() {
            return Ok(());
        }
        for id in self.stack.clone() {
            if self.windows[&id].phone.is_none() {
                self.follow_theme(&id)?;
            }
        }
        Ok(())
    }

    /// How large a window should be, if that is up to the theme
    pub fn size_in_theme(&self, id: &str) -> Option<Size> {
        let window = &self.windows[id];
        let usual = window.usual.filter(|_| window.follows_theme())?;
        let size = match self.density == Density::default() {
            true => usual,
            false => window.clamp(Size {
                w: usual.w * self.density.w,
                h: usual.h * self.density.h,
            }),
        };
        let most = self.most(window);
        let is_too_large = size.w > most.w || size.h > most.h;
        Some(match is_too_large && self.knows_screen() {
            true => window.clamp(Size {
                w: size.w.min(most.w),
                h: size.h.min(most.h),
            }),
            false => size,
        })
    }

    /// Like `fit`, but also for the theme. Returns the size that the window should get, if it is another one.
    pub fn fit_theme(&mut self, id: &str) -> Option<Size> {
        let fitting = self.fit(id);
        let Some(size) = self.size_in_theme(id) else {
            return fitting;
        };
        let window = self.windows.get_mut(id).expect("it is there");
        if window.mode != Mode::Floating {
            return fitting;
        }
        if window.wanted.unwrap_or(window.size) == size {
            return None;
        }
        window.followed = Some(size);
        Some(size)
    }

    /// Make a window as large as the theme needs it, and keep it on the screen. Its content stays where it is
    /// if it can, and gets back to where it was with the next theme if it couldn't.
    pub fn follow_theme(&mut self, id: &str) -> io::Result<()> {
        if self.windows[id].native.is_some() {
            return self.follow_theme_in_native(id);
        }
        let window = &self.windows[id];
        if !window.is_placed || window.is_grabbed || window.is_sheet() || window.is_box() {
            return Ok(());
        }
        let size = self.size_in_theme(id);
        if window.mode != Mode::Floating {
            let window = self.windows.get_mut(id).expect("it is there");
            let (Some(size), true) = (size, window.floating.1.w > 0.0) else {
                return Ok(());
            };
            window.floating.1 = size;
            return self.save(id);
        }
        let window = self.windows.get_mut(id).expect("it is there");
        let (at, content) = (window.at, window.content());
        let start = match window.pushed {
            Some((to, from)) if to == content => from,
            _ => content,
        };
        window.at = Point {
            x: start.x,
            y: start.y - window.bar(),
        };
        let old = window.wanted.unwrap_or(window.size);
        self.keep_inside(id, size);
        let window = self.windows.get_mut(id).expect("it is there");
        let now = window.content();
        window.pushed = (now != start).then_some((now, start));
        if window.at != at {
            self.write_position(id)?;
        }
        self.save(id)?;
        let Some(size) = size.filter(|size| *size != old) else {
            return Ok(());
        };
        self.windows.get_mut(id).expect("it is there").followed = Some(size);
        self.configure(id, Some(size))
    }

    /// Where a window of this size would be in the area that panels leave
    fn place_inside(&self, id: &str, size: Size) -> Point {
        let window = &self.windows[id];
        let free = self.free_for(window);
        let limit =
            |v: f64, size: f64, start: f64, all: f64| v.min(start + all - size).max(start).round();
        Point {
            x: limit(window.at.x, size.w, free.at.x, free.size.w),
            y: limit(window.at.y, size.h + window.bar(), free.at.y, free.size.h),
        }
    }

    /// Whether all of a window is there. If so, it stays so when there is less space. Someone may also have put it
    /// where one only sees a part of it, which is left alone.
    pub fn see_whether_inside(&mut self, id: &str, size: Option<Size>) {
        let window = &self.windows[id];
        let to = self.place_inside(id, size.unwrap_or(window.size));
        // They are at whole pixels there.
        let is_same = (to.x - window.at.x).abs() < 1.0 && (to.y - window.at.y).abs() < 1.0;
        let is_inside = is_same || !self.knows_screen();
        self.windows.get_mut(id).expect("it is there").is_inside = is_inside;
    }

    /// Move a window that was in the free area back into it. `size` is the one that it is about to have.
    pub fn keep_inside(&mut self, id: &str, size: Option<Size>) {
        let window = &self.windows[id];
        if !window.is_inside || !window.is_placed || window.mode != Mode::Floating {
            return;
        }
        if window.is_sheet() || window.is_box() || window.is_grabbed || !self.knows_screen() {
            return;
        }
        if window.native.is_some() {
            return;
        }
        let size = size.or(window.wanted).unwrap_or(window.size);
        let to = self.place_inside(id, size);
        self.windows.get_mut(id).expect("it is there").at = to;
    }

    /// There is more or less space between the panels.
    pub fn stay_inside(&mut self) -> io::Result<()> {
        if !self.knows_screen() {
            return Ok(());
        }
        for id in self.stack.clone() {
            let window = &self.windows[&id];
            if window.mode != Mode::Floating || !window.is_placed || window.phone.is_some() {
                continue;
            }
            let (at, old) = (window.at, window.wanted.unwrap_or(window.size));
            let size = self.size_in_theme(&id).filter(|size| *size != old);
            self.keep_inside(&id, size);
            if self.windows[&id].at != at {
                self.write_position(&id)?;
                self.save(&id)?;
            }
            if let Some(size) = size {
                self.windows.get_mut(&id).expect("it is there").followed = Some(size);
                self.configure(&id, Some(size))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_sizes_change_nothing() {
        let read = |props: &str| {
            let mut tree = ObjectTree::new();
            let commands = parse(&format!("+theme t {props}")).unwrap();
            tree.apply(&commands, str::to_owned, |_, _| ());
            Density::read(tree.objects_of_type("theme").pop())
        };
        let own = "font-size=14 control-size=24 item-size=28 toolbar-size=52";
        assert_eq!(read(own), Density::default());
        assert_eq!(read(""), Density::default());
        let small = read("font-size=11 control-size=23 item-size=20 toolbar-size=36");
        assert_eq!(small, Density { w: 0.893, h: 0.788 });
        assert_eq!(read("font-size=1000").w, MOST);
    }
}
