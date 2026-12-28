//! What some themes draw between a window and its icon or its button in the taskbar, instead of moving the window: outlines
//! that follow each other, or a title bar that flies there. The window itself is only there or not, so whatever happens
//! on the way, it ends up like without any of this. See "How windows move" in `WINDOWS.md`.

use byo_kit::out::val;

use super::*;
use crate::controls::Opening;
use crate::origin::Origin;
use crate::views::{FRAME, Shift};

/// In front of all windows
const IN_FRONT: i64 = 690_000;
/// How many outlines there are, how long each one takes, and how much later the next one starts, in milliseconds
const OUTLINES: u64 = 4;
const OUTLINE_TAKES: u64 = 180;
const OUTLINE_LATER: u64 = 35;
const TITLE_TAKES: u64 = 220;
/// How long a window of glass takes to appear, or to be gone, in milliseconds
const GLASS_TAKES: u32 = 250;
/// For how long after that a window doesn't do what it does otherwise
const RESTS: Duration = Duration::from_millis(150);

/// What a window does
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Opens,
    Closes,
    Minimizes,
    ComesBack,
    /// It is maximized, or gets its old size.
    Resizes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    Outlines,
    Title,
}

impl Body {
    fn takes(self) -> Duration {
        Duration::from_millis(match self {
            Self::Outlines => OUTLINE_TAKES + OUTLINE_LATER * (OUTLINES - 1),
            Self::Title => TITLE_TAKES,
        })
    }
}

impl Opening {
    /// Windows themselves don't move or fade, but are there at once.
    pub fn is_still(self) -> bool {
        matches!(
            self,
            Self::Still | Self::Outlines | Self::MinimizeOutlines | Self::Title
        )
    }

    fn body(self, way: Way) -> Option<Body> {
        let is_put_away = matches!(way, Way::Minimizes | Way::ComesBack);
        match self {
            Self::Outlines if way != Way::Resizes => Some(Body::Outlines),
            Self::MinimizeOutlines if is_put_away => Some(Body::Outlines),
            Self::Title if is_put_away || way == Way::Resizes => Some(Body::Title),
            _ => None,
        }
    }
}

/// How a window gets where it is for a while, if not as always
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    AtOnce,
    /// In so many milliseconds
    Takes(u32),
}

impl Window {
    pub fn paced(&self, shift: Shift) -> Shift {
        match self.pace {
            Some((Pace::AtOnce, _)) => Shift {
                is_direct: true,
                ..shift
            },
            Some((Pace::Takes(ms), _)) if !shift.is_direct => Shift {
                takes: Some(ms),
                ..shift
            },
            _ => shift,
        }
    }
}

/// Something that is on its way
struct Flight {
    window: String,
    view: String,
    count: u64,
    until: Instant,
}

#[derive(Default)]
pub struct Flights {
    next: u64,
    all: Vec<Flight>,
}

impl Flights {
    pub fn next(&self) -> Option<Instant> {
        self.all.iter().map(|f| f.until).min()
    }
}

impl Daemon {
    /// A window is about to appear or vanish, which some themes want in their own way. `after` is what comes before that.
    pub fn set_pace(&mut self, id: &str, after: Duration, now: Instant) {
        let (pace, takes) = match self.look.opening {
            opening if opening.is_still() => (Pace::AtOnce, FRAME),
            Opening::Glass => {
                let takes = Duration::from_millis(GLASS_TAKES.into());
                (Pace::Takes(GLASS_TAKES), FRAME + takes)
            }
            _ => return,
        };
        if let Some(window) = self.windows.get_mut(id) {
            window.pace = Some((pace, now + after + takes + RESTS));
        }
    }

    /// Where a window is while it is minimized
    fn dock_area(&self, id: &str) -> Area {
        let place = self.place_in_dock(id).map(|place| place.area);
        place.unwrap_or_else(|| self.at_dock(id).of(self.windows[id].frame()))
    }

    /// Have something fly from one place to another, if the theme wants that. Returns how long it takes.
    pub fn fly(&mut self, id: &str, way: Way, from: Area, to: Area) -> Option<Duration> {
        let now = Instant::now();
        let body = self.look.opening.body(way)?;
        let window = self.windows.get(id).filter(|w| w.phone.is_none())?;
        let is_seen = self.knows_screen()
            && self.overview.is_none()
            && self.peek.is_none()
            && self.spaces.is_shown(window.space);
        if !is_seen || from.size.w <= 0.0 || to.size.w <= 0.0 || self.land(id).is_err() {
            return None;
        }
        let bar = self.look.bar().max(16.0);
        // Only as high as a title bar, in the middle of a button, or at the top of a window
        let strip = |area: Area, is_button: bool| Area {
            at: Point {
                x: area.at.x,
                y: match is_button {
                    true => area.at.y + (area.size.h - bar) / 2.0,
                    false => area.at.y,
                },
            },
            size: Size {
                w: area.size.w,
                h: bar,
            },
        };
        let (from, to) = match body {
            Body::Outlines => (from, to),
            Body::Title => (
                strip(from, way == Way::ComesBack),
                strip(to, way == Way::Minimizes),
            ),
        };
        let title = self.windows[id].bar_title();
        self.flights.next += 1;
        let view = format!("flight{}", self.flights.next);
        let count = match body {
            Body::Outlines => OUTLINES,
            Body::Title => 1,
        };
        let enter = format!(
            "translate-x-[{:.1}px] translate-y-[{:.1}px] w-[{:.1}px] h-[{:.1}px]",
            from.at.x - to.at.x,
            from.at.y - to.at.y,
            from.size.w,
            from.size.h,
        );
        let device = self.desk_device();
        let written = Emitter::new(&mut self.out).frame(|em| {
            for i in 0..count {
                let (class, takes, later) = match body {
                    Body::Outlines => (
                        "absolute pointer-events-none border-2 border-fg-muted",
                        OUTLINE_TAKES,
                        i * OUTLINE_LATER,
                    ),
                    Body::Title => (
                        "absolute pointer-events-none flex-row items-center overflow-hidden px-2 \
                         skin-titlebar skin-titlebar-active",
                        TITLE_TAKES,
                        0,
                    ),
                };
                let moves = ["translate-x", "translate-y", "width", "height"];
                let moves = moves.map(|name| format!("{name} {takes}ms linear {later}ms"));
                let mut props = vec![
                    val("class", class),
                    val("order", (IN_FRONT + i as i64).to_string()),
                    val("enter", enter.clone()),
                    val("transition", moves.join(", ")),
                ];
                props.extend(to.props());
                props.extend(device.clone());
                let part = format!("{view}-{i}");
                em.upsert_with("view", &part, &props, |em| {
                    if body == Body::Outlines {
                        return Ok(());
                    }
                    let class = "whitespace-nowrap skin-titlebar-text skin-titlebar-text-active";
                    let text = [val("content", title.as_str()), val("class", class)];
                    em.upsert("text", &format!("{part}-title"), &text)
                })?;
            }
            Ok(())
        });
        if written.is_err() {
            return None;
        }
        let takes = body.takes();
        self.flights.all.push(Flight {
            window: id.to_owned(),
            view,
            count,
            until: now + takes + FRAME,
        });
        Some(takes)
    }

    /// A window is minimized now, and was at `from`.
    pub fn fly_away(&mut self, id: &str, from: Area) {
        let to = self.dock_area(id);
        self.fly(id, Way::Minimizes, from, to);
    }

    /// Minimized windows come back. The first one is the one that the others belong to.
    pub fn fly_back(&mut self, id: &str, all: &[String]) {
        let now = Instant::now();
        let (from, to) = (self.dock_area(id), self.windows[id].frame());
        let takes = self.fly(id, Way::ComesBack, from, to);
        for w in all {
            self.set_pace(w, takes.unwrap_or_default(), now);
            if let (Some(takes), Some(window)) = (takes, self.windows.get_mut(w)) {
                // It isn't there before the last outline is.
                (window.comes_at, window.has_faded) = (Some(now + takes), false);
            }
        }
    }

    /// A window is closed, and goes back into its icon, if it has one.
    pub fn fly_home(&mut self, id: &str) {
        let Some(window) = self
            .windows
            .get(id)
            .filter(|w| !w.minimized && !w.is_wrapped())
        else {
            return;
        };
        if let Some(Origin::Icon(icon)) = window.origin {
            let from = window.frame();
            self.fly(id, Way::Closes, from, icon);
        }
    }

    /// Whatever flies for a window isn't needed any more.
    pub fn land(&mut self, id: &str) -> io::Result<()> {
        self.land_all(|flight| flight.window == id)
    }

    pub fn end_flights(&mut self) -> io::Result<()> {
        self.land_all(|_| true)
    }

    pub fn wake_flights(&mut self, now: Instant) -> io::Result<()> {
        self.land_all(|flight| flight.until <= now)
    }

    fn land_all(&mut self, ends: impl Fn(&Flight) -> bool) -> io::Result<()> {
        let all = std::mem::take(&mut self.flights.all);
        let (gone, left): (Vec<_>, Vec<_>) = all.into_iter().partition(|f| ends(f));
        self.flights.all = left;
        if gone.is_empty() {
            return Ok(());
        }
        Emitter::new(&mut self.out).frame(|em| {
            for flight in &gone {
                for i in 0..flight.count {
                    em.destroy("view", &format!("{}-{i}", flight.view))?;
                }
            }
            Ok(())
        })
    }
}
