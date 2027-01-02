//! The panel at the bottom of narrow windows, which can be pulled up and down.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::Part;
use byo_kit::props::{get, number};
use byo_kit::tr;

use super::Maps;

/// How high it is at least, about: the grip and the field
const LOW: f64 = 96.0;
/// Less than that is only a tap.
const STILL: f64 = 6.0;

/// Where it stays when nobody holds it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Level {
    /// Only the field for searching
    Low,
    #[default]
    Half,
    Full,
}

/// Someone holds it.
pub struct Pull {
    from: f64,
    /// How high it was then, and is now
    was: f64,
    now: f64,
    has_moved: bool,
}

impl Maps {
    /// Whether there is only what one always needs in it
    pub fn is_low(&self) -> bool {
        let is_pulled = self.pull.as_ref().is_some_and(|p| p.has_moved);
        self.is_narrow() && self.level == Level::Low && !is_pulled
    }

    /// What is in it matters now.
    pub fn raise(&mut self) {
        if self.level == Level::Low {
            self.level = Level::Half;
        }
    }

    fn highest(&self) -> f64 {
        (self.map.mover.size.1 - self.bar_height).max(LOW)
    }

    /// Its height in pixels, if it doesn't follow from the window or what is in it
    pub fn pulled(&self) -> Option<f64> {
        match &self.pull {
            Some(pull) if pull.has_moved => Some(pull.now),
            _ if self.level == Level::Full => Some(self.highest()),
            _ => None,
        }
    }

    /// Where it was before someone took hold of it. The map only moves when they are done.
    pub fn resting_height(&self) -> f64 {
        self.pull.as_ref().map_or(self.side_height, |p| p.was)
    }

    /// Returns whether it was handled, and whether the pointer is needed until it is released.
    pub fn pull_event(&mut self, kind: &str, props: &[Prop]) -> (bool, bool) {
        let y = number(props, "client-y").unwrap_or(0.0);
        match kind {
            "pointerdown" if get(props, "button").unwrap_or("0") == "0" => {
                self.pull = Some(Pull {
                    from: y,
                    was: self.side_height,
                    now: self.side_height,
                    has_moved: false,
                });
                return (true, true);
            }
            "pointermove" => {
                let highest = self.highest();
                let Some(pull) = &mut self.pull else {
                    return (false, false);
                };
                let by = pull.from - y;
                pull.has_moved |= by.abs() >= STILL;
                if !pull.has_moved {
                    return (true, false);
                }
                pull.now = (pull.was + by).clamp(LOW, highest);
            }
            "pointerup" => {
                let Some(pull) = self.pull.take() else {
                    return (false, false);
                };
                self.level = match pull.has_moved {
                    true => nearest(pull.now, self.map.mover.size.1 / 2.0, self.highest()),
                    false if self.level == Level::Half => Level::Low,
                    false => Level::Half,
                };
            }
            "pointercancel" => self.pull = None,
            _ => return (false, false),
        }
        self.draw();
        (true, false)
    }
}

fn nearest(height: f64, half: f64, highest: f64) -> Level {
    match height {
        h if h < (LOW + half) / 2.0 => Level::Low,
        h if h < (half + highest) / 2.0 => Level::Half,
        _ => Level::Full,
    }
}

pub fn grip() -> Part {
    let props = [
        val(
            "class",
            "w-full h-8 shrink-0 flex-row items-center justify-center",
        ),
        val("events", "pointerdown,pointermove,pointerup,pointercancel"),
        val("touch-action", "none"),
        val("cursor", "ns-resize"),
        val("aria-label", tr!("Resize Panel")),
    ];
    Part::new("view", "grip", |id, page| {
        // Fingers need more than what one sees.
        page.put_with("view", id, &props, |page| {
            page.view("grip-line", "w-9 h-1 rounded-full bg-fg/25", |_| ());
        });
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stays_at_the_nearest() {
        let level = |height| nearest(height, 400.0, 740.0);
        assert_eq!(level(120.0), Level::Low);
        assert_eq!(level(300.0), Level::Half);
        assert_eq!(level(700.0), Level::Full);
    }
}
