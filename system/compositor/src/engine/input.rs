//! What people do, as a host hears it from its platform. Bevy gets it as if it came from a window of winit.

use std::collections::BTreeMap;

use bevy::input::ButtonState;
use bevy::input::gestures::PinchGesture;
use bevy::input::keyboard::{
    Key, KeyCode, KeyboardFocusLost, KeyboardInput, NativeKey, NativeKeyCode,
};
use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel};
use bevy::input::touch::{TouchInput, TouchPhase};
use bevy::prelude::*;
use bevy::reflect::FromReflect;
use bevy::reflect::enums::{DynamicEnum, DynamicVariant};
use bevy::window::{
    CursorLeft, CursorMoved, WindowBackendScaleFactorChanged, WindowCloseRequested, WindowEvent,
    WindowFocused, WindowMode, WindowResized,
};
use serde::Deserialize;

use super::NodeId;
use crate::native::Shape;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Start,
    Move,
    End,
    Cancel,
}

/// All places are in logical pixels of the window, from its top left corner. `window` is the number of its node.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Input {
    /// The mouse
    Pointer {
        window: NodeId,
        x: f32,
        y: f32,
    },
    /// `left`, `right`, `middle`, `back` or `forward`
    Button {
        window: NodeId,
        button: String,
        down: bool,
    },
    /// The mouse isn't in the window any more.
    Leave {
        window: NodeId,
    },
    /// Down and to the right are negative, as with a wheel. `is_exact` is for touchpads, whose numbers are pixels.
    /// Otherwise they are lines.
    Scroll {
        window: NodeId,
        x: f32,
        y: f32,
        is_exact: bool,
        /// Whether fingers are on the touchpad. A wheel only has `Move`.
        phase: Phase,
    },
    Touch {
        window: NodeId,
        finger: u64,
        phase: Phase,
        x: f32,
        y: f32,
    },
    /// Two fingers on a touchpad: how much larger what is below them gets, such as 0.1
    Pinch {
        window: NodeId,
        by: f32,
    },
    /// Both names are those of the W3C: `key` is `a` or `Enter`, and `code` is `KeyA`.
    Key {
        window: NodeId,
        key: String,
        code: String,
        /// What the key writes, if anything
        text: Option<String>,
        down: bool,
        repeat: bool,
    },
    Focus {
        window: NodeId,
        is_focused: bool,
    },
    Resize {
        window: NodeId,
        width: f32,
        height: f32,
        /// How many physical pixels there are for a logical one
        scale: f32,
    },
    /// What the platform has done with the window. Whether it is `fullscreen`, `maximized` or `minimized`.
    State {
        window: NodeId,
        #[serde(default)]
        fullscreen: bool,
        #[serde(default)]
        maximized: bool,
        #[serde(default)]
        minimized: bool,
    },
    /// What the platform draws on top of the content, such as the buttons of a window with `decorations=overlay`, a
    /// status bar or a keyboard. Both are as in `SAFE_AREAS.md`: `area` is the top, right, bottom and left, and `corners`
    /// how wide what is in them is, from the top left one clockwise.
    Covered {
        window: NodeId,
        area: [f32; 4],
        corners: [f32; 4],
    },
    /// Someone has pressed the button with the menus of the app. `at` is where it is in the content, which can be above it: how far
    /// from the left and the top, and how wide and high.
    Menu {
        window: NodeId,
        at: [f32; 4],
    },
    /// Someone wants to close the window. It stays until its object is gone.
    Close {
        window: NodeId,
    },
    /// Finished text, from an input method or a keyboard on the screen. Keys with `text` don't need it.
    Text {
        text: String,
    },
    /// Text that an input method hasn't finished, with the caret after so many characters. Empty text takes it away.
    Compose {
        text: String,
        caret: usize,
    },
    /// A widget wants the focus, as someone has pressed it where that gives it the focus.
    TakeFocus {
        node: NodeId,
    },
    /// The system has another font, or another look, so all widgets have to be measured again.
    Restyle,
    /// Whether the system is dark, and the accent color that people have chosen there, such as `#3584e4`. Send it before the first
    /// update, and whenever it changes. It must not be what the app has made of it, see [`Frame::is_dark`](super::Frame).
    Surroundings {
        is_dark: bool,
        #[serde(default)]
        accent: Option<String>,
        /// Colors, fonts and sizes of the system as it is now, by their names in the `[palette]` of a theme, such as `surface` and
        /// `#fafafa`. What isn't there is as in `look.toml` of the platform.
        #[serde(default)]
        palette: BTreeMap<String, String>,
    },
    /// Someone has opened these with the app, such as in a file manager. They can also come before the app has begun. Paths are absolute.
    Open {
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default)]
        urls: Vec<String>,
    },
    /// Someone shares this with the app. Only what is there is in it.
    Share {
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        paths: Vec<String>,
    },
    /// The platform decides where something is, such as what it has put into its own toolbar or split view. Without `at`, our
    /// layout does again.
    Place {
        node: NodeId,
        /// How far it is from the left and top of its parent, in the tree of elements
        at: Option<[f32; 2]>,
        /// How wide and high. Without a number, it is as large as it wants to be, which its `rect` says then.
        #[serde(default)]
        size: [Option<f32>; 2],
    },
    /// The platform has something of its own before this, such as the title in a toolbar, so there are `start` pixels before it. The
    /// rest stays as our layout has it. 0 is as before.
    Room {
        node: NodeId,
        start: f32,
    },
    /// Someone has used a widget. `platforms/WIDGETS.md` has the events and their props.
    Widget {
        node: NodeId,
        event: String,
        props: Vec<(String, String)>,
    },
}

impl Input {
    pub fn window(&self) -> NodeId {
        match self {
            Self::Pointer { window, .. }
            | Self::Button { window, .. }
            | Self::Leave { window }
            | Self::Scroll { window, .. }
            | Self::Touch { window, .. }
            | Self::Pinch { window, .. }
            | Self::Key { window, .. }
            | Self::Focus { window, .. }
            | Self::Resize { window, .. }
            | Self::State { window, .. }
            | Self::Covered { window, .. }
            | Self::Close { window }
            | Self::Menu { window, .. }
            | Self::Place { node: window, .. }
            | Self::Room { node: window, .. }
            | Self::Widget { node: window, .. }
            | Self::TakeFocus { node: window } => *window,
            Self::Text { .. }
            | Self::Compose { .. }
            | Self::Restyle
            | Self::Open { .. }
            | Self::Share { .. }
            | Self::Surroundings { .. } => 0,
        }
    }
}

fn touch_phase(phase: Phase) -> TouchPhase {
    match phase {
        Phase::Start => TouchPhase::Started,
        Phase::Move => TouchPhase::Moved,
        Phase::End => TouchPhase::Ended,
        Phase::Cancel => TouchPhase::Canceled,
    }
}

/// The variant of that name, if there is one without anything in it
fn named<T: FromReflect>(name: &str) -> Option<T> {
    T::from_reflect(&DynamicEnum::new(name.to_owned(), DynamicVariant::Unit))
}

fn code_of(name: &str) -> KeyCode {
    let known = match name {
        "MetaLeft" => Some(KeyCode::SuperLeft),
        "MetaRight" => Some(KeyCode::SuperRight),
        name => named(name),
    };
    known.unwrap_or(KeyCode::Unidentified(NativeKeyCode::Unidentified))
}

fn key_of(name: &str) -> Key {
    let mut chars = name.chars();
    let is_named = chars.next().is_some_and(|c| c.is_ascii_uppercase()) && chars.next().is_some();
    match name {
        " " => Key::Space,
        "Meta" => Key::Super,
        "Dead" => Key::Dead(None),
        "" | "Unidentified" => Key::Unidentified(NativeKey::Unidentified),
        name if is_named => named(name).unwrap_or_else(|| Key::Character(name.into())),
        name => Key::Character(name.into()),
    }
}

/// Each of these is a message of its own, and one among all that happen in windows.
pub(crate) fn send<T: Message + Clone + Into<WindowEvent>>(world: &mut World, event: T) {
    world.write_message::<WindowEvent>(event.clone().into());
    world.write_message(event);
}

pub(crate) fn write(world: &mut World, window: Entity, input: Input) {
    match input {
        Input::Pointer { x, y, .. } => {
            let position = Vec2::new(x, y);
            let old = world
                .get::<Window>(window)
                .and_then(Window::cursor_position);
            if let Some(mut window) = world.get_mut::<Window>(window) {
                window.set_cursor_position(Some(position));
            }
            let delta = old.map(|old| position - old);
            send(
                world,
                CursorMoved {
                    window,
                    position,
                    delta,
                },
            );
            if let Some(delta) = delta {
                send(world, MouseMotion { delta });
            }
        }
        Input::Button { button, down, .. } => {
            let button = match button.as_str() {
                "left" => MouseButton::Left,
                "right" => MouseButton::Right,
                "middle" => MouseButton::Middle,
                "back" => MouseButton::Back,
                "forward" => MouseButton::Forward,
                _ => return,
            };
            let state = state(down);
            send(
                world,
                MouseButtonInput {
                    button,
                    state,
                    window,
                },
            );
        }
        Input::Leave { .. } => {
            if let Some(mut window) = world.get_mut::<Window>(window) {
                window.set_cursor_position(None);
            }
            send(world, CursorLeft { window });
        }
        Input::Scroll {
            x,
            y,
            is_exact,
            phase,
            ..
        } => {
            let unit = match is_exact {
                true => MouseScrollUnit::Pixel,
                false => MouseScrollUnit::Line,
            };
            let phase = touch_phase(phase);
            send(
                world,
                MouseWheel {
                    unit,
                    x,
                    y,
                    window,
                    phase,
                },
            );
        }
        Input::Touch {
            finger,
            phase,
            x,
            y,
            ..
        } => {
            let event = TouchInput {
                phase: touch_phase(phase),
                position: Vec2::new(x, y),
                window,
                force: None,
                id: finger,
            };
            send(world, event);
        }
        Input::Pinch { by, .. } => send(world, PinchGesture(by)),
        Input::Key {
            key,
            code,
            text,
            down,
            repeat,
            ..
        } => {
            let event = KeyboardInput {
                key_code: code_of(&code),
                logical_key: key_of(&key),
                state: state(down),
                text: text.map(Into::into),
                repeat,
                window,
            };
            send(world, event);
        }
        Input::Focus {
            is_focused: focused,
            ..
        } => {
            if let Some(mut window) = world.get_mut::<Window>(window) {
                window.focused = focused;
            }
            if !focused {
                send(world, KeyboardFocusLost);
            }
            send(world, WindowFocused { window, focused });
        }
        Input::Resize {
            width,
            height,
            scale,
            ..
        } => {
            if let Some(mut window) = world.get_mut::<Window>(window) {
                let resolution = &mut window.resolution;
                if resolution.base_scale_factor() != scale {
                    resolution.set_scale_factor(scale);
                }
                let pixels = (Vec2::new(width, height) * scale).round().as_uvec2();
                resolution.set_physical_resolution(pixels.x, pixels.y);
            }
            let scale_factor = f64::from(scale);
            send(
                world,
                WindowBackendScaleFactorChanged {
                    window,
                    scale_factor,
                },
            );
            send(
                world,
                WindowResized {
                    window,
                    width,
                    height,
                },
            );
        }
        Input::State {
            fullscreen,
            maximized,
            minimized,
            ..
        } => {
            if let Some(mut window) = world.get_mut::<Window>(window) {
                window.mode = match fullscreen {
                    true => WindowMode::BorderlessFullscreen(MonitorSelection::Current),
                    false => WindowMode::Windowed,
                };
            }
            if let Some(mut shape) = world.get_mut::<Shape>(window) {
                shape.is_maximized = maximized;
                shape.is_minimized = minimized;
            }
        }
        Input::Covered { area, corners, .. } => {
            if let Some(mut shape) = world.get_mut::<Shape>(window) {
                shape.covered = area;
                shape.corners = corners;
            }
        }
        Input::Close { .. } => send(world, WindowCloseRequested { window }),
        // These aren't about a window, see `Engine::input`.
        Input::Widget { .. }
        | Input::Place { .. }
        | Input::Room { .. }
        | Input::Menu { .. }
        | Input::TakeFocus { .. }
        | Input::Text { .. }
        | Input::Compose { .. }
        | Input::Surroundings { .. }
        | Input::Restyle
        | Input::Open { .. }
        | Input::Share { .. } => {}
    }
}

fn state(down: bool) -> ButtonState {
    match down {
        true => ButtonState::Pressed,
        false => ButtonState::Released,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_keys() {
        assert_eq!(key_of("a"), Key::Character("a".into()));
        assert_eq!(key_of("A"), Key::Character("A".into()));
        assert_eq!(key_of("Enter"), Key::Enter);
        assert_eq!(key_of("ArrowLeft"), Key::ArrowLeft);
        assert_eq!(key_of("Meta"), Key::Super);
        assert_eq!(code_of("KeyA"), KeyCode::KeyA);
        assert_eq!(code_of("MetaLeft"), KeyCode::SuperLeft);
        let unknown = KeyCode::Unidentified(NativeKeyCode::Unidentified);
        assert_eq!(code_of("Nothing"), unknown);
    }
}
