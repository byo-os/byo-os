//! What kind of screen the settings are on. Some pages and rows only do something on a phone, and others only on a desktop,
//! so those for the other kind aren't there. If a phone is connected to a monitor, that depends on where the window is, and
//! it is drawn again when it is handed over.

use std::cell::Cell;
use std::collections::BTreeMap;

use byo::{Command, Prop};
use byo_kit::device;

use crate::WINDOW;

/// What a screen is like. Whether something is one, comes from the compositor.
const SCREEN: &str = "screen";

// Nearly everything that is drawn depends on it, and that is done by one thread. Each test has its own.
thread_local!(static HAS_DESKTOP: Cell<bool> = const { Cell::new(true) });

/// Whether our window is on a phone
pub fn on_phone() -> bool {
    device::is_phone(WINDOW)
}

/// Whether it is on a screen with a dock, a desktop and so on
pub fn on_desktop() -> bool {
    !on_phone()
}

/// Whether there is any such screen, also if we are on the phone next to it. This is for what must not change there.
pub fn has_desktop() -> bool {
    HAS_DESKTOP.get()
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

    /// `look` is the `appearance`, which knows about the main one. That is enough if there are no others. Then, our
    /// window is on it, too.
    pub fn tell(&self, look: &[Prop]) {
        if self.0.len() < 2 {
            let is_phone = device::says_phone(look);
            HAS_DESKTOP.set(!is_phone);
            device::set(WINDOW, is_phone);
            return;
        }
        HAS_DESKTOP.set(self.0.values().any(|is_phone| !is_phone));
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
            devices.tell(look);
            (on_phone(), has_desktop())
        };
        let phone = [val("device", "phone")];
        assert_eq!(learn("", &[]), (false, true));
        assert_eq!(
            learn("+screen c:a main device=phone", &phone),
            (true, false)
        );
        // The window is where it was until someone says something else.
        assert_eq!(learn("+screen c:b width=1920", &phone), (true, true));
        device::configured(WINDOW, &[]);
        assert_eq!(learn("", &phone), (false, true));
        assert_eq!(learn("@screen c:a ~device", &[]), (false, true));
        assert_eq!(learn("@screen c:a width=390", &[]), (false, true));
        assert_eq!(learn("-screen c:b", &phone), (true, false));
    }
}
