//! Windows that come out of the icon that someone has opened, and go back into it. Whoever opens something
//! says where its icon is, and how long that takes is up to the app. See "Where windows come from" in
//! `WINDOWS.md`.

use std::time::{Duration, Instant};

use byo::protocol::Prop;

use crate::controls::Opening;
use crate::views::{FRAME, Shift};
use crate::window::{Area, Point, Size};
use crate::{Daemon, prop};

/// Later than that, nobody would know any more why a window comes from there.
const COUNTS: Duration = Duration::from_secs(2);

/// How large a window is when it fades, if there is no icon
const FADED: f64 = 0.95;
/// The same for one that has nothing to do with an icon. One should hardly notice it.
const USUAL: f64 = 0.97;

/// Where a window comes from, and goes to when it is closed
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Origin {
    Icon(Area),
    /// The icon can't be seen, so the window fades.
    Hidden,
    /// It wasn't opened from anything, and does what all windows do.
    Usual(Opening),
}

impl Origin {
    /// From `"x y width height"`, in pixels of the screen
    pub fn parse(text: &str) -> Self {
        let numbers: Vec<f64> = text.split(' ').filter_map(|v| v.parse().ok()).collect();
        match numbers[..] {
            [x, y, w, h] if (x + y).is_finite() && w > 0.0 && h > 0.0 => Self::Icon(Area {
                at: Point { x, y },
                size: Size { w, h },
            }),
            _ => Self::Hidden,
        }
    }

    /// How a window with this frame is drawn there. It keeps its proportions, and is as large as the icon.
    pub fn shift(self, frame: Area) -> Shift {
        let faded = Shift {
            scale: FADED,
            opacity: 0.0,
            ..Shift::default()
        };
        let icon = match self {
            Self::Icon(icon) => icon,
            Self::Hidden => return faded,
            Self::Usual(opening) => {
                let scale = if opening == Opening::Zoom { USUAL } else { 1.0 };
                return Shift { scale, ..faded };
            }
        };
        let (from, to) = (frame.center(), icon.center());
        let width = icon.size.w / frame.size.w.max(1.0);
        let height = icon.size.h / frame.size.h.max(1.0);
        Shift {
            x: to.x - from.x,
            y: to.y - from.y,
            scale: width.min(height).min(1.0),
            ..faded
        }
    }

    /// The same as classes for `exit`
    pub fn exit(self, frame: Area) -> Prop {
        let Shift { x, y, scale, .. } = self.shift(frame);
        let classes = format!(
            "translate-x-[{x:.1}] translate-y-[{y:.1}] scale-x-[{scale:.4}] scale-y-[{scale:.4}] opacity-0"
        );
        Prop::val("exit", classes)
    }
}

/// Files that someone has opened, and that no window shows yet
#[derive(Debug)]
pub struct Opened {
    /// The `application`
    app: String,
    paths: Vec<String>,
    from: Origin,
    until: Instant,
}

impl Daemon {
    /// `.opens`: an app is told to open something now.
    pub fn expect_window(&mut self, props: &[Prop], now: Instant) {
        self.opened.retain(|o| o.until > now);
        let from = prop(props, "from").map_or(Origin::Hidden, Origin::parse);
        let paths = prop(props, "paths").unwrap_or_default().lines();
        let paths: Vec<String> = paths.map(str::to_owned).collect();
        if from == Origin::Hidden || paths.is_empty() {
            return;
        }
        self.opened.push(Opened {
            app: prop(props, "app").unwrap_or_default().to_owned(),
            paths,
            from,
            until: now + COUNTS,
        });
    }

    /// Where what a new window shows was opened. It counts once.
    fn origin_of(&mut self, id: &str, now: Instant) -> Option<Origin> {
        self.opened.retain(|o| o.until > now);
        if self.opened.is_empty() {
            return None;
        }
        let window = &self.windows[id];
        if window.parent.is_some() {
            return None;
        }
        let path = window.path.as_str();
        if path.is_empty() {
            // Many don't say what they show, or only later. Their processes have the names of the apps.
            let app = self.app_of(id).map(|app| app.id.clone());
            let client = id.split(':').next().unwrap_or_default();
            let at = self.opened.iter().position(|o| {
                let name = o.app.rsplit(':').next().unwrap_or_default();
                // The second one has a number after that.
                let process = client
                    .strip_prefix("app-")
                    .and_then(|p| p.strip_prefix(name));
                let is_its = process.is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
                app.as_ref() == Some(&o.app) || (is_its && !name.is_empty())
            })?;
            return Some(self.opened.remove(at).from);
        }
        let shows = |o: &Opened| o.paths.iter().any(|p| p == path);
        let at = self.opened.iter().position(shows)?;
        let opened = &mut self.opened[at];
        let from = opened.from;
        opened.paths.retain(|p| p != path);
        if opened.paths.is_empty() {
            self.opened.remove(at);
        }
        Some(from)
    }

    /// A window is there for the first time. If something was opened, it starts where that is.
    pub fn arrive(&mut self, id: &str, now: Instant) {
        let window = &self.windows[id];
        let is_seen = window.is_placed && !window.is_sheet() && !window.minimized;
        if !is_seen || !self.knows_screen() || !self.spaces.is_shown(window.space) {
            return;
        }
        let is_still = window.is_wrapped() || self.look.opening == Opening::None;
        let origin = window.origin.or_else(|| self.origin_of(id, now));
        let usual = (!is_still).then_some(Origin::Usual(self.look.opening));
        let origin = origin.or(usual);
        let Some(window) = self.windows.get_mut(id).filter(|_| origin.is_some()) else {
            return;
        };
        window.arrival = origin.map(|origin| (origin, now + FRAME));
        let shift = self.wanted_shift(id);
        if let Some(window) = self.windows.get_mut(id) {
            window.shift = shift;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_fit_into_icons() {
        let area = |x: f64, y: f64, w: f64, h: f64| Area {
            at: Point { x, y },
            size: Size { w, h },
        };
        let frame = area(100.0, 100.0, 800.0, 400.0);
        let icon = Origin::parse("20 30 64 64");
        let shift = icon.shift(frame);
        assert_eq!(shift.of(frame), area(20.0, 46.0, 64.0, 32.0));
        assert_eq!(shift.opacity, 0.0);
        assert_eq!(Origin::parse(""), Origin::Hidden);
        assert_eq!(Origin::parse("1 2 0 0"), Origin::Hidden);
        let Prop::Value { value, .. } = icon.exit(frame) else {
            panic!("it has a value");
        };
        assert_eq!(
            &*value,
            "translate-x-[-448.0] translate-y-[-238.0] scale-x-[0.0800] scale-y-[0.0800] opacity-0"
        );
    }
}
