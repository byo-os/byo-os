//! Two fingers that move apart or together, as `!pinch`. See “Pinching” in `INPUT.md`.
//!
//! There are three ways to do it: on a touchpad, which the system tells us about in its own way
//! ([`mac`] and [`wayland`]), on a touchscreen, where we look at the fingers ourselves, and with
//! the wheel and Ctrl. They all become [`Input`], and one system sends the events.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(all(target_os = "linux", feature = "windows"))]
mod wayland;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::ecs::system::SystemParam;
use bevy::picking::PickingSystems;
use bevy::picking::events::pointer_events;
use bevy::picking::hover::{HoverMap, generate_hovermap};
use bevy::picking::pointer::{PointerId, PointerLocation};
use bevy::prelude::*;
use bevy::window::RequestRedraw;
use byo::Prop;
use byo::byte_str::ByteStr;
use byo::protocol::EventKind;

use super::config::EventSubscriptions;
use super::engine::Modifiers;
use super::observers::Dispatcher;
use super::seat::Seats;
use crate::idle::Idle;
use crate::screens::Screens;
use crate::scroll::TouchpadStep;

/// How far the wheel turns, in logical pixels, until something is e times as large
const WHEEL: f64 = 100.0;

/// Whoever turns the wheel is done if nothing happens for so long.
const PAUSE: Duration = Duration::from_millis(200);

pub fn kind() -> EventKind {
    EventKind::Other(ByteStr::from_static("pinch"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Start,
    Move,
    End,
    Cancel,
    /// Two fingers have tapped twice, which isn't a part of anything that has a start and an end.
    DoubleTap,
}

/// Who does it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Touchpad,
    Touch,
    Wheel,
}

/// What an event says besides where it is
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pinch {
    pub phase: Phase,
    pub source: Source,
    /// Since the start
    pub scale: f64,
    /// Since the last event that was sent
    pub delta: f64,
    /// To the right, in degrees
    pub rotation: f64,
    pub rotation_delta: f64,
}

impl Pinch {
    /// It takes the place of an earlier one that nobody has got yet.
    pub fn replace(&mut self, earlier: &Self) {
        self.delta *= earlier.delta;
        self.rotation_delta += earlier.rotation_delta;
    }

    pub fn props(&self) -> Vec<Prop> {
        let phase = match self.phase {
            Phase::Start => "start",
            Phase::Move => "move",
            Phase::End => "end",
            Phase::Cancel => "cancel",
            Phase::DoubleTap => "double-tap",
        };
        let source = match self.source {
            Source::Touchpad => "touchpad",
            Source::Touch => "touch",
            Source::Wheel => "wheel",
        };
        let mut props = vec![Prop::val("phase", phase), Prop::val("source", source)];
        if self.phase != Phase::DoubleTap {
            let numbers = [
                ("scale", self.scale),
                ("delta", self.delta),
                ("rotation", self.rotation),
                ("rotation-delta", self.rotation_delta),
            ];
            props.extend(numbers.map(|(name, value)| Prop::val(name, format!("{value:.5}"))));
        }
        props
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    /// On an object, or on that which the mouse is over
    Start(Option<(Entity, Vec2)>),
    /// How much larger, how far it turns, and how far the middle moves
    Move(f64, f64, Vec2),
    End,
    Cancel,
    #[cfg_attr(not(target_os = "macos"), expect(dead_code))]
    DoubleTap,
    /// This finger isn't a pointer of its own any more.
    Take(u64),
}

/// A step of something that someone does
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Input(Source, Step);

/// Where other threads, and what the system calls, put what they see on a touchpad
#[derive(Clone, Default)]
pub struct Feed(Arc<Mutex<Vec<Input>>>);

impl Feed {
    #[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
    fn push(&self, step: Step) {
        if let Ok(mut inputs) = self.0.lock() {
            inputs.push(Input(Source::Touchpad, step));
        }
    }

    fn take(&self) -> Vec<Input> {
        self.0
            .lock()
            .map_or_else(|_| Vec::new(), |mut i| std::mem::take(&mut *i))
    }
}

/// What two fingers on a touchpad do, for whoever reads the device itself
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(all(target_os = "linux", feature = "kms")), allow(dead_code))]
pub enum Pinched {
    Start,
    Move {
        /// How much larger since the last time
        scale: f64,
        /// To the right, in degrees
        turned: f64,
        by: Vec2,
    },
    End {
        is_cancelled: bool,
    },
}

#[cfg_attr(not(all(target_os = "linux", feature = "kms")), allow(dead_code))]
impl Gestures {
    pub fn pinch(&self, step: Pinched) {
        self.feed.push(match step {
            Pinched::Start => Step::Start(None),
            Pinched::Move { scale, turned, by } => Step::Move(scale, turned, by),
            Pinched::End { is_cancelled: true } => Step::Cancel,
            Pinched::End { .. } => Step::End,
        });
    }
}

static TOUCHPAD_STEPS: Mutex<Vec<TouchpadStep>> = Mutex::new(Vec::new());

/// What a touchpad did since last time, where the system tells fingers from momentum
pub fn take_touchpad_steps() -> Vec<TouchpadStep> {
    let steps = TOUCHPAD_STEPS.lock();
    steps.map_or_else(|_| Vec::new(), |mut s| std::mem::take(&mut *s))
}

/// Where two fingers are
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    middle: Vec2,
    distance: f64,
    /// In degrees
    angle: f64,
}

impl Pose {
    fn of(a: Vec2, b: Vec2) -> Self {
        let between = b - a;
        Self {
            middle: (a + b) / 2.0,
            // Fingers have a size. Closer than that, a little would be a lot.
            distance: f64::from(between.length()).max(20.0),
            angle: f64::from(between.y.atan2(between.x).to_degrees()),
        }
    }

    fn step_to(&self, next: &Self) -> Step {
        let turn = (next.angle - self.angle + 180.0).rem_euclid(360.0) - 180.0;
        Step::Move(
            next.distance / self.distance,
            turn,
            next.middle - self.middle,
        )
    }
}

/// What is going on. All of its events go to where it has started.
struct Current {
    source: Source,
    entity: Entity,
    pointer: PointerId,
    at: Vec2,
    scale: f64,
    rotation: f64,
    last: Instant,
}

impl Current {
    fn event(&self, phase: Phase, delta: f64, rotation_delta: f64) -> Pinch {
        Pinch {
            phase,
            source: self.source,
            scale: self.scale,
            delta,
            rotation: self.rotation,
            rotation_delta,
        }
    }
}

#[derive(Resource, Default)]
pub struct Gestures {
    feed: Feed,
    inputs: Vec<Input>,
    current: Option<Current>,
    touch: Option<([u64; 2], Pose)>,
    /// The wheel is turned for this.
    wheel: Option<Entity>,
}

/// Fingers that pinch. They aren't pointers until they are lifted.
#[derive(Resource, Default)]
pub struct Fingers(Vec<u64>);

impl Fingers {
    pub fn has(&self, pointer: &PointerId) -> bool {
        matches!(pointer, PointerId::Touch(finger) if self.0.contains(finger))
    }
}

/// Whether anyone around `entity` wants to know about it
fn is_wanted(
    entity: Entity,
    parents: &Query<&ChildOf>,
    subscriptions: &Query<&EventSubscriptions>,
) -> bool {
    let kind = kind();
    let mut around = std::iter::once(entity).chain(parents.iter_ancestors(entity));
    around.any(|e| subscriptions.get(e).is_ok_and(|s| s.get(&kind).is_some()))
}

impl Gestures {
    /// The wheel was turned, or two fingers have scrolled. Returns whether that is a pinch,
    /// and not for scrolling.
    pub fn turn_wheel(
        &mut self,
        (entity, at): (Entity, Vec2),
        delta: f64,
        modifiers: Modifiers,
        parents: &Query<&ChildOf>,
        subscriptions: &Query<&EventSubscriptions>,
    ) -> bool {
        // Command does what Ctrl does elsewhere.
        if !(modifiers.ctrl || modifiers.meta) || !is_wanted(entity, parents, subscriptions) {
            return false;
        }
        if delta == 0.0 {
            return true;
        }
        let mut push = |step| self.inputs.push(Input(Source::Wheel, step));
        if self.wheel.is_none() {
            push(Step::Start(Some((entity, at))));
            self.wheel = Some(entity);
        }
        // No single turn makes it more than twice as large, whatever a mouse says.
        let factor = (delta / WHEEL).clamp(-0.7, 0.7).exp();
        push(Step::Move(factor, 0.0, Vec2::ZERO));
        true
    }
}

pub fn build(app: &mut App) {
    app.init_resource::<Gestures>()
        .init_resource::<Fingers>()
        .add_systems(
            PreUpdate,
            track_fingers
                .after(generate_hovermap)
                .before(pointer_events)
                .after(PickingSystems::Backend)
                // That says which fingers there are.
                .after(bevy::input::InputSystems),
        )
        .add_systems(Update, send_pinches);
}

/// Listen to what the system says about touchpads. That needs a window, so tests don't.
pub fn build_touchpads(app: &mut App) {
    #[cfg(target_os = "macos")]
    app.add_systems(
        Startup,
        // AppKit only wants to hear that from the main thread.
        |gestures: Res<Gestures>, _main: bevy::ecs::system::NonSendMarker| {
            mac::watch(gestures.feed.clone());
        },
    );
    #[cfg(all(target_os = "linux", feature = "windows"))]
    app.add_systems(Update, wayland::watch_window);
    #[cfg(not(any(target_os = "macos", all(target_os = "linux", feature = "windows"))))]
    let _ = app;
}

/// What is in front, of all that a pointer is over
pub(crate) fn front(hover: &HoverMap, pointer: &PointerId) -> Option<Entity> {
    let hits = hover.get(pointer)?;
    let front = hits.iter().min_by(|a, b| a.1.depth.total_cmp(&b.1.depth));
    front.map(|(entity, _)| *entity)
}

#[derive(SystemParam)]
pub(super) struct Wishes<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    subscriptions: Query<'w, 's, &'static EventSubscriptions>,
}

/// See whether two fingers on the screen are on something that can be pinched. This is before
/// they become events, so that whoever gets a pinch doesn't think that something is dragged.
pub(super) fn track_fingers(
    touches: Res<Touches>,
    hover: Res<HoverMap>,
    wishes: Wishes,
    mut gestures: ResMut<Gestures>,
    mut fingers: ResMut<Fingers>,
    screens: Res<Screens>,
) {
    let place = |t: &bevy::input::touch::Touch| t.position() + screens.finger(t.id());
    if gestures.touch.is_none() && fingers.0.is_empty() && !touches.any_just_pressed() {
        return;
    }
    // Their release is in the same frame.
    fingers.0.retain(|id| {
        touches.get_pressed(*id).is_some()
            || touches.just_released(*id)
            || touches.just_canceled(*id)
    });
    if let Some((ids, pose)) = gestures.touch {
        let step = match ids.map(|id| touches.get_pressed(id).map(place)) {
            [Some(a), Some(b)] => {
                let next = Pose::of(a, b);
                if next == pose {
                    return;
                }
                gestures.touch = Some((ids, next));
                pose.step_to(&next)
            }
            _ => {
                gestures.touch = None;
                match touches.any_just_canceled() {
                    true => Step::Cancel,
                    false => Step::End,
                }
            }
        };
        gestures.inputs.push(Input(Source::Touch, step));
        return;
    }
    let mut free: Vec<_> = touches
        .iter()
        .filter(|t| !fingers.0.contains(&t.id()))
        .collect();
    free.sort_by_key(|t| t.id());
    let [a, b, ..] = free[..] else {
        return;
    };
    let mut over = [a, b]
        .into_iter()
        .filter_map(|t| front(&hover, &PointerId::Touch(t.id())));
    let Some(entity) = over.next() else {
        return;
    };
    if !is_wanted(entity, &wishes.parents, &wishes.subscriptions) {
        return;
    }
    let pose = Pose::of(place(a), place(b));
    for finger in [a, b] {
        // Nobody has heard of those that are new.
        if !touches.just_pressed(finger.id()) {
            gestures
                .inputs
                .push(Input(Source::Touch, Step::Take(finger.id())));
        }
        fingers.0.push(finger.id());
    }
    let start = Step::Start(Some((entity, pose.middle)));
    gestures.inputs.push(Input(Source::Touch, start));
    gestures.touch = Some(([a.id(), b.id()], pose));
}

/// Tell the objects.
#[allow(clippy::too_many_arguments)]
fn send_pinches(
    mut gestures: ResMut<Gestures>,
    dispatcher: Dispatcher,
    hover: Res<HoverMap>,
    keys: Res<ButtonInput<KeyCode>>,
    pointers: Query<(&PointerId, &PointerLocation)>,
    seats: Option<Res<Seats>>,
    idle: Option<ResMut<Idle>>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let place = |pointer: &PointerId| {
        let (_, place) = pointers.iter().find(|(id, _)| *id == pointer)?;
        place.location.as_ref().map(|l| l.position)
    };
    let mouse = || Some((front(&hover, &PointerId::Mouse)?, place(&PointerId::Mouse)?));
    let mut inputs = gestures.feed.take();
    inputs.append(&mut gestures.inputs);
    if !inputs.is_empty()
        && let Some(mut idle) = idle
        && let Some(seat) = seats.as_ref().and_then(|s| s.pointer_seat())
    {
        idle.note(seat);
    }
    let finish = |gestures: &mut Gestures, phase| {
        if let Some(current) = gestures.current.take() {
            let event = current.event(phase, 1.0, 0.0);
            dispatcher.pinch(current.entity, &current.pointer, current.at, event);
        }
        gestures.wheel = None;
    };
    for Input(source, step) in inputs {
        match step {
            Step::Take(finger) => {
                let pointer = PointerId::Touch(finger);
                let over = front(&hover, &pointer);
                if let (Some(entity), Some(at)) = (over, place(&pointer)) {
                    dispatcher.cancel(entity, &pointer, at);
                }
            }
            Step::Start(place) => {
                let wheel = gestures.wheel;
                finish(&mut gestures, Phase::Cancel);
                gestures.wheel = wheel.filter(|_| source == Source::Wheel);
                let Some((entity, at)) = place.or_else(mouse) else {
                    continue;
                };
                let current = Current {
                    source,
                    entity,
                    pointer: PointerId::Mouse,
                    at,
                    scale: 1.0,
                    rotation: 0.0,
                    last: Instant::now(),
                };
                let event = current.event(Phase::Start, 1.0, 0.0);
                dispatcher.pinch(entity, &current.pointer, at, event);
                gestures.current = Some(current);
            }
            Step::DoubleTap => {
                if let Some((entity, at)) = mouse() {
                    let event = Pinch {
                        phase: Phase::DoubleTap,
                        source,
                        scale: 1.0,
                        delta: 1.0,
                        rotation: 0.0,
                        rotation_delta: 0.0,
                    };
                    dispatcher.pinch(entity, &PointerId::Mouse, at, event);
                }
            }
            // What was started by someone else has ended this one already.
            _ if gestures.current.as_ref().is_none_or(|c| c.source != source) => {}
            Step::Move(factor, turn, by) => {
                if let Some(current) = &mut gestures.current
                    && factor.is_finite()
                    && factor > 0.0
                {
                    current.scale *= factor;
                    current.rotation += turn;
                    current.at += by;
                    current.last = Instant::now();
                    let event = current.event(Phase::Move, factor, turn);
                    dispatcher.pinch(current.entity, &current.pointer, current.at, event);
                }
            }
            Step::End => finish(&mut gestures, Phase::End),
            Step::Cancel => finish(&mut gestures, Phase::Cancel),
        }
    }
    let wheel = gestures
        .current
        .as_ref()
        .filter(|c| c.source == Source::Wheel);
    if let Some(current) = wheel {
        // Nobody says when a wheel stops.
        let held = [
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ];
        if current.last.elapsed() > PAUSE || !keys.any_pressed(held) {
            finish(&mut gestures, Phase::End);
        } else {
            redraw.write(RequestRedraw);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_fingers() {
        let start = Pose::of(Vec2::new(100.0, 100.0), Vec2::new(200.0, 100.0));
        assert_eq!(start.middle, Vec2::new(150.0, 100.0));
        let wide = Pose::of(Vec2::new(60.0, 110.0), Vec2::new(260.0, 110.0));
        assert_eq!(
            start.step_to(&wide),
            Step::Move(2.0, 0.0, Vec2::new(10.0, 10.0))
        );
        // Down is where y is larger, so this is to the right.
        let turned = Pose::of(Vec2::new(150.0, 50.0), Vec2::new(150.0, 150.0));
        let Step::Move(factor, turn, by) = start.step_to(&turned) else {
            panic!("not a move");
        };
        assert!((factor - 1.0).abs() < 1e-6 && (turn - 90.0).abs() < 1e-3);
        assert_eq!(by, Vec2::ZERO);
        // The short way around
        let (a, b) = (
            Pose {
                angle: 170.0,
                ..start
            },
            Pose {
                angle: -170.0,
                ..start
            },
        );
        assert_eq!(a.step_to(&b), Step::Move(1.0, 20.0, Vec2::ZERO));
        assert_eq!(b.step_to(&a), Step::Move(1.0, -20.0, Vec2::ZERO));
        // On top of each other
        let one = Pose::of(Vec2::ZERO, Vec2::ZERO);
        assert_eq!(one.step_to(&one), Step::Move(1.0, 0.0, Vec2::ZERO));
    }

    #[test]
    fn what_was_missed_is_in_the_next() {
        let event = |scale, delta, rotation_delta| Pinch {
            phase: Phase::Move,
            source: Source::Touch,
            scale,
            delta,
            rotation: 7.0,
            rotation_delta,
        };
        let mut last = event(3.0, 1.5, 2.0);
        last.replace(&event(2.0, 2.0, 5.0));
        assert_eq!(last, event(3.0, 3.0, 7.0));
        let props = last.props();
        assert!(props.contains(&Prop::val("phase", "move")));
        assert!(props.contains(&Prop::val("scale", "3.00000")));
    }
}
