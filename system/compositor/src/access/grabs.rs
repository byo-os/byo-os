//! `key-grab` and `touch-grab`: whoever reads the screen aloud, or has people use it in another way, gets keys and fingers before
//! everyone else. What they don't want goes on as usual.

use bevy::input::keyboard::KeyboardInput;
use bevy::input::touch::{TouchInput, TouchPhase};
use bevy::prelude::*;
use byo::protocol::EventKind;
use byo::{FromProps, Prop};

use crate::events::engine::{EngineHandle, EngineInput, Modifiers};
use crate::screens::Screens;
use crate::tree::ByoNode;

#[derive(Component, Debug, Default, Clone, PartialEq, FromProps)]
pub struct KeyGrabProps {
    /// `CapsLock`, `Insert` or `Ctrl+Alt`, or several with spaces: everything that is pressed with it is for the owner.
    pub modifier: Option<String>,
    /// Keys, by `key` or `code`, that are for the owner by themselves, or with Shift
    pub keys: Option<String>,
    /// The owner also hears of all other keys, which still go where they belong. Not what is typed into a field for passwords.
    pub listen: bool,
    pub disabled: bool,
}

#[derive(Component, Debug, Default, Clone, PartialEq, FromProps)]
pub struct TouchGrabProps {
    pub disabled: bool,
}

/// What of a key a grab has to know
pub struct Pressed<'a> {
    pub key: &'a str,
    pub code: &'a str,
    pub text: Option<&'a str>,
    pub down: bool,
    pub repeat: bool,
    pub modifiers: Modifiers,
    /// It is typed into something that nobody may see.
    pub is_secret: bool,
    /// It is from a keyboard of this computer, whose system has a Caps Lock of its own.
    pub is_own: bool,
}

/// What is held for a grab
#[derive(Debug, Default)]
pub struct Held {
    /// The code of a modifier that only counts for grabs
    modifier: Option<String>,
    /// Keys whose press was grabbed, by code. Their release is, too.
    taken: Vec<String>,
    /// Caps Lock was pressed for a grab so often that the system has it the wrong way around.
    is_turned: bool,
    /// It was pressed without anything else, so it may be meant as it is.
    last_alone: Option<std::time::Instant>,
}

const TWICE: std::time::Duration = std::time::Duration::from_millis(400);

impl Held {
    pub fn is_empty(&self) -> bool {
        self.modifier.is_none() && self.taken.is_empty()
    }

    /// Letters as they are without the Caps Lock that was only pressed for a grab
    pub fn correct(&self, input: &mut KeyboardInput) {
        use bevy::input::keyboard::Key;
        if !self.is_turned {
            return;
        }
        let turn = |text: &str| -> String {
            let one = |c: char| -> String {
                if c.is_uppercase() {
                    c.to_lowercase().collect()
                } else {
                    c.to_uppercase().collect()
                }
            };
            text.chars().map(one).collect()
        };
        if let Key::Character(text) = &input.logical_key
            && text.chars().all(char::is_alphabetic)
        {
            input.logical_key = Key::Character(turn(text).into());
            input.text = input.text.as_ref().map(|t| turn(t).into());
        }
    }

    /// Returns whether nobody else gets a key.
    pub fn take(
        &mut self,
        grabs: &[(String, KeyGrabProps)],
        key: &Pressed,
        engine: Option<&EngineHandle>,
    ) -> bool {
        let tell = |id: &str, kind: EventKind, is_taken: bool| {
            let mut props = Vec::new();
            let is_hidden = key.is_secret && !is_taken;
            let is_letter = key.key.chars().nth(1).is_none();
            if is_hidden && is_letter {
                props.push(Prop::flag("secret"));
            } else {
                props.push(Prop::val("key", key.key));
                props.push(Prop::val("code", key.code));
                props.extend(key.text.map(|t| Prop::val("text", t)));
            }
            let m = key.modifiers;
            for (is_held, name) in [
                (m.shift, "mod-shift"),
                (m.ctrl, "mod-ctrl"),
                (m.alt, "mod-alt"),
                (m.meta, "mod-meta"),
                (key.repeat, "repeat"),
                (is_taken, "taken"),
            ] {
                props.extend(is_held.then(|| Prop::flag(name)));
            }
            if let Some(engine) = engine {
                engine.send(EngineInput::Direct {
                    kind,
                    id: id.to_owned(),
                    props,
                });
            }
        };
        let kind = || {
            if key.down {
                EventKind::KeyDown
            } else {
                EventKind::KeyUp
            }
        };
        let all = || grabs.iter().filter(|(_, g)| !g.disabled);
        let has = |list: &Option<String>, name: &str| {
            list.as_deref()
                .unwrap_or_default()
                .split_whitespace()
                .any(|k| k == name)
        };

        if !key.down {
            if self.modifier.as_deref() == Some(key.code) {
                self.modifier = None;
                return true;
            }
            if let Some(i) = self.taken.iter().position(|c| c == key.code) {
                self.taken.remove(i);
                all().for_each(|(id, _)| tell(id, kind(), true));
                return true;
            }
            all()
                .filter(|(_, g)| g.listen)
                .for_each(|(id, _)| tell(id, kind(), false));
            return false;
        }
        let own = matches!(key.code, "CapsLock" | "Insert");
        if own && all().any(|(_, g)| has(&g.modifier, key.code)) {
            if key.repeat {
                return true;
            }
            let now = std::time::Instant::now();
            let is_twice = self.last_alone.take().is_some_and(|at| now - at < TWICE);
            if key.code == "CapsLock" {
                // Twice turns it on or off for everyone, as the system has done by the second press or the first one.
                if !is_twice && key.is_own {
                    self.is_turned = !self.is_turned;
                }
            } else if is_twice {
                return false;
            }
            self.last_alone = (!is_twice).then_some(now);
            self.modifier = Some(key.code.to_owned());
            return true;
        }
        self.last_alone = None;
        let m = key.modifiers;
        let is_modifier = crate::events::shortcut::is_modifier(key.key);
        let wanted = all().find(|(_, g)| {
            let with_own = self
                .modifier
                .as_deref()
                .is_some_and(|code| has(&g.modifier, code));
            let with_both =
                m.ctrl && m.alt && !m.meta && !is_modifier && has(&g.modifier, "Ctrl+Alt");
            let alone =
                !(m.ctrl || m.alt || m.meta) && (has(&g.keys, key.key) || has(&g.keys, key.code));
            with_own || with_both || alone
        });
        if let Some((id, _)) = wanted {
            tell(id, kind(), true);
            if !key.repeat {
                self.taken.push(key.code.to_owned());
            }
            return true;
        }
        if !key.repeat {
            all()
                .filter(|(_, g)| g.listen)
                .for_each(|(id, _)| tell(id, kind(), false));
        }
        false
    }
}

pub fn key_grabs(world: &World) -> Vec<(String, KeyGrabProps)> {
    let Some(mut all) = world.try_query::<(&ByoNode, &KeyGrabProps)>() else {
        return Vec::new();
    };
    let all = all.iter(world).filter(|(_, g)| !g.disabled);
    all.filter_map(|(node, g)| Some((node.id.clone()?, g.clone())))
        .collect()
}

/// First system: fingers go to whoever has a `touch-grab`, and nobody else knows that they are there.
pub fn take_fingers(
    grabs: Query<(&ByoNode, &TouchGrabProps)>,
    mut touches: ResMut<Messages<TouchInput>>,
    windows: Query<&Window>,
    screens: Res<Screens>,
    engine: Option<Res<EngineHandle>>,
    mut held: Local<Vec<(u64, String)>>,
) {
    let owner = grabs
        .iter()
        .find(|(_, g)| !g.disabled)
        .and_then(|(node, _)| node.id.clone());
    if owner.is_none() && held.is_empty() || touches.is_empty() {
        return;
    }
    let mut rest = Vec::new();
    for touch in touches.drain() {
        // One that was put there before is still that of someone else, until it is lifted.
        let is_ours = held.iter().any(|(id, _)| *id == touch.id);
        let id = match (&owner, touch.phase) {
            (Some(owner), TouchPhase::Started) => {
                held.retain(|(id, _)| *id != touch.id);
                held.push((touch.id, owner.clone()));
                owner.clone()
            }
            _ if is_ours => {
                let at = held
                    .iter()
                    .position(|(id, _)| *id == touch.id)
                    .expect("it is there");
                match touch.phase {
                    TouchPhase::Ended | TouchPhase::Canceled => held.remove(at).1,
                    _ => held[at].1.clone(),
                }
            }
            _ => {
                rest.push(touch);
                continue;
            }
        };
        let Some(engine) = &engine else {
            continue;
        };
        let scale = windows.get(touch.window).map_or(1.0, Window::scale_factor);
        let at = screens
            .touched(touch.window, touch.position * scale)
            .unwrap_or(touch.position);
        let kind = match touch.phase {
            TouchPhase::Started => "start",
            TouchPhase::Moved => "move",
            TouchPhase::Ended => "end",
            TouchPhase::Canceled => "cancel",
        };
        engine.send(EngineInput::Direct {
            kind: EventKind::Other("finger".into()),
            id,
            props: vec![
                Prop::val("type", kind),
                Prop::val("finger", touch.id.to_string()),
                Prop::val("x", format!("{:.1}", at.x)),
                Prop::val("y", format!("{:.1}", at.y)),
            ],
        });
    }
    for touch in rest {
        touches.write(touch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: &'static str, modifiers: Modifiers, down: bool) -> Pressed<'static> {
        Pressed {
            key: code.strip_prefix("Key").unwrap_or(code),
            code,
            text: None,
            down,
            repeat: false,
            modifiers,
            is_secret: false,
            is_own: true,
        }
    }

    #[test]
    fn keys_with_the_modifier() {
        let grab = KeyGrabProps {
            modifier: Some("CapsLock Ctrl+Alt".into()),
            keys: Some("F8".into()),
            ..default()
        };
        let grabs = [("r:g".to_owned(), grab)];
        let none = Modifiers::default();
        let mut held = Held::default();
        let mut take = |code, m, down| held.take(&grabs, &press(code, m, down), None);
        assert!(!take("KeyA", none, true) && !take("KeyA", none, false));
        assert!(take("CapsLock", none, true));
        assert!(take("KeyA", none, true));
        // The modifier can be released first.
        assert!(take("CapsLock", none, false));
        assert!(take("KeyA", none, false));
        assert!(!take("KeyA", none, true));
        let both = Modifiers {
            ctrl: true,
            alt: true,
            ..none
        };
        assert!(take("ArrowRight", both, true));
        assert!(!take("KeyC", Modifiers { ctrl: true, ..none }, true));
        assert!(take("F8", none, true));
        assert!(!take("F8", Modifiers { ctrl: true, ..none }, true));
    }
}
