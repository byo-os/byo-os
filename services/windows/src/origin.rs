//! Windows that come out of the icon that someone has opened, and go back into it. Whoever opens something
//! says where its icon is, and how long that takes is up to the app. See "Where windows come from" in
//! `WINDOWS.md`.

use std::time::{Duration, Instant};

use byo::protocol::Prop;
use byo_kit::objects::is;

use crate::controls::Opening;
use crate::flights::Way;
use crate::screens::Display;
use crate::views::{FRAME, Shift};
use crate::window::{Area, Point, Size};
use crate::{Daemon, prop};

/// Later than that, nobody would know any more why a window comes from there.
/// That is only for apps that don't pass on the token.
const COUNTS: Duration = Duration::from_secs(2);

/// How much that no window shows yet is remembered. The oldest is forgotten first.
const MOST: usize = 64;

/// How large a window is when it fades, if there is no icon
const FADED: f64 = 0.95;
/// The same for one that has nothing to do with an icon. One should hardly notice it.
const USUAL: f64 = 0.97;
/// One of glass: how large it is, how much lower, and how much less high besides
const GLASS: (f64, f64, f64) = (0.9, 10.0, 0.95);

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
            // As if its upper edge were a bit further away
            Self::Usual(Opening::Glass) => {
                return Shift {
                    y: GLASS.1,
                    scale: GLASS.0,
                    stretch: (1.0, GLASS.2),
                    ..faded
                };
            }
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
        Self::exit_to(self.shift(frame))
    }

    /// Classes for something that is there last, and can't be seen
    pub fn exit_to(shift: Shift) -> Prop {
        let (x, y) = (shift.x, shift.y);
        let (width, height) = (shift.scale * shift.stretch.0, shift.scale * shift.stretch.1);
        let classes = format!(
            "translate-x-[{x:.1}] translate-y-[{y:.1}] scale-x-[{width:.4}] scale-y-[{height:.4}] opacity-0"
        );
        Prop::val("exit", classes)
    }
}

/// What someone has opened, and which app has to show it
#[derive(Debug, Clone, PartialEq)]
struct Wanted {
    /// The `application`
    app: String,
    /// The program itself, if what opens comes out of one of its own windows, such as a tab
    client: String,
    paths: Vec<String>,
    /// The window that is meant says this. Without one, it can only be guessed.
    token: String,
    /// How many windows with the token there may still be: one for each path
    left: usize,
    /// A window without a token may be the one that is meant.
    is_open: bool,
}

impl Wanted {
    fn read(props: &[Prop]) -> Self {
        let value = |name| prop(props, name).unwrap_or_default().to_owned();
        let paths: Vec<_> = value("paths").lines().map(str::to_owned).collect();
        Self {
            app: value("app"),
            client: value("client"),
            token: value("token"),
            left: paths.len().max(1),
            is_open: true,
            paths,
        }
    }

    fn has(&self, path: &str) -> bool {
        self.is_open && self.paths.iter().any(|p| p == path)
    }

    /// Whether a program shows it. `app` is the `application` of that, if it is known.
    fn is_for(&self, client: &str, app: Option<&str>) -> bool {
        if !self.is_open {
            return false;
        }
        if !self.client.is_empty() {
            return self.client == client;
        }
        // Processes have the names of the apps.
        let name = self.app.rsplit(':').next().unwrap_or_default();
        // The second one has a number after that.
        let process = client
            .strip_prefix("app-")
            .and_then(|p| p.strip_prefix(name));
        let is_its = process.is_some_and(|rest| rest.is_empty() || rest.starts_with('-'));
        app == Some(&*self.app) || (is_its && !name.is_empty())
    }

    /// A window without the token was taken for it. One that has the token still counts. Returns whether it is over.
    fn was_guessed(&mut self, path: &str) -> bool {
        let shows = self.has(path);
        self.paths.retain(|p| p != path);
        // The others may get windows of their own.
        self.is_open = shows && !self.paths.is_empty();
        !self.is_open && self.token.is_empty()
    }

    /// The window with the token is there. Returns whether it is over.
    fn was_used(&mut self, path: &str) -> bool {
        self.paths.retain(|p| p != path);
        self.left -= 1;
        self.left == 0
    }

    /// Someone wants something else of the app, or it shows a window that it already has. Returns whether it is over.
    fn close(&mut self) -> bool {
        self.is_open = false;
        self.token.is_empty()
    }
}

/// Files that someone has opened, and that no window shows yet
#[derive(Debug)]
pub struct Opened {
    what: Wanted,
    from: Origin,
    /// It only decides what that looks like, so it doesn't count for long without a token.
    until: Instant,
}

/// Where someone has asked for something. However long the app takes, its next window is there.
#[derive(Debug)]
pub struct Asked {
    what: Wanted,
    /// The object of the screen
    screen: String,
    /// The app was there at some time since then, so it has ended if it isn't any more.
    has_run: bool,
}

impl Daemon {
    /// `.opens`: an app is told to open something now.
    pub fn expect_window(&mut self, props: &[Prop], now: Instant) {
        self.forget_late(now);
        let from = prop(props, "from").map_or(Origin::Hidden, Origin::parse);
        let what = Wanted::read(props);
        let screen = prop(props, "screen").map(str::to_owned);
        let screen = screen.or_else(|| match from {
            Origin::Icon(icon) => Some(self.display_at(icon.center()).id.clone()),
            _ => None,
        });
        // Between desktops, people can just drag it.
        if let Some(screen) = screen.filter(|_| self.is_mixed()) {
            let is_same = |a: &Asked| (&a.what.app, &a.what.client) == (&what.app, &what.client);
            self.asked.retain_mut(|a| !is_same(a) || !a.what.close());
            self.asked.push(Asked {
                what: what.clone(),
                screen,
                has_run: false,
            });
            // Some never get a window.
            let most = self.asked.len().saturating_sub(MOST);
            self.asked.drain(..most);
            self.follow_asked();
        }
        if from != Origin::Hidden {
            let until = now + COUNTS;
            self.opened.push(Opened { what, from, until });
            let most = self.opened.len().saturating_sub(MOST);
            self.opened.drain(..most);
        }
    }

    /// Those with a token don't depend on time.
    fn forget_late(&mut self, now: Instant) {
        self.opened.retain_mut(|o| o.until > now || !o.what.close());
    }

    /// The screen where someone has asked for a new window of an app. It counts once.
    pub fn asked_screen(&mut self, id: &str) -> Option<String> {
        let window = &self.windows[id];
        let (path, token) = (window.path.clone(), window.token.clone());
        if !token.is_empty() {
            let at = self.asked.iter().position(|a| a.what.token == token)?;
            let screen = self.asked[at].screen.clone();
            if self.asked[at].what.was_used(&path) {
                self.asked.remove(at);
            }
            return Some(screen);
        }
        let client = id.split(':').next().unwrap_or_default();
        let app = self.app_of(id).map(|app| app.id.as_str());
        let shows = self.asked.iter().position(|a| a.what.has(&path));
        let next = || self.asked.iter().position(|a| a.what.is_for(client, app));
        let at = shows.or_else(next)?;
        let screen = self.asked[at].screen.clone();
        if self.asked[at].what.was_guessed(&path) {
            self.asked.remove(at);
        }
        Some(screen)
    }

    /// Whether someone has opened something with this token that no window shows yet
    pub fn knows_token(&self, token: &str) -> bool {
        let opened = self.opened.iter().map(|o| &o.what);
        let mut all = opened.chain(self.asked.iter().map(|a| &a.what));
        !token.is_empty() && all.any(|w| w.token == token)
    }

    /// An app shows a window that it already has instead.
    pub fn has_shown(&mut self, id: &str, token: &str) {
        if !token.is_empty() {
            let path = &self.windows[id].path;
            let is_over = |w: &mut Wanted| w.token == token && w.was_used(path);
            self.opened.retain_mut(|o| !is_over(&mut o.what));
            self.asked.retain_mut(|a| !is_over(&mut a.what));
            return;
        }
        let client = id.split(':').next().unwrap_or_default();
        let app = self.app_of(id).map(|app| app.id.clone());
        let app = app.as_deref();
        self.asked
            .retain_mut(|a| !a.what.is_for(client, app) || !a.what.close());
    }

    /// An app may have ended without showing anything, or the screen may be gone.
    pub fn follow_asked(&mut self) {
        let apps = self.others.objects_of_type("application");
        let displays = &self.displays;
        self.asked.retain_mut(|asked| {
            let app = apps.iter().find(|a| a.id == asked.what.app);
            let runs = app.is_some_and(|a| is(a, "running") || is(a, "starting"));
            let has_ended = asked.has_run && !runs;
            asked.has_run |= runs;
            let is_there = |d: &Display| d.id == asked.screen || d.key == asked.screen;
            // Only what has started the app may have ended, and the token still says who is meant.
            let is_over = has_ended && asked.what.close();
            !is_over && displays.iter().any(is_there)
        });
    }

    /// Where what a new window shows was opened. It counts once.
    pub fn origin_of(&mut self, id: &str, now: Instant) -> Option<Origin> {
        self.forget_late(now);
        if self.opened.is_empty() {
            return None;
        }
        let window = &self.windows[id];
        if window.parent.is_some() {
            return None;
        }
        let (path, token) = (window.path.clone(), window.token.clone());
        if !token.is_empty() {
            let at = self.opened.iter().position(|o| o.what.token == token)?;
            let from = self.opened[at].from;
            if self.opened[at].what.was_used(&path) {
                self.opened.remove(at);
            }
            return Some(from);
        }
        let client = id.split(':').next().unwrap_or_default();
        let app = self.app_of(id).map(|app| app.id.as_str());
        let shows = self.opened.iter().position(|o| o.what.has(&path));
        // Many don't say what they show, or only later. What shows another file than those that were opened wasn't
        // meant.
        let may_be = |w: &Wanted| path.is_empty() || w.paths.is_empty();
        let is_it = |o: &Opened| may_be(&o.what) && o.what.is_for(client, app);
        let at = shows.or_else(|| self.opened.iter().position(is_it))?;
        let from = self.opened[at].from;
        if self.opened[at].what.was_guessed(&path) {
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
        let opening = self.look.opening;
        let is_glass = opening == Opening::Glass && !window.is_wrapped();
        let has_none = window.is_wrapped() || opening == Opening::None;
        let origin = window.origin.or_else(|| self.origin_of(id, now));
        let usual = (!has_none).then_some(Origin::Usual(opening));
        if opening.is_still() {
            return self.arrive_with_outlines(id, origin, now);
        }
        // Panes of glass don't care about icons.
        let origin = origin.filter(|_| !is_glass).or(usual);
        self.set_pace(id, Duration::ZERO, now);
        let Some(window) = self.windows.get_mut(id).filter(|_| origin.is_some()) else {
            return;
        };
        window.arrival = origin.map(|origin| (origin, now + FRAME));
        let shift = self.wanted_shift(id);
        if let Some(window) = self.windows.get_mut(id) {
            window.shift = window.paced(shift);
        }
    }

    /// The window is there at once, or when the outlines that come out of an icon have become as large as it.
    fn arrive_with_outlines(&mut self, id: &str, origin: Option<Origin>, now: Instant) {
        let Some(Origin::Icon(icon)) = origin else {
            return;
        };
        let frame = self.windows[id].frame();
        let Some(takes) = self.fly(id, Way::Opens, icon, frame) else {
            return;
        };
        self.set_pace(id, takes, now);
        let usual = Origin::Usual(self.look.opening);
        if let Some(window) = self.windows.get_mut(id) {
            window.arrival = Some((usual, now + takes));
        }
        let shift = self.wanted_shift(id);
        if let Some(window) = self.windows.get_mut(id) {
            window.shift = window.paced(shift);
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
