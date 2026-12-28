//! A mouse that isn't at this computer: `.point`, `.press`, `.release` and `.scroll` for the
//! `pointer` of the compositor. It is the same one that people here have, so all that they can do
//! with it works. See `INPUT.md`.

use bevy::camera::NormalizedRenderTarget;
use bevy::input::ButtonState;
use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel};
use bevy::input::touch::TouchPhase;
use bevy::picking::pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::window::{CursorMoved, PrimaryWindow, WindowRef};
use byo::Prop;

use super::Screens;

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
    screens: Res<Screens>,
    windows: Query<Entity, With<PrimaryWindow>>,
    (mut inputs, mut moves, mut motion, mut buttons, mut wheel): Writers,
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
    for step in steps {
        let action = match step {
            RemoteStep::Point(..) | RemoteStep::Move(_) => {
                // Only someone who says where on a phone gets there.
                let from = match step {
                    RemoteStep::Move(_) if screens.is_apart() => screens.at(at),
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
                at = new;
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
