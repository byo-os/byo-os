//! Shift, Ctrl and so on: a finger or a mouse can't hold them, so they stay for the next key, or until they are pressed again.
//! Programs hear of them as of those of a real keyboard.

use byo::Prop;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::flag_if;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mod {
    Shift,
    Ctrl,
    Alt,
    Meta,
    /// AltGr, which is only about what other keys type
    Third,
}

pub const ALL: [Mod; 5] = [Mod::Shift, Mod::Ctrl, Mod::Alt, Mod::Meta, Mod::Third];

/// Those that programs hear of, with the names of the keys and flags
const TOLD: [(Mod, &str, &str, &str); 4] = [
    (Mod::Shift, "Shift", "ShiftLeft", "mod-shift"),
    (Mod::Ctrl, "Control", "ControlLeft", "mod-ctrl"),
    (Mod::Alt, "Alt", "AltLeft", "mod-alt"),
    (Mod::Meta, "Meta", "MetaLeft", "mod-meta"),
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Held {
    #[default]
    Off,
    /// For the next key
    Once,
    /// Until it is pressed again
    Locked,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods([Held; 5]);

impl Mods {
    pub fn get(&self, one: Mod) -> Held {
        self.0[one as usize]
    }

    pub fn has(&self, one: Mod) -> bool {
        self.get(one) != Held::Off
    }

    /// What is typed with one of them isn't text.
    pub fn is_command(&self) -> bool {
        self.has(Mod::Ctrl) || self.has(Mod::Alt) || self.has(Mod::Meta)
    }

    /// The flags of an event for a key
    pub fn flags(&self, props: &mut Vec<Prop>) {
        for (one, _, _, name) in TOLD {
            let has_it = props.iter().any(|p| p.key() == name);
            flag_if(props, name, self.has(one) && !has_it);
        }
    }

    /// Hold it for the next key, then for all, and then not any more.
    pub fn turn(&mut self, one: Mod, out: &SharedOut) {
        let held = match self.get(one) {
            Held::Off => Held::Once,
            Held::Once => Held::Locked,
            Held::Locked => Held::Off,
        };
        self.hold(one, held, out);
    }

    pub fn hold(&mut self, one: Mod, held: Held, out: &SharedOut) {
        let old = std::mem::replace(&mut self.0[one as usize], held);
        let kind = match (old, held) {
            (Held::Off, Held::Once | Held::Locked) => "keydown",
            (Held::Once | Held::Locked, Held::Off) => "keyup",
            _ => return,
        };
        // Some shortcuts are about these keys alone.
        if let Some((_, key, code, _)) = TOLD.iter().find(|m| m.0 == one) {
            let mut props = vec![val("key", *key), val("code", *code)];
            self.flags(&mut props);
            out.batch(|em| em.message(kind, crate::service::KEYS, &props));
        }
    }

    /// Another key was pressed, which is all that some were for.
    pub fn release_once(&mut self, out: &SharedOut) {
        for one in ALL {
            if self.get(one) == Held::Once {
                self.hold(one, Held::Off, out);
            }
        }
    }

    pub fn release_all(&mut self, out: &SharedOut) {
        ALL.iter().for_each(|one| self.hold(*one, Held::Off, out));
    }
}
