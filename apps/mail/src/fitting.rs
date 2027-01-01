//! How high a sheet has to be is known before anyone sees it.
//!
//! What it is going to show is put into the main window first, where nobody can see it, and which says how high it is. Then
//! the sheet gets both at once, its content and its height, so it only changes once.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::number;

use super::{Mail, bare};

/// The padding of a sheet
const PADDING: f64 = 20.0;

/// If nobody says how high it is until then, a guess has to do, such as while the window is minimized.
const PATIENCE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum What {
    /// The sheet about an account
    Setup,
    /// The one about a link
    Link,
}

/// Something that is being measured
pub struct Fitting {
    pub number: u64,
    what: What,
    guess: f64,
    until: Instant,
}

impl What {
    /// What all IDs in it begin with
    fn start(self) -> &'static str {
        match self {
            Self::Setup => "setup-",
            Self::Link => "sheet-",
        }
    }
}

/// The same with other IDs, as it is there twice for a moment. That this may also change a word of a text makes no
/// difference, as it is as long as before, and nobody reads it.
fn copy(commands: &[u8], start: &str) -> String {
    String::from_utf8_lossy(commands).replace(start, "ghost-")
}

impl Mail {
    /// Find out how high a sheet is that is so wide, with this in it.
    pub fn measure(&mut self, what: What, width: u32, guess: f64, content: &Page) {
        let now = Instant::now();
        let mut until = now + PATIENCE;
        if let Some(old) = self.fitting.take() {
            self.remove_ghost(old.number);
            match old.what == what {
                true => until = old.until,
                false => self.fitted(old.what, old.guess),
            }
        }
        self.next += 1;
        let number = self.next;
        let props = [
            val("class", "absolute start-0 top-0 flex-col gap-3 opacity-0"),
            val("width", (f64::from(width) - 2.0 * PADDING).to_string()),
            val("pointer-events", "none"),
            val("events", "resize"),
        ];
        self.page(|page| {
            page.patch_with("view", "body", |page| {
                page.put_with("view", &format!("ghost{number}"), &props, |page| {
                    let copy = copy(&content.commands, what.start());
                    page.commands.extend(copy.into_bytes());
                });
            });
        });
        self.fitting = Some(Fitting {
            number,
            what,
            guess,
            until,
        });
    }

    fn remove_ghost(&self, number: u64) {
        self.page(|page| page.remove("view", &format!("ghost{number}")));
    }

    /// It isn't needed any more. Returns whether there was something.
    pub fn end_fitting(&mut self, what: What) -> bool {
        let Some(old) = self.fitting.take_if(|f| f.what == what) else {
            return false;
        };
        self.remove_ghost(old.number);
        true
    }

    /// Returns whether an event was about it.
    pub fn fitting_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let is_it = |f: &mut Fitting| bare(id) == format!("ghost{}", f.number);
        let height = number(props, "height").filter(|h| *h > 0.0);
        let Some(height) = height.filter(|_| kind == "resize") else {
            return false;
        };
        let Some(old) = self.fitting.take_if(is_it) else {
            return false;
        };
        self.remove_ghost(old.number);
        self.fitted(old.what, (height + 2.0 * PADDING).ceil());
        true
    }

    fn fitted(&mut self, what: What, height: f64) {
        match what {
            What::Setup => self.show_setup(height),
            What::Link => self.show_link(height),
        }
    }

    /// Go on with a guess if it takes too long. Returns when to look again.
    pub fn hurry(&mut self, now: Instant) -> Option<Duration> {
        let left = self.fitting.as_ref()?.until.saturating_duration_since(now);
        if !left.is_zero() {
            return Some(left);
        }
        let old = self.fitting.take()?;
        self.remove_ghost(old.number);
        self.fitted(old.what, old.guess);
        None
    }
}
