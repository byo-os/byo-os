//! `key-filter`: modifiers that stick, and keys that only count if they are held, or not pressed twice by accident. It is only for
//! real keyboards, as what others type is meant as it is.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use byo::FromProps;
use byo_access::keys::{self, Filter, Mod, Sticky, Stuck, Timing};

use super::pointers::MouseKeys;
use crate::events::engine::Modifiers;
use crate::events::seat::code_name;
use crate::style::theme::Made;
use crate::tree::ByoNode;

#[derive(Component, Debug, Default, Clone, PartialEq, FromProps)]
pub struct KeyFilterProps {
    /// Sticky Keys
    pub sticky: bool,
    /// Slow Keys: how long a key has to be held, in milliseconds
    pub slow: Option<f32>,
    /// Bounce Keys: how long the same key does nothing after it was released
    pub bounce: Option<f32>,
    /// How long a key is held before it repeats, or `off`
    pub repeat: Option<String>,
    /// The number pad moves the pointer, so fast at most, in logical pixels per second
    pub mouse_keys: Option<f32>,
    pub disabled: bool,
}

impl KeyFilterProps {
    fn timing(&self) -> Timing {
        // Never so long that someone can’t type any more, and so can’t turn it off.
        let time = |ms: Option<f32>| {
            let ms = ms.filter(|ms| ms.is_finite()).unwrap_or(0.0);
            Duration::from_secs_f32(ms.clamp(0.0, 2_000.0) / 1000.0)
        };
        let repeat = self.repeat.as_deref().unwrap_or_default();
        Timing {
            slow: time(self.slow),
            bounce: time(self.bounce),
            repeat: time(repeat.parse().ok()),
            no_repeat: repeat == "off",
        }
    }
}

/// Modifiers that stick, for the events of pointers. There is only one keyboard here.
static STUCK: AtomicU8 = AtomicU8::new(0);

fn bit(m: Mod) -> u8 {
    match m {
        Mod::Shift => 1,
        Mod::Ctrl => 2,
        Mod::Alt => 4,
        Mod::Meta => 8,
    }
}

pub fn with_stuck(held: Modifiers) -> Modifiers {
    let stuck = STUCK.load(Ordering::Relaxed);
    let has = |m| stuck & bit(m) != 0;
    Modifiers {
        shift: held.shift || has(Mod::Shift),
        ctrl: held.ctrl || has(Mod::Ctrl),
        alt: held.alt || has(Mod::Alt),
        meta: held.meta || has(Mod::Meta),
    }
}

/// A key as others hear of it
pub struct Passed {
    pub input: KeyboardInput,
    /// What sticks for it
    stuck: Vec<Mod>,
    /// Only a modifier that sticks now. It isn't a shortcut by itself.
    pub is_sticking: bool,
}

impl Passed {
    pub fn modifiers(&self, held: Modifiers) -> Modifiers {
        let has = |m| self.stuck.contains(&m);
        Modifiers {
            shift: held.shift || has(Mod::Shift),
            ctrl: held.ctrl || has(Mod::Ctrl),
            alt: held.alt || has(Mod::Alt),
            meta: held.meta || has(Mod::Meta),
        }
    }

    /// The system doesn't know of a Shift that sticks.
    fn shifted(mut self) -> Self {
        if !self.stuck.contains(&Mod::Shift) {
            return self;
        }
        if let Key::Character(text) = &self.input.logical_key {
            let text = keys::with_shift(text);
            self.input.text = self.input.text.as_ref().map(|_| text.as_str().into());
            self.input.logical_key = Key::Character(text.into());
        }
        self
    }
}

/// What belongs to the keyboard of this computer
#[derive(Default)]
pub struct Keyboard {
    props: Option<KeyFilterProps>,
    /// The object that hears of what sticks
    pub id: Option<String>,
    filter: Filter<KeyboardInput>,
    sticky: Sticky,
    /// What stuck for a key that is down, so that it is released with the same
    with: HashMap<KeyCode, Vec<Mod>>,
    told: Vec<(Mod, Stuck)>,
    /// A key with a modifier that was stuck is up again, so shortcuts that wait for that are over.
    pub has_let_go: bool,
}

impl Keyboard {
    pub fn update(&mut self, world: &World) {
        let found = world
            .try_query::<(&ByoNode, &KeyFilterProps, &Made)>()
            .and_then(|mut all| {
                let all = all.iter(world).filter(|(_, p, _)| !p.disabled);
                let last = all.max_by_key(|(.., made)| made.0)?;
                Some((last.0.id.clone(), last.1.clone()))
            });
        let (id, props) = found.unzip();
        self.id = id.flatten();
        if self.props == props {
            return;
        }
        if !props.as_ref().is_some_and(|p| p.sticky) {
            self.sticky.clear();
        }
        let was_slow = self.timing().is_usual();
        self.props = props;
        if was_slow != self.timing().is_usual() {
            self.filter.clear();
            let held = world.get_resource::<ButtonInput<KeyCode>>();
            let now = Instant::now();
            for code in held.into_iter().flat_map(ButtonInput::get_pressed) {
                self.filter.assume(&code_name(code), now);
            }
        }
    }

    fn timing(&self) -> Timing {
        self.props
            .as_ref()
            .map(KeyFilterProps::timing)
            .unwrap_or_default()
    }

    fn is_sticky(&self) -> bool {
        self.props.as_ref().is_some_and(|p| p.sticky)
    }

    /// When a key may have been held long enough
    pub fn next(&self) -> Option<Instant> {
        self.filter.next()
    }

    /// All that others hear of, as keys were pressed or time went by
    pub fn pass(
        &mut self,
        inputs: Vec<KeyboardInput>,
        mouse: Option<&MouseKeys>,
        now: Instant,
    ) -> Vec<Passed> {
        let timing = self.timing();
        let mut all = self.filter.ready(now);
        for input in inputs {
            if let (Some(mouse), Some(most)) =
                (mouse, self.props.as_ref().and_then(|p| p.mouse_keys))
                && mouse.take(&input, most, now)
            {
                continue;
            }
            if timing.is_usual() {
                all.push(input);
                continue;
            }
            let code = code_name(&input.key_code);
            let passed = match input.state {
                ButtonState::Pressed => self.filter.press(&code, input.repeat, input, &timing, now),
                ButtonState::Released => self.filter.release(&code, input, now),
            };
            all.extend(passed);
        }
        let all: Vec<Passed> = all.into_iter().map(|input| self.stick(input)).collect();
        self.share();
        all
    }

    fn stick(&mut self, input: KeyboardInput) -> Passed {
        let code = input.key_code;
        let down = input.state == ButtonState::Pressed;
        let plain = |input| Passed {
            input,
            stuck: Vec::new(),
            is_sticking: false,
        };
        if !self.is_sticky() {
            return plain(input);
        }
        if let Some(m) = Mod::of(&code_name(&code)) {
            if !input.repeat {
                self.sticky.modifier(m, down);
            }
            return Passed {
                is_sticking: true,
                ..plain(input)
            };
        }
        let stuck = match (down, self.with.get(&code)) {
            (true, Some(stuck)) if input.repeat => stuck.clone(),
            (true, _) => {
                let stuck: Vec<Mod> = self.sticky.all().into_iter().map(|(m, _)| m).collect();
                self.sticky.used();
                self.with.insert(code, stuck.clone());
                stuck
            }
            (false, _) => {
                let stuck = self.with.remove(&code).unwrap_or_default();
                self.has_let_go |= !stuck.is_empty() && self.sticky.all().is_empty();
                stuck
            }
        };
        Passed {
            input,
            stuck,
            is_sticking: false,
        }
        .shifted()
    }

    /// Whether anything sticks now
    pub fn sticks(&self) -> bool {
        !self.sticky.all().is_empty()
    }

    /// A button of the mouse was released, which counts like a key.
    pub fn clicked(&mut self) {
        if self.is_sticky() {
            self.sticky.used();
            self.share();
        }
    }

    fn share(&self) {
        let all = self
            .sticky
            .all()
            .iter()
            .fold(0, |all, (m, _)| all | bit(*m));
        STUCK.store(all, Ordering::Relaxed);
    }

    /// What sticks now, if that is new
    pub fn news(&mut self) -> Option<Vec<byo::Prop>> {
        let now = self.sticky.all();
        if now == self.told {
            return None;
        }
        self.told.clone_from(&now);
        let names = |wanted: Stuck| {
            let all = now.iter().filter(|(_, s)| *s == wanted);
            all.map(|(m, _)| m.name()).collect::<Vec<_>>().join(" ")
        };
        Some(vec![
            byo::Prop::val("once", names(Stuck::Once)),
            byo::Prop::val("locked", names(Stuck::Locked)),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, key: &str, down: bool) -> KeyboardInput {
        let is_letter = key.chars().count() == 1;
        KeyboardInput {
            key_code: code,
            logical_key: match key {
                "Shift" => Key::Shift,
                _ => Key::Character(key.into()),
            },
            state: if down {
                ButtonState::Pressed
            } else {
                ButtonState::Released
            },
            text: (down && is_letter).then(|| key.into()),
            repeat: false,
            window: Entity::PLACEHOLDER,
        }
    }

    fn with(props: KeyFilterProps) -> Keyboard {
        Keyboard {
            props: Some(props),
            ..default()
        }
    }

    #[test]
    fn shift_sticks_for_the_next_letter() {
        let mut keyboard = with(KeyFilterProps {
            sticky: true,
            ..default()
        });
        let now = Instant::now();
        let mut press = |all| keyboard.pass(all, None, now);
        let shift = [true, false].map(|down| key(KeyCode::ShiftLeft, "Shift", down));
        assert!(press(shift.to_vec()).iter().all(|p| p.is_sticking));
        let a = press(vec![key(KeyCode::KeyA, "a", true)]);
        assert_eq!(a[0].input.text.as_deref(), Some("A"));
        assert!(a[0].modifiers(Modifiers::default()).shift);
        let next = press(vec![key(KeyCode::KeyB, "b", true)]);
        assert_eq!(next[0].input.text.as_deref(), Some("b"));
        assert!(!next[0].modifiers(Modifiers::default()).shift);
    }

    #[test]
    fn slow_keys_have_to_be_held() {
        let mut keyboard = with(KeyFilterProps {
            slow: Some(200.0),
            ..default()
        });
        let now = Instant::now();
        let after = |ms| now + Duration::from_millis(ms);
        let a = |down| vec![key(KeyCode::KeyA, "a", down)];
        assert!(keyboard.pass(a(true), None, now).is_empty());
        assert!(keyboard.pass(a(false), None, after(100)).is_empty());
        assert!(keyboard.pass(a(true), None, after(300)).is_empty());
        assert!(keyboard.next().is_some());
        assert_eq!(keyboard.pass(Vec::new(), None, after(510)).len(), 1);
        assert_eq!(keyboard.pass(a(false), None, after(600)).len(), 1);
    }
}
