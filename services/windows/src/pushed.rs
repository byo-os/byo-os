//! A window whose content goes up to its upper edge has no title bar in the full screen, but its toolbar. So when the
//! menu bar comes there, nothing is drawn on top of that: all that is in the window moves down by the height of the menu bar,
//! without another layout, and our buttons are at the start of the toolbar for that long, as usual. The toolbar makes
//! room for them bit by bit. See [`Daemon::update_full_bars`] for when, and `titlebar.rs` for windows with a title bar.

use std::io;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::Daemon;
use crate::window::{Decorations, Mode, Window};

/// How long it takes, which is as long as for the menu bar
const TAKES: Duration = Duration::from_millis(220);
/// The compositor moves the content, but only we know how much of it is covered.
const STEP: Duration = Duration::from_millis(16);

/// The space for our buttons in the toolbar of a window in the full screen
#[derive(Debug, Clone, Copy, Default)]
pub struct Room {
    /// How much of it there is, from 0 to 1
    part: f64,
    /// Where it was before it began to change, and when that was
    from: (f64, Option<Instant>),
    next: Option<Instant>,
    /// It was drawn further down.
    pub is_pushed: bool,
}

impl Room {
    pub fn next(&self) -> Option<Instant> {
        self.next
    }

    /// There is more or less of it from now on.
    fn begin(&mut self, now: Instant) {
        (self.from, self.next) = ((self.part, Some(now)), Some(now + STEP));
    }

    fn step(&mut self, now: Instant) {
        let (from, Some(since)) = self.from else {
            self.next = None;
            return;
        };
        let to = if self.is_pushed { 1.0 } else { 0.0 };
        let gone = now.saturating_duration_since(since).as_secs_f64() / TAKES.as_secs_f64();
        if gone >= 1.0 {
            (self.part, self.from, self.next) = (to, (to, None), None);
            return;
        }
        // It gets slower at the end, as the content does.
        self.part = from + (to - from) * (1.0 - (1.0 - gone).powi(2));
        self.next = Some(now + STEP);
    }
}

impl Window {
    /// The menu bar pushes its content down, instead of a title bar being on top of that.
    fn can_be_pushed(&self) -> bool {
        self.mode == Mode::Fullscreen
            && self.decorations == Decorations::Overlay
            && self.phone.is_none()
            && self.usual_bar() == 0.0
    }

    /// How far down its content is, as the menu bar is above it
    pub fn pushed(&self) -> f64 {
        self.below.filter(|_| self.can_be_pushed()).unwrap_or(0.0)
    }

    pub fn is_pushed(&self) -> bool {
        self.pushed() > 0.0
    }

    /// Our buttons are in its toolbar in the full screen, or still are.
    pub fn has_room(&self) -> bool {
        self.can_be_pushed() && (self.is_pushed() || self.room.part > 0.0)
    }

    /// How much of the space for our buttons there is
    pub fn part_of_room(&self) -> f64 {
        match self.mode {
            Mode::Fullscreen => self.room.part,
            _ => 1.0,
        }
    }

    /// The classes for what moves down
    pub fn push_class(&self) -> String {
        match self.can_be_pushed() {
            true => format!(
                " translate-y-[{}px] transition duration-[220ms] ease-out",
                self.pushed()
            ),
            false => String::new(),
        }
    }

    /// The same for our buttons, which also fade
    pub fn push_buttons_class(&self) -> String {
        let shown = match (self.can_be_pushed(), self.is_pushed()) {
            (false, _) => return String::new(),
            (_, true) => "opacity-100",
            (_, false) => "opacity-0",
        };
        format!("{} {shown}", self.push_class())
    }
}

impl Daemon {
    /// The content of this window goes down, or up again.
    pub fn push(&mut self, id: &str, now: Instant) -> io::Result<()> {
        let window = self.windows.get_mut(id).expect("it is there");
        let is_pushed = window.is_pushed();
        if !window.can_be_pushed() {
            // It has left the full screen, and was drawn since.
            window.room = Room::default();
            return Ok(());
        }
        window.room.is_pushed = is_pushed;
        window.room.begin(now);
        self.write_pushed(id)?;
        // Apps that draw by themselves only know from this what is covered.
        self.configure(id, None)
    }

    fn write_pushed(&mut self, id: &str) -> io::Result<()> {
        self.write_position(id)?;
        let window = &self.windows[id];
        let none: [Prop; 0] = [];
        // What covers the content if there is no connection leaves out the buttons.
        Emitter::new(&mut self.out).frame(|em| {
            em.patch_with("view", &format!("{}-root", window.prefix), &none, |em| {
                window.draw_remote(em)
            })
        })
    }

    /// Make a bit more or less space for the buttons if it is time.
    pub fn wake_pushed(&mut self, now: Instant) -> io::Result<()> {
        let is_due = |w: &Window| w.room.next().is_some_and(|at| at <= now);
        let due = self.windows.iter().filter(|(_, w)| is_due(w));
        let due: Vec<String> = due.map(|(id, _)| id.clone()).collect();
        for id in due {
            let window = self.windows.get_mut(&id).expect("it is there");
            window.room.step(now);
            if window.room.next().is_none() {
                self.write_pushed(&id)?;
                continue;
            }
            let content = format!("{}-content", window.prefix);
            let covered = window.covered().props();
            Emitter::new(&mut self.out).frame(|em| em.patch("view", &content, &covered))?;
        }
        Ok(())
    }
}
