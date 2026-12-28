//! Which kinds of screens there are, as some pages are only about phones, and others only about monitors. If a phone is
//! connected to one, all of them are there. Where the window of the settings itself is, `byo_kit::device` knows.

use std::cell::Cell;
use std::collections::BTreeMap;

use byo::{Command, Prop};
use byo_kit::device;

/// What a screen is like. Whether something is one, comes from the compositor.
const SCREEN: &str = "screen";

// Nearly everything that is drawn depends on it, and that is done by one thread. Each test has its own.
thread_local!(static KINDS: Cell<(bool, bool)> = const { Cell::new((false, true)) });

/// Whether one of the screens is that of a phone
pub fn has_phone() -> bool {
    KINDS.get().0
}

/// Whether there is one with a dock, a desktop and so on
pub fn has_desktop() -> bool {
    KINDS.get().1
}

pub fn set(has_phone: bool, has_desktop: bool) {
    KINDS.set((has_phone, has_desktop));
}

/// The screens there are, and whether each is a phone
#[derive(Default)]
pub struct Devices(BTreeMap<String, bool>);

impl Devices {
    pub fn update(&mut self, command: &Command) {
        match command {
            Command::Upsert { kind, id, props } if &**kind == SCREEN => {
                self.0.insert(id.to_string(), device::says_phone(props));
            }
            Command::Patch { kind, id, props } if &**kind == SCREEN => {
                if props.iter().any(|p| p.key() == "device") {
                    self.0.insert(id.to_string(), device::says_phone(props));
                }
            }
            Command::Destroy { kind, id } if &**kind == SCREEN => {
                self.0.remove(&**id);
            }
            _ => {}
        }
    }

    /// `look` is the `appearance`, which knows about the main one. That is enough if there are no others. Then, the
    /// `window` is on it, too.
    pub fn tell(&self, look: &[Prop], window: &str) {
        let is_phone = device::says_phone(look);
        if self.0.len() < 2 {
            set(is_phone, !is_phone);
            device::set(window, is_phone);
            return;
        }
        let has = |wanted: bool| self.0.values().any(|is_phone| *is_phone == wanted);
        set(has(true), has(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::val;

    #[test]
    fn both_kinds() {
        let mut devices = Devices::default();
        let mut learn = |text: &str, look: &[Prop]| {
            for command in parse(text).unwrap() {
                devices.update(&command);
            }
            devices.tell(look, "w");
            (has_phone(), has_desktop())
        };
        let phone = [val("device", "phone")];
        assert_eq!(learn("", &[]), (false, true));
        assert_eq!(
            learn("+screen c:a main device=phone", &phone),
            (true, false)
        );
        assert!(device::is_phone("w"));
        assert_eq!(learn("+screen c:b width=1920", &phone), (true, true));
        // It is where it was until someone says something else.
        assert!(device::is_phone("w"));
        assert_eq!(learn("@screen c:a ~device", &[]), (false, true));
        assert_eq!(learn("@screen c:a width=390", &[]), (false, true));
        assert_eq!(learn("-screen c:b", &phone), (true, false));
    }
}
