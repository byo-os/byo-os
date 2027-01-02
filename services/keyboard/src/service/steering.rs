//! Going through the keys with a controller: the cross goes from one key to the next, and the button that means yes presses it, as if a
//! finger were there. Other buttons are for what is needed most.

use byo::Prop;
use byo_kit::page::Part;
use byo_kit::props::{get, has};

use super::{Doing, Service};
use crate::board::{Act, Key, Page, Rect};
use crate::draw;

/// The finger that it is
const FINGER: &str = "controller";

/// Which key someone is at, and where that is from the left, so that going up and down stays there
#[derive(Debug, Clone, Default)]
pub(super) struct Steer {
    key: String,
    x: f64,
    y: f64,
}

impl Service {
    /// Whether someone with a controller types now, which the compositor says with `entered`
    pub(super) fn hear_entered(&mut self, props: &[Prop]) {
        let is_entered = has(props, "entered");
        if is_entered == self.steer.is_some() {
            return;
        }
        self.drop_fingers();
        self.opened = None;
        self.steer = is_entered.then(Steer::default);
    }

    /// Emoji and the trackpad are for the pointer.
    pub(super) fn is_steered(&self) -> bool {
        let has_keys = matches!(self.page, Page::Letters | Page::Numbers | Page::Symbols);
        self.steer.is_some() && has_keys
    }

    /// The key that someone is at. If that isn't there any more, it is the one that is there now.
    fn steered_key(&self) -> Option<&Key> {
        let steer = self.steer.as_ref()?;
        let mut keys = self.board.keys.iter().filter(|k| !k.is_hidden);
        keys.clone()
            .find(|k| k.id == steer.key)
            .or_else(|| {
                if steer.key.is_empty() {
                    // In the middle, where all others are close
                    return keys.find(|k| matches!(&k.act, Act::Type(s) if s.code == "KeyG"));
                }
                let far = |k: &Key| k.at.distance(steer.x, steer.y);
                keys.min_by(|a, b| far(a).total_cmp(&far(b)))
            })
            .or_else(|| self.board.keys.iter().find(|k| !k.is_hidden))
    }

    /// What shows which key it is
    pub(super) fn steered_ring(&self) -> Option<Part> {
        if !self.is_steered() || self.opened.is_some() {
            return None;
        }
        let (x, y) = (self.board.x, self.board.y);
        self.steered_key().map(|key| {
            let at = key.at;
            draw::ring(Rect {
                x: at.x + x,
                y: at.y + y,
                ..at
            })
        })
    }

    /// A button of a controller. Returns whether it was for the keys.
    pub(super) fn steer(&mut self, is_down: bool, props: &[Prop]) -> bool {
        let key = get(props, "key").unwrap_or_default();
        if !self.is_steered() || key == "Escape" {
            return false;
        }
        // Nobody can press keys that they don't see yet, and the field shouldn't get that either.
        let Some(now) = self.steered_key().filter(|_| self.is_shown).cloned() else {
            return true;
        };
        let repeats = has(props, "repeat");
        if !is_down {
            if key == "Enter" {
                self.lift(FINGER);
            }
            return true;
        }
        if let Some(way) = way_of(key) {
            self.steer_to(way, &now);
            return true;
        }
        match key {
            "Enter" if repeats => {}
            "Enter" => match self.opened.as_ref().and_then(|(popup, _)| popup.chosen) {
                Some(index) => self.choose_opened(&format!("popup-{index}")),
                None => {
                    let at = middle(now.at);
                    self.touch(FINGER.to_owned(), at, at);
                }
            },
            "GamepadWest" => {
                let name = self.backspace(repeats);
                self.release(name);
            }
            "GamepadNorth" if !repeats => self.act(&Act::Space),
            "GamepadStart" if !repeats => self.act(&Act::Return),
            "GamepadLeftTrigger" => self.press_other("ArrowLeft", repeats),
            "GamepadRightTrigger" => self.press_other("ArrowRight", repeats),
            "GamepadLeftTrigger2" if !repeats => self.press_shift(),
            "GamepadRightTrigger2" if !repeats => {
                self.page = match self.page {
                    Page::Letters => Page::Numbers,
                    Page::Numbers => Page::Symbols,
                    _ => Page::Letters,
                };
            }
            _ => {}
        }
        self.update_board();
        true
    }

    fn steer_to(&mut self, way: (i32, i32), now: &Key) {
        let holds = self.fingers.iter_mut().find(|f| f.id == FINGER);
        let popup = match holds.map(|f| &mut f.doing) {
            Some(Doing::Choosing { popup, .. }) => Some(popup),
            // The caret follows the space bar.
            Some(Doing::Moving { .. }) => {
                let key = match way {
                    (-1, _) => "ArrowLeft",
                    (1, _) => "ArrowRight",
                    (_, -1) => "ArrowUp",
                    _ => "ArrowDown",
                };
                return self.press_other(key, false);
            }
            _ => self.opened.as_mut().map(|(popup, _)| popup),
        };
        if let Some(popup) = popup {
            let by = if popup.is_list { way.1 } else { way.0 };
            let last = popup.items.len() as i32 - 1;
            let old = popup.chosen.map(|i| i as i32);
            let new = match old {
                Some(old) => old + by,
                // The one that is closest to the key
                None if by < 0 => last,
                None => 0,
            };
            popup.chosen = Some(new.clamp(0, last.max(0)) as usize);
            return;
        }
        // Something else is pressed than what was meant.
        self.cancel(FINGER);
        let x = match &self.steer {
            Some(steer) if steer.key == now.id => steer.x,
            _ => middle(now.at).0,
        };
        let keys = self.board.keys.iter().filter(|k| !k.is_hidden);
        let others: Vec<(&Key, Rect)> =
            keys.filter(|k| k.id != now.id).map(|k| (k, k.at)).collect();
        let Some(next) = next(now.at, x, way, &others) else {
            return;
        };
        let (at_x, y) = middle(next.at);
        let x = if way.0 == 0 { x } else { at_x };
        let key = next.id.clone();
        self.steer = Some(Steer { key, x, y });
    }
}

fn middle(at: Rect) -> (f64, f64) {
    (at.x + at.w / 2.0, at.y + at.h / 2.0)
}

fn way_of(key: &str) -> Option<(i32, i32)> {
    Some(match key {
        "ArrowLeft" => (-1, 0),
        "ArrowRight" => (1, 0),
        "ArrowUp" => (0, -1),
        "ArrowDown" => (0, 1),
        _ => return None,
    })
}

/// The next one that way. At the end of a row, it goes on at its start, as on other keyboards for controllers. `x` is where someone wants
/// to stay while they go up and down.
fn next<'a>(from: Rect, x: f64, way: (i32, i32), all: &[(&'a Key, Rect)]) -> Option<&'a Key> {
    let (_, y) = middle(from);
    if way.0 != 0 {
        let sign = f64::from(way.0);
        let in_row = all.iter().filter(|(_, at)| at.y < y && at.y + at.h > y);
        let along = |at: &Rect| (middle(*at).0 - middle(from).0) * sign;
        let ahead = in_row.clone().filter(|(_, at)| along(at) > 0.0);
        let first = ahead.min_by(|a, b| along(&a.1).total_cmp(&along(&b.1)));
        let around = || in_row.min_by(|a, b| along(&a.1).total_cmp(&along(&b.1)));
        return first.or_else(around).map(|(key, _)| *key);
    }
    let sign = f64::from(way.1);
    let far = |at: &Rect| (middle(*at).1 - y) * sign;
    let is_beyond = |at: &Rect| match way.1 {
        1 => at.y >= from.y + from.h - 2.0,
        _ => at.y + at.h <= from.y + 2.0,
    };
    let beyond = all.iter().filter(|(_, at)| is_beyond(at));
    let row = beyond
        .clone()
        .map(|(_, at)| far(at))
        .min_by(f64::total_cmp)?;
    let in_row = beyond.filter(|(_, at)| far(at) < row + at.h / 2.0);
    let aside = |at: &Rect| (at.x - x).max(x - at.x - at.w).max(0.0);
    let best = in_row.min_by(|a, b| aside(&a.1).total_cmp(&aside(&b.1)));
    best.map(|(key, _)| *key)
}
