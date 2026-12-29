//! `screen-edge`: someone pushes a pointer against an outer edge of a screen, where it can't go any further. See
//! `INPUT.md`.
//!
//! Where a pointer is says nothing then, but how far the mouse was moved does.

use bevy::ecs::entity::EntityHashMap;
use bevy::input::mouse::MouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, RequestRedraw};
use byo::byte_str::ByteStr;
use byo::protocol::EventKind;
use byo::{FromProps, Prop};

use super::remote::RemoteMotion;
use super::{Screen, Screens, turn};
use crate::events::engine::{EngineHandle, EngineInput};
use crate::events::lock::PointerLock;
use crate::events::seat::Seats;
use crate::locked::Locked;
use crate::tree::ByoNode;

/// So close to it, in logical pixels, a pointer is at an edge. The last pixel is one before it, or a part of one.
const CLOSE: f32 = 2.0;

/// Someone who doesn't push for so long has stopped, in seconds.
const PAUSE: f64 = 0.25;

/// Moving back by less than this in a frame is only a hand that shakes.
const BACK: f32 = 1.0;

/// Nobody pushes further than that, whatever a mouse says.
const MOST: f32 = 1e5;

/// An edge that someone wants to hear of
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct EdgeProps {
    /// The ID of a `screen`, or the main one
    pub of: Option<String>,
    /// `left`, `right`, `top` or `bottom`
    pub side: Option<String>,
    /// Only this part of it, in logical pixels from its left or upper end
    pub from: Option<f32>,
    pub to: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "top" => Some(Self::Top),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }

    fn outwards(self) -> Vec2 {
        match self {
            Self::Left => Vec2::NEG_X,
            Self::Right => Vec2::X,
            Self::Top => Vec2::NEG_Y,
            Self::Bottom => Vec2::Y,
        }
    }

    /// How far a place in a screen of this size is from the edge, and where along it
    fn place(self, at: Vec2, size: Vec2) -> (f32, f32) {
        match self {
            Self::Left => (at.x, at.y),
            Self::Right => (size.x - at.x, at.y),
            Self::Top => (at.y, at.x),
            Self::Bottom => (size.y - at.y, at.x),
        }
    }
}

impl EdgeProps {
    /// Where a pointer is on the screen, if it is at this part of the edge, and there is no other screen behind it
    fn place(&self, screens: &Screens, at: Vec2) -> Option<(Side, Vec2)> {
        let side = Side::parse(self.side.as_deref()?)?;
        let screen = match &self.of {
            Some(id) => screens.get(id)?,
            None => screens.main()?,
        };
        let corner = Vec2::new(screen.place.x as f32, screen.place.y as f32);
        let size = Vec2::new(screen.width(), screen.height());
        let inside = at - corner;
        let (far, along) = side.place(inside, size);
        let is_at = (-CLOSE..=CLOSE).contains(&far)
            && along >= self.from.unwrap_or(f32::NEG_INFINITY)
            && along <= self.to.unwrap_or(f32::INFINITY);
        let is_on = (screens.at(at)).is_some_and(|s| s.id == screen.id);
        let beyond = at + side.outwards() * (far + 1.0);
        let is_next = |s: &Screen| {
            let (x, y) = (f64::from(beyond.x), f64::from(beyond.y));
            s.id != screen.id && s.is_next_to(screen) && s.place.contains(x, y)
        };
        (is_at && is_on && !screens.iter().any(is_next)).then_some((side, inside))
    }
}

/// How far someone has pushed against one edge
#[derive(Default, Debug)]
pub struct Push {
    by: f32,
    last: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Told {
    By(f32),
    End,
}

impl Push {
    /// A frame in which the mouse was moved so far outwards, while it is there or not
    fn step(&mut self, is_there: bool, outwards: f32, now: f64) -> Option<Told> {
        let is_pushed = self.by > 0.0;
        if is_there && outwards > 0.0 {
            self.by = (self.by + outwards).min(MOST);
            self.last = now;
            return Some(Told::By(self.by));
        }
        let is_over = !is_there || outwards <= -BACK || now - self.last >= PAUSE;
        if is_pushed && is_over {
            self.by = 0.0;
            return Some(Told::End);
        }
        None
    }
}

/// `button` of the one that is held, as in the events of pointers
fn held(buttons: &ButtonInput<MouseButton>) -> Option<u8> {
    let all = [
        (MouseButton::Left, 0),
        (MouseButton::Middle, 1),
        (MouseButton::Right, 2),
    ];
    all.into_iter()
        .find_map(|(button, number)| buttons.pressed(button).then_some(number))
}

/// PreUpdate system: tell whoever has an edge that someone pushes against it.
#[allow(clippy::too_many_arguments)]
pub fn watch(
    edges: Query<(Entity, &ByoNode, &EdgeProps)>,
    screens: Res<Screens>,
    mut motion: MessageReader<MouseMotion>,
    mut remote: ResMut<RemoteMotion>,
    windows: Query<(&Window, Option<&CursorOptions>)>,
    buttons: Res<ButtonInput<MouseButton>>,
    (lock, locked): (Option<Res<PointerLock>>, Option<Res<Locked>>),
    seats: Option<Res<Seats>>,
    engine: Option<Res<EngineHandle>>,
    time: Res<Time>,
    mut redraw: MessageWriter<RequestRedraw>,
    mut pushes: Local<EntityHashMap<Push>>,
) {
    let remote = std::mem::take(remote.bypass_change_detection());
    if edges.is_empty() {
        motion.clear();
        pushes.clear();
        return;
    }
    // Those of `.point` are among them, but only as far as the pointer went.
    let real: Vec2 = motion.read().map(|m| m.delta).sum::<Vec2>() - remote.told;
    // Mice are heard of also if they are over the window of someone else.
    let is_here = windows.iter().any(|(w, _)| w.cursor_position().is_some());
    let turn = screens.mouse.and_then(|at| screens.at(at)).map(|s| s.turn);
    let real = match is_here {
        true => turn::way_to_content(real, turn.unwrap_or(0)),
        false => Vec2::ZERO,
    };
    let moved = real + remote.meant;
    let moved = if moved.is_finite() { moved } else { Vec2::ZERO };
    let is_grabbed = lock.is_some_and(|l| l.0.is_some())
        || (windows.iter()).any(|(_, c)| c.is_some_and(|c| c.grab_mode != CursorGrabMode::None));
    let at = screens.mouse.filter(|_| !is_grabbed && locked.is_none());

    let now = time.elapsed_secs_f64();
    pushes.retain(|entity, _| edges.contains(*entity));
    let (Some(seats), Some(engine)) = (seats, engine) else {
        return;
    };
    for (entity, node, props) in &edges {
        let Some(id) = &node.id else {
            continue;
        };
        let place = at.and_then(|at| props.place(&screens, at));
        let outwards = place.map_or(0.0, |(side, _)| moved.dot(side.outwards()));
        let push = pushes.entry(entity).or_default();
        let Some(told) = push.step(place.is_some(), outwards, now) else {
            continue;
        };
        let mut event = Vec::new();
        if let Some((_, at)) = place {
            event.push(Prop::val("x", format!("{:.1}", at.x)));
            event.push(Prop::val("y", format!("{:.1}", at.y)));
        }
        match told {
            Told::By(by) => event.push(Prop::val("by", format!("{by:.1}"))),
            Told::End => event.extend([Prop::val("by", "0"), Prop::flag("end")]),
        }
        if let Some(button) = held(&buttons) {
            event.push(Prop::val("button", button.to_string()));
        }
        if let Some(seat) = seats.pointer_seat() {
            event.push(Prop::val("seat", seat));
        }
        engine.send(EngineInput::Direct {
            kind: EventKind::Other(ByteStr::from_static("push")),
            id: id.clone(),
            props: event,
        });
    }
    if pushes.values().any(|p| p.by > 0.0) {
        // Nothing else may happen until someone has stopped.
        redraw.write(RequestRedraw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_push_adds_up_until_it_stops() {
        let mut push = Push::default();
        assert_eq!(push.step(false, 5.0, 0.0), None);
        assert_eq!(push.step(true, 0.0, 0.0), None);
        assert_eq!(push.step(true, 5.0, 1.0), Some(Told::By(5.0)));
        assert_eq!(push.step(true, 7.5, 1.1), Some(Told::By(12.5)));
        // It goes on after a moment, or if the hand shakes.
        assert_eq!(push.step(true, 0.0, 1.2), None);
        assert_eq!(push.step(true, -0.5, 1.2), None);
        assert_eq!(push.step(true, 1.0, 1.3), Some(Told::By(13.5)));
        assert_eq!(push.step(true, 0.0, 1.6), Some(Told::End));
        assert_eq!(push.step(true, 0.0, 1.7), None);
        // The next one begins at 0.
        assert_eq!(push.step(true, 2.0, 2.0), Some(Told::By(2.0)));
        assert_eq!(push.step(true, -3.0, 2.0), Some(Told::End));
        assert_eq!(push.step(true, 2.0, 2.1), Some(Told::By(2.0)));
        assert_eq!(push.step(false, 2.0, 2.1), Some(Told::End));
        assert_eq!(push.step(true, 1e9, 3.0), Some(Told::By(MOST)));
    }

    /// Whatever someone does, each push has one end, and never gets smaller before.
    #[test]
    fn each_push_has_one_end() {
        let mut push = Push::default();
        let (mut seed, mut now, mut before) = (7_u32, 0.0, 0.0);
        for _ in 0..5000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let bits = seed >> 16;
            now += f64::from(bits % 7) * 0.05;
            let outwards = (bits >> 3) as f32 % 21.0 - 10.0;
            match push.step(bits % 5 != 0, outwards, now) {
                Some(Told::By(by)) => {
                    assert!(by > before && outwards > 0.0);
                    before = by;
                }
                Some(Told::End) => {
                    assert!(before > 0.0);
                    before = 0.0;
                }
                None => {}
            }
            assert_eq!(push.by, before);
        }
    }

    #[test]
    fn how_far_it_is_to_each_side() {
        let (at, size) = (Vec2::new(10.0, 20.0), Vec2::new(100.0, 50.0));
        let place = |side: &str| Side::parse(side).unwrap().place(at, size);
        assert_eq!(place("left"), (10.0, 20.0));
        assert_eq!(place("right"), (90.0, 20.0));
        assert_eq!(place("top"), (20.0, 10.0));
        assert_eq!(place("bottom"), (30.0, 10.0));
        assert_eq!(Side::parse("middle"), None);
    }
}
