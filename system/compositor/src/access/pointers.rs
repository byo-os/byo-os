//! `pointer-filter`: a mouse for hands that shake, and how fast and close to each other clicks have to be. Also the keys of the
//! number pad that move the pointer.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::picking::pointer::{PointerAction, PointerButton, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::window::RequestRedraw;
use byo::protocol::EventKind;
use byo::{FromProps, Prop};
use byo_access::keys::{Mouse, mouse_key, mouse_speed};
use byo_access::steady::{Hold, Steady};

use crate::events::engine::{ClickTimes, EngineHandle, EngineInput};
use crate::screens::{RemoteHand, RemoteInput, RemoteStep, Screens};
use crate::style::theme::Made;
use crate::tree::ByoNode;

#[derive(Component, Debug, Default, Clone, PartialEq, FromProps)]
pub struct PointerFilterProps {
    /// How much a hand that shakes is smoothed, from 0 to 1
    pub steady: Option<f32>,
    /// How far the pointer has to go before what is pressed is dragged, in logical pixels. Until then, it stays where it is.
    pub hold_still: Option<f32>,
    /// How much later a second click can be to be a double one, in milliseconds
    pub double_click: Option<f32>,
    /// How far apart both can be, and how far a click can go, in logical pixels
    pub click_distance: Option<f32>,
    pub disabled: bool,
}

type Filters<'w, 's> = Query<'w, 's, (&'static PointerFilterProps, &'static Made)>;

fn current<'a>(filters: &'a Filters) -> Option<&'a PointerFilterProps> {
    let last = filters
        .iter()
        .filter(|(f, _)| !f.disabled)
        .max_by_key(|(_, made)| made.0);
    last.map(|(f, _)| f)
}

/// Update system: what counts as a click
pub fn set_times(filters: Filters, mut last: Local<Option<PointerFilterProps>>) {
    let new = current(&filters);
    if last.as_ref() == new {
        return;
    }
    let ms = new.and_then(|f| f.double_click).filter(|t| t.is_finite());
    let distance = new.and_then(|f| f.click_distance).filter(|d| d.is_finite());
    ClickTimes::set(
        ms.map(|ms| Duration::from_secs_f32(ms.clamp(100.0, 5000.0) / 1000.0)),
        distance.map(|d| f64::from(d.clamp(2.0, 100.0))),
    );
    *last = new.cloned();
}

/// Where the pointer really is, and where it is for everyone
#[derive(Resource, Default)]
pub struct Steadied {
    steady: Option<(f32, Steady)>,
    hold: Hold,
    /// What the mouse said last, which the pointer still has to get to
    raw: Option<(Vec2, PointerInput)>,
}

/// So close to where the mouse is, the pointer is there.
const THERE: f32 = 0.4;

/// First system: smooth what the mouse does. What others move with messages is meant as it is.
pub fn steady(
    filters: Filters,
    mut screens: ResMut<Screens>,
    mut hand: ResMut<RemoteHand>,
    mut state: ResMut<Steadied>,
    mut inputs: ResMut<Messages<PointerInput>>,
    mut cursor: Local<bevy::ecs::message::MessageCursor<PointerInput>>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let filter = current(&filters);
    let strength = filter.and_then(|f| f.steady).filter(|s| *s > 0.0);
    let radius = filter.and_then(|f| f.hold_still).filter(|r| *r > 0.0);
    if strength.is_none() && radius.is_none() {
        if state.steady.take().is_some() {
            hand.is_drawn = false;
        }
        state.raw = None;
        cursor.clear(&inputs);
        return;
    }
    if hand.has_moved() {
        if let Some((_, steady)) = &mut state.steady {
            steady.reset();
        }
        state.raw = None;
        cursor.clear(&inputs);
        return;
    }
    match (strength, &mut state.steady) {
        (Some(new), Some((old, _))) if *old == new => {}
        (Some(new), steady) => *steady = Some((new, Steady::new(f64::from(new)))),
        (None, steady) => *steady = None,
    }
    let now = Instant::now();
    let state = &mut *state;
    let place = |state: &mut Steadied, raw: Vec2| {
        let raw = raw.as_dvec2().to_array();
        let smooth = match &mut state.steady {
            Some((_, steady)) => steady.update(raw, now),
            None => raw,
        };
        let held = state.hold.place(smooth, f64::from(radius.unwrap_or(0.0)));
        bevy::math::DVec2::from(held).as_vec2()
    };
    let old = screens.mouse;
    let mut has_moved = false;
    for input in cursor.read_mut(&mut inputs) {
        if input.pointer_id != PointerId::Mouse {
            continue;
        }
        match input.action {
            PointerAction::Move { .. } => {
                let raw = input.location.position;
                let at = place(state, raw);
                input.location.position = at;
                input.action = PointerAction::Move {
                    delta: at - old.unwrap_or(at),
                };
                state.raw = Some((raw, input.clone()));
                screens.bypass_change_detection().mouse = Some(at);
                has_moved = true;
            }
            action => {
                if let Some(at) = screens.mouse {
                    input.location.position = at;
                }
                match action {
                    PointerAction::Press(PointerButton::Primary) => {
                        let at = input.location.position.as_dvec2().to_array();
                        state.hold.press(at);
                    }
                    PointerAction::Release(PointerButton::Primary) => state.hold.release(),
                    _ => {}
                }
            }
        }
    }
    if !has_moved && let Some((raw, mut input)) = state.raw.clone() {
        // It goes on to where the mouse is, although that doesn't say anything more.
        let at = place(state, raw);
        let is_there = (at - raw).length() < THERE || at == old.unwrap_or(at);
        if is_there {
            state.raw = None;
        }
        if Some(at) != old {
            input.location.position = at;
            input.action = PointerAction::Move {
                delta: at - old.unwrap_or(at),
            };
            screens.bypass_change_detection().mouse = Some(at);
            inputs.write(input);
            cursor.clear(&inputs);
        }
    }
    if state.raw.is_some() {
        redraw.write(RequestRedraw);
    }
    // That of the system is where the mouse is, so there has to be another one.
    if state.steady.is_some() && (has_moved || state.raw.is_some()) {
        hand.is_drawn = true;
    }
}

/// What the number pad does with the pointer now
#[derive(Resource)]
pub struct MouseKeys(Mutex<Pad>);

struct Pad {
    /// Directions that are held, and since when
    held: Vec<(KeyCode, Vec2, Instant)>,
    most: f32,
    button: &'static str,
    steps: Vec<RemoteStep>,
    last: Option<Instant>,
}

impl Default for MouseKeys {
    fn default() -> Self {
        Self(Mutex::new(Pad {
            held: Vec::new(),
            most: 0.0,
            button: "left",
            steps: Vec::new(),
            last: None,
        }))
    }
}

fn button(name: &str) -> MouseButton {
    match name {
        "right" => MouseButton::Right,
        "middle" => MouseButton::Middle,
        _ => MouseButton::Left,
    }
}

impl MouseKeys {
    /// Returns whether a key is for the pointer. `most` is in logical pixels per second.
    pub fn take(&self, input: &KeyboardInput, most: f32, now: Instant) -> bool {
        let Some(does) = mouse_key(&crate::events::seat::code_name(&input.key_code)) else {
            return false;
        };
        let mut pad = self.0.lock().unwrap();
        pad.most = most.clamp(50.0, 5000.0);
        let is_down = input.state == ButtonState::Pressed;
        if !is_down {
            pad.held.retain(|(code, ..)| *code != input.key_code);
            return true;
        }
        if input.repeat {
            return true;
        }
        let with = button(pad.button);
        let click = [RemoteStep::Press(with), RemoteStep::Release(with)];
        match does {
            Mouse::Move(x, y) => {
                let way = Vec2::new(x as f32, y as f32).normalize_or_zero();
                // A single press is a single pixel.
                pad.steps.push(RemoteStep::Move(way));
                pad.held.push((input.key_code, way, now));
            }
            Mouse::Click => pad.steps.extend(click),
            Mouse::DoubleClick => pad.steps.extend(click.iter().cloned().chain(click.clone())),
            Mouse::Hold => pad.steps.push(RemoteStep::Press(with)),
            Mouse::Drop => pad.steps.push(RemoteStep::Release(with)),
            Mouse::Use(name) => pad.button = name,
        }
        true
    }
}

/// First system: move the pointer as long as keys are held.
pub fn go_on(
    keys: Res<MouseKeys>,
    mut remote: ResMut<RemoteInput>,
    mut hand: ResMut<RemoteHand>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let mut pad = keys.0.lock().unwrap();
    let now = Instant::now();
    if !pad.steps.is_empty() {
        hand.is_drawn = true;
        remote.0.append(&mut pad.steps);
    }
    if pad.held.is_empty() {
        pad.last = None;
        return;
    }
    let dt = pad
        .last
        .map_or(0.0, |last| (now - last).as_secs_f32().min(0.1));
    pad.last = Some(now);
    let way: Vec2 = pad.held.iter().map(|(_, way, _)| *way).sum();
    let since = pad.held.iter().map(|(.., at)| *at).min().unwrap_or(now);
    let held = now.saturating_duration_since(since);
    if held > Duration::from_millis(250) {
        let speed = mouse_speed(held, f64::from(pad.most)) as f32;
        remote
            .0
            .push(RemoteStep::Move(way.normalize_or_zero() * speed * dt));
    }
    redraw.write(RequestRedraw);
}

/// Its owner hears where the pointer is, in the plane of all screens.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct PointerWatcherProps {
    pub disabled: bool,
}

/// So often at most
const TELLS: Duration = Duration::from_millis(25);

/// First system: say where the pointer is, and whether a button is held.
pub fn tell(
    watchers: Query<(&ByoNode, &PointerWatcherProps)>,
    screens: Res<Screens>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    engine: Option<Res<EngineHandle>>,
    mut told: Local<Option<(Vec2, bool, Instant)>>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let (Some(engine), Some(at)) = (engine, screens.mouse) else {
        return;
    };
    let is_held = buttons.is_some_and(|b| b.get_pressed().next().is_some());
    let watching: Vec<&String> = watchers
        .iter()
        .filter(|(_, w)| !w.disabled)
        .filter_map(|(node, _)| node.id.as_ref())
        .collect();
    if watching.is_empty() {
        *told = None;
        return;
    }
    if let Some((place, held, when)) = *told {
        if place == at && held == is_held {
            return;
        }
        if held == is_held && when.elapsed() < TELLS {
            // The last place has to be told, too.
            redraw.write(RequestRedraw);
            return;
        }
    }
    *told = Some((at, is_held, Instant::now()));
    for id in watching {
        let mut props = vec![
            Prop::val("x", format!("{:.1}", at.x)),
            Prop::val("y", format!("{:.1}", at.y)),
        ];
        props.extend(is_held.then(|| Prop::flag("pressed")));
        engine.send(EngineInput::Direct {
            kind: EventKind::Other(byo::ByteStr::from_static("pointed")),
            id: id.clone(),
            props,
        });
    }
}
