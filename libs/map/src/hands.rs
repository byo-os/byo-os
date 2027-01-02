//! What people do with a map: dragging, pinching, turning, keys and so on.

use byo::Prop;
use byo_kit::props::{get, has, number};

use crate::motion::{Mover, Spin};

/// How far the pointer may move for a click, in pixels
pub const STILL: f64 = 4.0;
/// How far keys move the map
const STEP: f64 = 80.0;
/// How far keys and menus turn and tilt the map, in degrees
pub const TURN: f64 = 15.0;
pub const TILT: f64 = 10.0;
/// How far the button for it does
pub const LEAN: f64 = 50.0;

type At = (f64, f64);

/// What people may do with the map
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowed {
    pub scroll: bool,
    pub zoom: bool,
    pub rotate: bool,
    pub tilt: bool,
}

impl Default for Allowed {
    fn default() -> Self {
        Self {
            scroll: true,
            zoom: true,
            rotate: true,
            tilt: true,
        }
    }
}

/// What has to be done after an event
#[derive(Debug, Clone, Copy, PartialEq)]
#[must_use]
pub enum Did {
    /// It is for what is around the map.
    Nothing,
    Handled,
    /// The pointer is needed until it is released.
    Held,
    /// The map has to be drawn.
    Moved,
    /// Something there was clicked, and the menu for it should open.
    Clicked(At),
    Menu(At),
}

#[derive(Default)]
pub struct Hands {
    pub allowed: Allowed,
    /// Otherwise, it needs Ctrl or ⌘ for that.
    pub wheel_zooms: bool,
    /// Where the pointer was pressed, if it hasn't moved since
    pressed: Option<At>,
    /// Where that was last. Buttons in front of the map don't count.
    last_press: Option<At>,
    /// Where the map was grabbed to turn it
    turns_from: At,
    /// The menu comes when the button is released, unless the map was turned with it.
    opens_menu: bool,
    /// Someone holds the compass.
    spin: Option<Spin>,
}

pub fn point(props: &[Prop]) -> At {
    let at = |name| number(props, name).unwrap_or(0.0);
    (at("x"), at("y"))
}

impl Hands {
    pub fn can_turn(&self, mover: &Mover) -> bool {
        mover.can_turn && (self.allowed.rotate || self.allowed.tilt)
    }

    /// Something that has happened on the map. `now` is in seconds.
    pub fn event(&mut self, mover: &mut Mover, kind: &str, props: &[Prop], now: f64) -> Did {
        let at = point(props);
        match kind {
            "keydown" => self.key(mover, props),
            "pinch" => self.pinch(mover, props, at),
            "scroll" => {
                let by = |name| number(props, name).unwrap_or(0.0);
                let by = (by("delta-x"), by("delta-y"));
                match self.wheel_zooms {
                    // One step is 20.
                    true if self.allowed.zoom => mover.zoom_by(by.1 / 40.0, self.around(mover, at)),
                    false if self.allowed.scroll => mover.move_by(by),
                    _ => return Did::Nothing,
                }
                Did::Moved
            }
            // Whatever is in front of the map can be pressed twice, too.
            "dblclick" if self.allowed.zoom && self.was_pressed_at(at) => {
                mover.zoom_step(!has(props, "mod-shift"), self.around(mover, at));
                Did::Moved
            }
            "dblclick" => Did::Nothing,
            _ => self.pointer(mover, kind, props, at, now),
        }
    }

    /// What stays where it is while zooming: what is below the pointer, or the middle if the map may not be moved
    fn around(&self, mover: &Mover, at: At) -> At {
        match self.allowed.scroll {
            true => at,
            false => mover.middle(),
        }
    }

    fn was_pressed_at(&self, at: At) -> bool {
        let far = |last: At| (last.0 - at.0).hypot(last.1 - at.1);
        self.last_press.is_some_and(|last| far(last) < 2.0 * STILL)
    }

    fn pointer(&mut self, mover: &mut Mover, kind: &str, props: &[Prop], at: At, now: f64) -> Did {
        let moved = |from: At| (at.0 - from.0).hypot(at.1 - from.1) >= STILL;
        match kind {
            "pointerdown" => {
                let button = get(props, "button").unwrap_or("0");
                let turns = button == "2" || has(props, "mod-ctrl");
                self.opens_menu = false;
                match button {
                    "0" | "2" if turns && self.can_turn(mover) => {
                        self.pressed = Some(at);
                        self.last_press = Some(at);
                        self.opens_menu = button == "2";
                        self.turns_from = at;
                        mover.grab_to_turn(at);
                        Did::Held
                    }
                    "0" => {
                        self.pressed = Some(at);
                        self.last_press = Some(at);
                        if !self.allowed.scroll {
                            // Fingers may scroll what is around.
                            return Did::Handled;
                        }
                        mover.grab(at, now);
                        Did::Held
                    }
                    "2" => Did::Menu(at),
                    _ => Did::Nothing,
                }
            }
            "pointermove" if !mover.is_held() => {
                self.pressed = self.pressed.filter(|from| !moved(*from));
                Did::Nothing
            }
            "pointermove" => {
                if self.pressed.is_some_and(|from| !moved(from)) {
                    return Did::Handled;
                }
                self.pressed = None;
                // One of them holds it.
                mover.drag(at, now);
                mover.turn_with((
                    if self.allowed.rotate {
                        at.0
                    } else {
                        self.turns_from.0
                    },
                    if self.allowed.tilt {
                        at.1
                    } else {
                        self.turns_from.1
                    },
                ));
                Did::Moved
            }
            "pointerup" => {
                let is_held = mover.is_held();
                let opens_menu = std::mem::take(&mut self.opens_menu);
                match self.pressed.take() {
                    Some(at) => {
                        if is_held {
                            mover.stop();
                        }
                        match opens_menu {
                            true => Did::Menu(at),
                            false => Did::Clicked(at),
                        }
                    }
                    None if is_held => {
                        mover.release(now);
                        Did::Moved
                    }
                    None => Did::Nothing,
                }
            }
            "pointercancel" => {
                self.pressed = None;
                self.opens_menu = false;
                if mover.is_held() {
                    mover.stop();
                }
                Did::Handled
            }
            // Such as that it has got the pointer
            _ => Did::Handled,
        }
    }

    fn pinch(&mut self, mover: &mut Mover, props: &[Prop], at: At) -> Did {
        let Allowed { zoom, rotate, .. } = self.allowed;
        let is_wheel = get(props, "source") == Some("wheel");
        let phase = get(props, "phase").unwrap_or_default();
        if !zoom && (is_wheel || phase == "double-tap" || !(rotate && mover.can_turn)) {
            return Did::Nothing;
        }
        self.pressed = None;
        let at = self.around(mover, at);
        match phase {
            "double-tap" => mover.zoom_step(true, at),
            "move" if is_wheel => {
                // It goes in steps, so the map has to get there by itself.
                let by = number(props, "delta").unwrap_or(1.0).max(0.01).log2();
                mover.zoom_by(by, at);
            }
            _ if is_wheel => {}
            "start" => mover.pinch(at),
            "move" => {
                let scale = number(props, "scale").filter(|_| zoom).unwrap_or(1.0);
                let turned = number(props, "rotation").filter(|_| rotate).unwrap_or(0.0);
                mover.pinch_to(scale, turned, at);
            }
            _ => mover.end_pinch(at),
        }
        Did::Moved
    }

    /// Keys without others, which only count if the map has the focus
    fn key(&mut self, mover: &mut Mover, props: &[Prop]) -> Did {
        let others = ["mod-ctrl", "mod-meta", "mod-alt"];
        if others.iter().any(|m| has(props, m)) {
            return Did::Nothing;
        }
        let key = get(props, "key").unwrap_or_default();
        let Some(way) = (match key {
            "ArrowLeft" => Some((-1.0, 0.0)),
            "ArrowRight" => Some((1.0, 0.0)),
            "ArrowUp" => Some((0.0, 1.0)),
            "ArrowDown" => Some((0.0, -1.0)),
            "+" | "=" | "-" if self.allowed.zoom => {
                mover.zoom_step(key != "-", mover.middle());
                return Did::Moved;
            }
            _ => None,
        }) else {
            return Did::Nothing;
        };
        if has(props, "mod-shift") && mover.can_turn {
            return self.turn(mover, (way.0 * TURN, way.1 * TILT));
        }
        if !self.allowed.scroll {
            return Did::Nothing;
        }
        mover.move_by((-way.0 * STEP, way.1 * STEP));
        Did::Moved
    }

    /// How far to the right, and how far to the horizon, in degrees
    pub fn turn(&self, mover: &mut Mover, by: (f64, f64)) -> Did {
        let Allowed { rotate, tilt, .. } = self.allowed;
        let by = (
            if rotate { by.0 } else { 0.0 },
            if tilt { by.1 } else { 0.0 },
        );
        if !mover.can_turn || by == (0.0, 0.0) {
            return Did::Nothing;
        }
        mover.turn_by(by.0, by.1);
        Did::Moved
    }

    /// The pointer on the compass, which turns with it, and the map does, too. A click makes both as they usually are.
    /// `side` is how large the compass is.
    pub fn hold_compass(
        &mut self,
        mover: &mut Mover,
        kind: &str,
        props: &[Prop],
        side: f64,
    ) -> Did {
        let at = point(props);
        let from_middle = (at.0 - side / 2.0, at.1 - side / 2.0);
        match kind {
            "pointerdown" => {
                if !mover.can_turn || get(props, "button").unwrap_or("0") != "0" {
                    return Did::Nothing;
                }
                mover.grab_to_turn(at);
                self.spin = Some(Spin::new(from_middle));
                Did::Held
            }
            "pointermove" => {
                let Some(spin) = &mut self.spin else {
                    return Did::Nothing;
                };
                match spin.turn(from_middle).filter(|_| self.allowed.rotate) {
                    Some(turned) => {
                        mover.spin(turned);
                        Did::Moved
                    }
                    None => Did::Handled,
                }
            }
            "pointerup" => {
                let Some(spin) = self.spin.take() else {
                    return Did::Nothing;
                };
                if spin.is_click {
                    mover.stop();
                    to_north(mover);
                } else {
                    mover.end_spin();
                }
                Did::Moved
            }
            "pointercancel" => {
                self.spin = None;
                mover.stop();
                Did::Handled
            }
            _ => Did::Handled,
        }
    }
}

/// As maps usually are
pub fn to_north(mover: &mut Mover) {
    if !mover.goal().is_flat() {
        mover.turn_to(0.0, 0.0);
    }
}

/// To the side, or back to looking down. Returns whether that is possible.
pub fn lean(mover: &mut Mover) -> bool {
    if mover.can_turn {
        let goal = mover.goal();
        let pitch = if goal.pitch > 0.0 { 0.0 } else { LEAN };
        mover.turn_to(goal.bearing, pitch);
    }
    mover.can_turn
}

#[cfg(test)]
mod tests {
    use byo_kit::out::{flag, val};

    use super::*;
    use crate::geo::{Camera, Place};

    fn mover() -> Mover {
        let mut mover = Mover::new(Camera::at(Place::new(0.0, 0.0).unwrap(), 5.0));
        mover.resize((400.0, 300.0));
        mover.has_motion = false;
        mover
    }

    fn at(x: f64, y: f64) -> Vec<Prop> {
        vec![val("x", x.to_string()), val("y", y.to_string())]
    }

    fn nothing() -> Allowed {
        Allowed {
            scroll: false,
            zoom: false,
            rotate: false,
            tilt: false,
        }
    }

    #[test]
    fn only_what_is_allowed() {
        let (mut mover, mut hands) = (mover(), Hands::default());
        hands.allowed = nothing();
        let before = mover.camera;
        let scroll = [val("delta-y", "30")];
        let pinch = [val("phase", "start"), val("source", "touch")];
        let events: [(&str, &[Prop]); 5] = [
            ("scroll", &scroll),
            ("pinch", &pinch),
            ("keydown", &[val("key", "ArrowUp")]),
            ("keydown", &[val("key", "+")]),
            ("dblclick", &[]),
        ];
        for (kind, props) in events {
            assert_eq!(hands.event(&mut mover, kind, props, 0.0), Did::Nothing);
        }
        assert_eq!(mover.camera, before);
        hands.allowed.scroll = true;
        assert_eq!(hands.event(&mut mover, "scroll", &scroll, 0.0), Did::Moved);
        assert!(mover.camera.y < before.y);
    }

    #[test]
    fn a_click_without_scrolling() {
        let (mut mover, mut hands) = (mover(), Hands::default());
        hands.allowed = nothing();
        let mut event = |kind, x| hands.event(&mut mover, kind, &at(x, 50.0), 0.0);
        assert_eq!(event("pointerdown", 10.0), Did::Handled, "not captured");
        assert_eq!(event("pointerup", 10.0), Did::Clicked((10.0, 50.0)));
        assert_eq!(event("pointerdown", 10.0), Did::Handled);
        assert_eq!(event("pointermove", 50.0), Did::Nothing);
        assert_eq!(event("pointerup", 10.0), Did::Nothing);
    }

    #[test]
    fn zooming_stays_at_the_place() {
        let (mut mover, mut hands) = (mover(), Hands::default());
        hands.allowed.scroll = false;
        let mut wheel = at(10.0, 10.0);
        let more = [("phase", "move"), ("source", "wheel"), ("delta", "2")];
        wheel.extend(more.map(|(key, value)| val(key, value)));
        let before = mover.camera;
        assert_eq!(hands.event(&mut mover, "pinch", &wheel, 0.0), Did::Moved);
        assert_eq!(mover.camera.zoom, 6.0);
        assert!((mover.camera.x - before.x).abs() < 1e-9);
    }

    #[test]
    fn only_one_way_to_turn() {
        let (mut mover, mut hands) = (mover(), Hands::default());
        mover.can_turn = true;
        hands.allowed.rotate = false;
        let mut down = at(200.0, 200.0);
        down.push(val("button", "2"));
        assert_eq!(
            hands.event(&mut mover, "pointerdown", &down, 0.0),
            Did::Held
        );
        let to = at(260.0, 120.0);
        assert_eq!(hands.event(&mut mover, "pointermove", &to, 0.1), Did::Moved);
        assert!(mover.camera.bearing == 0.0 && mover.camera.pitch > 0.0);
        let keys = [val("key", "ArrowLeft"), flag("mod-shift")];
        assert_eq!(hands.event(&mut mover, "keydown", &keys, 0.2), Did::Nothing);
    }
}
