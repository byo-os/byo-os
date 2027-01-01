//! Turns what devices say into what someone does in a window: where the pointer is among all screens, what keys mean in the
//! layout, and which are repeated as they are held.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use bevy::input::mouse::MouseMotion;
use bevy::log::warn;
use bevy::prelude::*;
use bevy::window::{
    CursorEntered, CursorGrabMode, CursorLeft, CursorMoved, CursorOptions, PrimaryWindow,
};

use super::layout::{Layout, Lights, Meaning, Names};
use super::{Event, keys};
use crate::engine::{Input, Phase, send, write};
use crate::events::gesture::Gestures;
use crate::screens::{Screens, to_content, way_to_content};

/// How long a key has to be held until it is repeated, and how often that is then
const DELAY: Duration = Duration::from_millis(450);
const AGAIN: Duration = Duration::from_millis(33);

pub struct Hands {
    layout: Option<Layout>,
    lights: Lights,
    /// Those that are down, in the order in which they were pressed
    down: Vec<u16>,
    /// The last one of them, if it is one that is repeated, and when that is
    repeats: Option<(u16, Instant)>,
    /// Where the pointer is on the plane. Nobody sees one before there is a mouse.
    at: Option<Vec2>,
    /// The window that it is in, and where in there, in pixels of the screen
    place: Option<(Entity, Vec2)>,
    /// Someone uses their fingers instead.
    is_hidden: bool,
    fingers: HashMap<u64, Vec2>,
}

impl Hands {
    pub fn new() -> Self {
        let layout = match Layout::new(&Names::of_system()) {
            Ok(layout) => Some(layout),
            Err(e) => {
                warn!("keyboards don't work: {e}");
                None
            }
        };
        Self {
            layout,
            lights: Lights::default(),
            down: Vec::new(),
            repeats: None,
            at: None,
            place: None,
            is_hidden: false,
            fingers: HashMap::new(),
        }
    }

    /// What the keyboards should show
    pub fn lights(&self) -> Lights {
        self.lights
    }

    /// Where the pointer is on the screen of a window, if one sees it
    pub fn pointer(&self) -> Option<(Entity, IVec2)> {
        let (window, at) = self.place.filter(|_| !self.is_hidden)?;
        Some((window, at.floor().as_ivec2()))
    }

    /// Returns which console someone wants to see instead, if so.
    pub fn apply(&mut self, world: &mut World, events: Vec<Event>) -> Option<i32> {
        let mut console = None;
        for event in events {
            match event {
                Event::Key { number, is_down } => {
                    console = self.key(world, number, is_down).or(console);
                }
                Event::Move(by) => self.moved(world, by),
                Event::Place(at) => self.put(world, at),
                Event::Button { name, is_down } => {
                    self.show(world);
                    if let Some((window, _)) = self.place {
                        let input = Input::Button {
                            window: 0,
                            button: name.to_owned(),
                            down: is_down,
                        };
                        write(world, window, input);
                    }
                }
                Event::Wheel(by) => self.scroll(world, by, false, Phase::Move),
                Event::Scroll { by, phase } => self.scroll(world, by, true, phase),
                Event::Touch { finger, phase, at } => self.touch(world, finger, phase, at),
                Event::Pinch(step) => {
                    if let Some(gestures) = world.get_resource::<Gestures>() {
                        gestures.pinch(step);
                    }
                }
            }
        }
        console
    }

    fn key(&mut self, world: &mut World, number: u16, is_down: bool) -> Option<i32> {
        let layout = self.layout.as_mut()?;
        if is_down == self.down.contains(&number) {
            // Two keyboards, or one that was held when we came
            return None;
        }
        if let Some(console) = keys::console(number).filter(|_| is_down && layout.has_ctrl_alt()) {
            return Some(console);
        }
        let meaning = match is_down {
            true => {
                self.down.push(number);
                let repeats = layout.repeats(number);
                if repeats {
                    self.repeats = Some((number, Instant::now() + DELAY));
                }
                layout.press(number)
            }
            false => {
                self.down.retain(|d| *d != number);
                self.repeats.take_if(|(held, _)| *held == number);
                layout.release(number)
            }
        };
        self.lights = layout.lights();
        tell(world, number, meaning, is_down, false);
        None
    }

    /// When a key is repeated next
    pub fn next_repeat(&self) -> Option<Instant> {
        self.repeats.map(|(_, at)| at)
    }

    pub fn repeat(&mut self, world: &mut World, now: Instant) {
        if let (Some((number, at)), Some(layout)) = (&mut self.repeats, &mut self.layout)
            && *at <= now
        {
            // After a break, those that were missed don't come all at once.
            *at = (*at + AGAIN).max(now);
            let meaning = layout.repeat(*number);
            tell(world, *number, meaning, true, true);
        }
    }

    /// Nobody is here any more, e.g. as another console is shown.
    pub fn let_go(&mut self, world: &mut World) {
        self.down.clear();
        self.repeats = None;
        if let Some(layout) = &mut self.layout {
            layout.let_go();
        }
        let fingers: Vec<_> = self.fingers.keys().copied().collect();
        for finger in fingers {
            self.touch(world, finger, Phase::Cancel, None);
        }
        for button in ["left", "right", "middle", "back", "forward"] {
            let is_held = |b: &ButtonInput<MouseButton>| match button {
                "left" => b.pressed(MouseButton::Left),
                "right" => b.pressed(MouseButton::Right),
                "middle" => b.pressed(MouseButton::Middle),
                "back" => b.pressed(MouseButton::Back),
                _ => b.pressed(MouseButton::Forward),
            };
            let buttons = world.get_resource::<ButtonInput<MouseButton>>();
            if let Some((window, _)) = self.place
                && buttons.is_some_and(is_held)
            {
                let input = Input::Button {
                    window: 0,
                    button: button.to_owned(),
                    down: false,
                };
                write(world, window, input);
            }
        }
        focus(world, false);
    }

    fn show(&mut self, world: &mut World) {
        self.is_hidden = false;
        if self.at.is_none() {
            // In the middle of the main screen
            let at = world.resource::<Screens>().main().map(|main| {
                let place = main.place;
                Vec2::new(
                    (place.x + place.width / 2.0) as f32,
                    (place.y + place.height / 2.0) as f32,
                )
            });
            self.at = at;
            if let Some(at) = at {
                self.go(world, at, Vec2::ZERO);
            }
        }
    }

    fn moved(&mut self, world: &mut World, by: Vec2) {
        self.show(world);
        if let Some(at) = self.at {
            self.go(world, at + by, by);
        }
    }

    /// Something that knows where it is, which is always about the main screen
    fn put(&mut self, world: &mut World, at: Vec2) {
        self.show(world);
        let Some(main) = world.resource::<Screens>().main() else {
            return;
        };
        let size = Vec2::new(main.width(), main.height());
        let shown = to_content(at, Vec2::ONE, main.turn);
        let new = Vec2::new(main.place.x as f32, main.place.y as f32) + shown * size;
        let by = new - self.at.unwrap_or(new);
        self.go(world, new, by);
    }

    /// The screens may be others, or somewhere else.
    pub fn settle(&mut self, world: &mut World) {
        let Some(at) = self.at else {
            return;
        };
        let screens = world.resource::<Screens>();
        let now = screens.mouse_onto(at);
        let place = screens.to_window(now).map(|(window, at, _)| (window, at));
        if place != self.place {
            self.go(world, now, Vec2::ZERO);
        }
    }

    /// The pointer goes to this place on the plane, or as close as it can. `by` is how far the mouse was moved for that.
    fn go(&mut self, world: &mut World, to: Vec2, by: Vec2) {
        let screens = world.resource::<Screens>();
        let to = screens.mouse_onto(to);
        let Some((window, at, turn)) = screens.to_window(to) else {
            return;
        };
        // What is turned inside of a screen is turned back later.
        let delta = way_to_content(by, (4 - turn % 4) % 4);
        let old = self.place;
        let grab = old.and_then(|(window, _)| world.get::<CursorOptions>(window));
        let is_locked = grab.is_some_and(|options| options.grab_mode == CursorGrabMode::Locked);
        if !is_locked && old != Some((window, at)) {
            (self.at, self.place) = (Some(to), Some((window, at)));
            if let Some((left, _)) = old.filter(|(old, _)| *old != window) {
                if let Some(mut window) = world.get_mut::<Window>(left) {
                    window.set_physical_cursor_position(None);
                }
                send(world, CursorLeft { window: left });
            }
            if old.is_none_or(|(old, _)| old != window) {
                send(world, CursorEntered { window });
            }
            if let Some(mut shown) = world.get_mut::<Window>(window) {
                shown.set_physical_cursor_position(Some(at.as_dvec2()));
                let scale = shown.scale_factor();
                let moved = CursorMoved {
                    window,
                    position: at / scale,
                    delta: old
                        .filter(|(old, _)| *old == window)
                        .map(|(_, old)| (at - old) / scale),
                };
                send(world, moved);
            }
        }
        if delta != Vec2::ZERO {
            send(world, MouseMotion { delta });
        }
    }

    fn scroll(&mut self, world: &mut World, by: Vec2, is_exact: bool, phase: Phase) {
        self.show(world);
        if let Some((window, _)) = self.place {
            let input = Input::Scroll {
                window: 0,
                // That counts the other way around.
                x: -by.x,
                y: -by.y,
                is_exact,
                phase,
            };
            write(world, window, input);
        }
    }

    fn touch(&mut self, world: &mut World, finger: u64, phase: Phase, at: Option<Vec2>) {
        let Some(window) = main_window(world) else {
            return;
        };
        let Some(size) = world.get::<Window>(window).map(Window::size) else {
            return;
        };
        let at = match at {
            Some(at) => at * size,
            None => match self.fingers.get(&finger) {
                Some(at) => *at,
                None => return,
            },
        };
        match phase {
            Phase::Start | Phase::Move => {
                self.is_hidden = true;
                self.fingers.insert(finger, at);
            }
            Phase::End | Phase::Cancel => {
                self.fingers.remove(&finger);
            }
        }
        let input = Input::Touch {
            window: 0,
            finger,
            phase,
            x: at.x,
            y: at.y,
        };
        write(world, window, input);
    }
}

/// The one that has the focus, as the keyboard is for all screens together
fn main_window(world: &mut World) -> Option<Entity> {
    let mut windows = world.query_filtered::<Entity, With<PrimaryWindow>>();
    windows.iter(world).next()
}

fn tell(world: &mut World, number: u16, meaning: Meaning, down: bool, repeat: bool) {
    if let Some(window) = main_window(world) {
        let input = Input::Key {
            window: 0,
            key: meaning.key,
            code: keys::code(number).to_owned(),
            text: meaning.text,
            down,
            repeat,
        };
        write(world, window, input);
    }
}

/// Whether someone can type into what is shown here
pub fn focus(world: &mut World, is_focused: bool) {
    if let Some(window) = main_window(world) {
        let input = Input::Focus {
            window: 0,
            is_focused,
        };
        write(world, window, input);
    }
}

#[cfg(test)]
mod tests {
    use bevy::input::keyboard::{KeyCode, KeyboardInput};
    use bevy::window::WindowEvent;

    use super::*;

    fn world() -> (World, Entity) {
        let mut world = World::new();
        world.init_resource::<Messages<WindowEvent>>();
        world.init_resource::<Messages<KeyboardInput>>();
        world.init_resource::<Messages<CursorMoved>>();
        world.init_resource::<Messages<CursorEntered>>();
        world.init_resource::<Messages<CursorLeft>>();
        world.init_resource::<Messages<MouseMotion>>();
        let mut window = Window {
            resolution: (800, 600).into(),
            ..default()
        };
        window.resolution.set_scale_factor(2.0);
        let window = world.spawn((window, PrimaryWindow)).id();
        world.insert_resource(Screens::of_window(window, UVec2::new(800, 600), 2.0));
        (world, window)
    }

    fn sent<M: Message + Clone>(world: &mut World) -> Vec<M> {
        world.resource_mut::<Messages<M>>().drain().collect()
    }

    #[test]
    fn the_pointer_stays_on_the_screen() {
        let (mut world, window) = world();
        let mut hands = Hands::new();
        assert_eq!(hands.pointer(), None, "there is no mouse");
        hands.apply(&mut world, vec![Event::Move(Vec2::new(10.0, 0.0))]);
        // It begins in the middle, and has two pixels for a logical one.
        assert_eq!(hands.pointer(), Some((window, IVec2::new(420, 300))));
        let moved = sent::<CursorMoved>(&mut world);
        assert_eq!(moved.last().unwrap().position, Vec2::new(210.0, 150.0));
        sent::<MouseMotion>(&mut world);
        hands.apply(&mut world, vec![Event::Move(Vec2::new(-5000.0, 0.0))]);
        assert_eq!(hands.pointer(), Some((window, IVec2::new(0, 300))));
        // Who pushes against the edge is heard of.
        hands.apply(&mut world, vec![Event::Move(Vec2::new(-7.0, 0.0))]);
        let motion = sent::<MouseMotion>(&mut world);
        assert_eq!(motion.last().unwrap().delta, Vec2::new(-7.0, 0.0));
        hands.apply(&mut world, vec![Event::Place(Vec2::new(0.5, 0.25))]);
        assert_eq!(hands.pointer(), Some((window, IVec2::new(400, 150))));
    }

    #[test]
    fn a_pointer_that_is_locked() {
        let (mut world, window) = world();
        let mut hands = Hands::new();
        hands.apply(&mut world, vec![Event::Move(Vec2::ONE)]);
        let before = hands.pointer();
        let options = CursorOptions {
            grab_mode: CursorGrabMode::Locked,
            ..default()
        };
        world.entity_mut(window).insert(options);
        sent::<MouseMotion>(&mut world);
        sent::<CursorMoved>(&mut world);
        hands.apply(&mut world, vec![Event::Move(Vec2::new(30.0, 0.0))]);
        assert_eq!(hands.pointer(), before);
        assert_eq!(sent::<MouseMotion>(&mut world).len(), 1);
        assert!(sent::<CursorMoved>(&mut world).is_empty());
    }

    #[test]
    fn keys_repeat_and_switch_consoles() {
        let (mut world, _) = world();
        let mut hands = Hands::new();
        if hands.layout.is_none() {
            return;
        }
        let key = |number, is_down| Event::Key { number, is_down };
        assert_eq!(hands.apply(&mut world, vec![key(30, true)]), None);
        // Nobody hears twice of a key on two keyboards.
        hands.apply(&mut world, vec![key(30, true)]);
        let keys = sent::<KeyboardInput>(&mut world);
        assert_eq!(keys.len(), 1);
        assert_eq!((keys[0].key_code, keys[0].repeat), (KeyCode::KeyA, false));
        let next = hands.next_repeat().unwrap();
        hands.repeat(&mut world, next - Duration::from_millis(1));
        assert!(sent::<KeyboardInput>(&mut world).is_empty());
        hands.repeat(&mut world, next);
        assert!(sent::<KeyboardInput>(&mut world)[0].repeat);
        hands.apply(&mut world, vec![key(30, false)]);
        assert_eq!(hands.next_repeat(), None);
        sent::<KeyboardInput>(&mut world);

        let switch = vec![key(29, true), key(56, true), key(60, true)];
        assert_eq!(hands.apply(&mut world, switch), Some(2));
        assert_eq!(sent::<KeyboardInput>(&mut world).len(), 2, "not F2");
        hands.let_go(&mut world);
        hands.apply(&mut world, vec![key(60, true)]);
        assert_eq!(sent::<KeyboardInput>(&mut world)[0].key_code, KeyCode::F2);
    }
}
