//! A mouse that isn't at this computer: `.point`, `.press`, `.release` and `.scroll` for the
//! `pointer` of the compositor. It is the same one that people here have, so all that they can do
//! with it works. See `INPUT.md`.

use bevy::camera::NormalizedRenderTarget;
use bevy::input::ButtonState;
use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel};
use bevy::input::touch::TouchPhase;
use bevy::picking::pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::window::{CursorMoved, PrimaryWindow, RequestRedraw, WindowRef};
use byo::Prop;

use super::guests::{self, GuestInput};
use super::{Screens, magnet};
use crate::style::theme;

#[derive(Clone, Debug, PartialEq)]
pub enum RemoteStep {
    /// To there, in logical pixels, on a screen or the plane
    Point(Vec2, Option<String>),
    /// By that much
    Move(Vec2),
    Press(MouseButton),
    Release(MouseButton),
    /// In logical pixels, to the right and down
    Scroll(Vec2, TouchPhase),
}

/// What comes with the next update
#[derive(Resource, Default)]
pub struct RemoteInput(pub Vec<RemoteStep>);

/// Pointers that glide to what is close, as the stick of a controller was let go, see `magnet`. Each is the `pointer` that a program
/// has made, or `None` for the mouse.
#[derive(Resource, Default)]
pub struct Glides(Vec<(Option<Entity>, Glide)>);

impl Glides {
    pub fn start(&mut self, whose: Option<Entity>) {
        self.stop(whose);
        self.0.push((whose, Glide::Soon(1)));
    }

    /// It is moved by someone again, or pressed.
    pub fn stop(&mut self, whose: Option<Entity>) {
        self.0.retain(|(who, _)| *who != whose);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Glide {
    /// As soon as it is known what is below it, which is after so many frames without movements
    Soon(u8),
    To(Vec2),
}

/// Before [`send`]
pub fn glide(world: &mut World) {
    /// The part of the way that is done in each frame
    const PART: f32 = 0.35;
    if world.resource::<Glides>().0.is_empty() {
        return;
    }
    let all = std::mem::take(&mut world.resource_mut::<Glides>().0);
    for (whose, glide) in all {
        let is_moving = match whose {
            None => !world.resource::<RemoteInput>().0.is_empty(),
            Some(object) => world.resource::<GuestInput>().is_for(object),
        };
        let next = match glide {
            Glide::Soon(_) if is_moving => Some(Glide::Soon(1)),
            Glide::Soon(frames @ 1..) => Some(Glide::Soon(frames - 1)),
            Glide::Soon(0) => whereabouts(world, whose)
                .and_then(|(pointer, at)| magnet::closest(world, &pointer, at))
                .map(Glide::To),
            Glide::To(to) => whereabouts(world, whose).and_then(|(_, at)| {
                let rest = to - at;
                let is_last = rest.length() < 2.0 || theme::current().has_reduced_motion;
                let step = RemoteStep::Move(if is_last { rest } else { rest * PART });
                match whose {
                    None => world.resource_mut::<RemoteInput>().0.push(step),
                    Some(object) => world.resource_mut::<GuestInput>().push(object, step),
                }
                (!is_last).then_some(glide)
            }),
        };
        let mut glides = world.resource_mut::<Glides>();
        glides.0.extend(next.map(|next| (whose, next)));
    }
    world.write_message(RequestRedraw);
}

/// Where the mouse is, or the pointer that a program has made, and what Bevy calls it
pub fn whereabouts(world: &mut World, whose: Option<Entity>) -> Option<(PointerId, Vec2)> {
    match whose {
        None => Some((PointerId::Mouse, world.get_resource::<Screens>()?.mouse?)),
        Some(object) => guests::whereabouts(world, object),
    }
}

/// Whether the mouse was pressed last by someone at another device (`remote`), who can't answer what only people here may
#[derive(Resource, Default)]
pub struct RemoteHand {
    pub is_last: bool,
    /// Whoever moved it last wants it to be seen (`shown`). That of the system stays where it was, so we draw one.
    pub is_drawn: bool,
    /// How many buttons and moves we have told Bevy about ourselves
    told: usize,
    moved: usize,
}

impl RemoteHand {
    /// Whether the pointer was moved with a message in this update
    pub fn has_moved(&self) -> bool {
        self.moved > 0
    }
}

/// Before [`send`]: a button of a real mouse is that of someone here, and if it moves, one sees that of the system.
pub fn notice(
    mut buttons: MessageReader<MouseButtonInput>,
    mut moves: MessageReader<CursorMoved>,
    mut hand: ResMut<RemoteHand>,
) {
    let own = std::mem::take(&mut hand.moved);
    if moves.read().skip(own).count() > 0 && hand.is_drawn {
        hand.is_drawn = false;
    }
    let own = std::mem::take(&mut hand.told);
    if buttons
        .read()
        .skip(own)
        .any(|b| b.state == ButtonState::Pressed)
    {
        hand.is_last = false;
    }
}

/// How far it was moved in this update
#[derive(Resource, Default)]
pub struct RemoteMotion {
    /// As a mouse here would have said it
    pub told: Vec2,
    /// Also where the pointer couldn't go
    pub meant: Vec2,
}

impl RemoteStep {
    /// `None` if it isn't one, or says nothing
    pub fn from_message(kind: &str, props: &[Prop]) -> Option<Self> {
        let value = |name: &str| {
            props.iter().find_map(|p| match p {
                Prop::Value { key, value } if key == name => Some(value.to_string()),
                _ => None,
            })
        };
        let number = |name: &str| {
            let number: Option<f32> = value(name).and_then(|v| v.parse().ok());
            number.filter(|n| n.is_finite()).map(|n| n.clamp(-1e5, 1e5))
        };
        let by = || {
            let (x, y) = (number("dx"), number("dy"));
            (x.is_some() || y.is_some())
                .then(|| Vec2::new(x.unwrap_or_default(), y.unwrap_or_default()))
        };
        let button = || match value("button").as_deref() {
            None | Some("left") => Some(MouseButton::Left),
            Some("right") => Some(MouseButton::Right),
            Some("middle") => Some(MouseButton::Middle),
            Some("back") => Some(MouseButton::Back),
            Some("forward") => Some(MouseButton::Forward),
            _ => None,
        };
        match kind {
            "point" => match (number("x"), number("y")) {
                (Some(x), Some(y)) => Some(Self::Point(Vec2::new(x, y), value("screen"))),
                _ => by().map(Self::Move),
            },
            "press" => button().map(Self::Press),
            "release" => button().map(Self::Release),
            "scroll" => {
                let phase = match value("phase").as_deref() {
                    Some("start") => TouchPhase::Started,
                    Some("end") => TouchPhase::Ended,
                    _ => TouchPhase::Moved,
                };
                // Fingers can be lifted without moving.
                let by = by().or((phase == TouchPhase::Ended).then_some(Vec2::ZERO))?;
                Some(Self::Scroll(by, phase))
            }
            _ => None,
        }
    }
}

/// If there are more steps than that, all of them are done at once.
const MOST_WAITING: usize = 1000;

/// All that Bevy says if a mouse does something
type Writers<'w> = (
    MessageWriter<'w, PointerInput>,
    MessageWriter<'w, CursorMoved>,
    MessageWriter<'w, MouseMotion>,
    MessageWriter<'w, MouseButtonInput>,
    MessageWriter<'w, MouseWheel>,
);

/// First system: do what the mouse of someone else did, as if it were here.
pub fn send(
    mut input: ResMut<RemoteInput>,
    mut remote: ResMut<RemoteMotion>,
    mut hand: ResMut<RemoteHand>,
    screens: Res<Screens>,
    windows: Query<Entity, With<PrimaryWindow>>,
    (mut inputs, mut moves, mut motion, mut buttons, mut wheel): Writers,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    if input.0.is_empty() {
        return;
    }
    let steps = std::mem::take(&mut input.0);
    let window = windows.single().ok();
    let target = match screens.plane() {
        Some(plane) => Some(NormalizedRenderTarget::Image(plane.target())),
        None => WindowRef::Primary
            .normalize(window)
            .map(NormalizedRenderTarget::Window),
    };
    let Some(target) = target else {
        return;
    };
    let window = window.unwrap_or(Entity::PLACEHOLDER);
    let mut at = screens.mouse.unwrap_or_else(|| {
        let is_apart = screens.is_mouse_apart();
        screens.onto(Vec2::ZERO, |s| !(is_apart && s.is_phone()))
    });
    // Bevy looks once in a frame what is below, and releases what was there in the frame before. So what is pressed has
    // to be there until then, and what is released since the last one.
    let (mut has_moved, mut has_pressed) = (false, false);
    let is_behind = steps.len() > MOST_WAITING;
    let mut steps = steps.into_iter();
    while let Some(step) = steps.next() {
        let is_early = match step {
            RemoteStep::Point(..) | RemoteStep::Move(_) => {
                has_moved |= !has_pressed;
                has_pressed
            }
            RemoteStep::Press(_) => {
                has_pressed = true;
                false
            }
            RemoteStep::Release(_) => {
                has_pressed |= !has_moved;
                has_moved
            }
            RemoteStep::Scroll(..) => false,
        };
        if is_early && !is_behind {
            input.0.push(step);
            input.0.extend(steps);
            redraw.write(RequestRedraw);
            break;
        }
        let action = match step {
            RemoteStep::Point(..) | RemoteStep::Move(_) => {
                // Only someone who says where on a phone gets there.
                let from = match step {
                    RemoteStep::Move(_) if screens.is_apart() => screens.at(at),
                    _ => None,
                };
                let meant = match step {
                    RemoteStep::Move(by) => Some(by),
                    _ => None,
                };
                let new = match step {
                    RemoteStep::Point(to, screen) => {
                        let screen = screen.and_then(|id| screens.get(&id));
                        let corner = screen.map(|s| Vec2::new(s.place.x as f32, s.place.y as f32));
                        to + corner.unwrap_or_default()
                    }
                    RemoteStep::Move(by) => at + by,
                    _ => at,
                };
                let new = screens.onto(new, |s| from.is_none_or(|from| s.is_next_to(from)));
                let delta = new - at;
                remote.told += delta;
                remote.meant += meant.unwrap_or(delta);
                at = new;
                hand.moved += 1;
                moves.write(CursorMoved {
                    window,
                    position: at,
                    delta: Some(delta),
                });
                motion.write(MouseMotion { delta });
                PointerAction::Move { delta }
            }
            RemoteStep::Press(button) | RemoteStep::Release(button) => {
                let is_pressed = matches!(step, RemoteStep::Press(_));
                hand.told += 1;
                buttons.write(MouseButtonInput {
                    button,
                    state: match is_pressed {
                        true => ButtonState::Pressed,
                        false => ButtonState::Released,
                    },
                    window,
                });
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Right => PointerButton::Secondary,
                    MouseButton::Middle => PointerButton::Middle,
                    // Bevy's pointers don't have these, see `send_side_buttons`.
                    _ => continue,
                };
                match is_pressed {
                    true => PointerAction::Press(button),
                    false => PointerAction::Release(button),
                }
            }
            RemoteStep::Scroll(by, phase) => {
                // A mouse says it in pixels of the screen, and for the content.
                let by = -by * screens.scale_at(at);
                let unit = MouseScrollUnit::Pixel;
                wheel.write(MouseWheel {
                    unit,
                    x: by.x,
                    y: by.y,
                    window,
                    phase,
                });
                PointerAction::Scroll {
                    unit,
                    x: by.x,
                    y: by.y,
                    phase,
                }
            }
        };
        let location = Location {
            target: target.clone(),
            position: at,
        };
        inputs.write(PointerInput::new(PointerId::Mouse, location, action));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(text: &str) -> Option<RemoteStep> {
        let commands = byo::parser::parse(text).unwrap();
        let byo::Command::Message { kind, props, .. } = &commands[0] else {
            panic!("a message");
        };
        RemoteStep::from_message(kind.as_str(), props)
    }

    #[test]
    fn what_can_be_sent() {
        let at = Vec2::new(3.0, -4.5);
        let screen = Some("v".to_owned());
        assert_eq!(
            step(".point p x=3 y=-4.5 screen=v"),
            Some(RemoteStep::Point(at, screen))
        );
        assert_eq!(step(".point p dx=3 dy=-4.5"), Some(RemoteStep::Move(at)));
        assert_eq!(step(".point p x=3"), None);
        assert_eq!(step(".press p"), Some(RemoteStep::Press(MouseButton::Left)));
        assert_eq!(
            step(".release p button=back"),
            Some(RemoteStep::Release(MouseButton::Back))
        );
        assert_eq!(step(".press p button=ninth"), None);
        assert_eq!(
            step(".scroll p dy=20"),
            Some(RemoteStep::Scroll(Vec2::new(0.0, 20.0), TouchPhase::Moved))
        );
        assert_eq!(
            step(".scroll p phase=end"),
            Some(RemoteStep::Scroll(Vec2::ZERO, TouchPhase::Ended))
        );
        assert_eq!(step(".scroll p"), None);
    }
}
