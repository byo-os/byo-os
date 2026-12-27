//! Whether this is a phone, and whether a finger does something. See `services/PHONES.md`. How much space there is
//! doesn't depend on it, so few programs need this.

use std::cell::Cell;

use byo::Prop;

use crate::props::get;

// It is the same for everything that a program draws, and that is done by one thread. Each test has its own.
thread_local!(static IS_PHONE: Cell<bool> = const { Cell::new(false) });

/// Whether it is a phone, as far as [`configured`] or [`set`] have heard of it
pub fn is_phone() -> bool {
    IS_PHONE.get()
}

/// Learn it from the `!configure` of a window. Returns whether that is something new.
pub fn configured(props: &[Prop]) -> bool {
    set(get(props, "device") == Some("phone"))
}

/// For programs that know it from the `appearance` object instead. Returns whether that is something new.
pub fn set(is_phone: bool) -> bool {
    IS_PHONE.replace(is_phone) != is_phone
}

/// Whether a finger does this. On a phone, the mouse is one, too, so that one can try things out.
pub fn is_finger(props: &[Prop]) -> bool {
    is_phone() || get(props, "pointer-type") == Some("touch")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::val;

    #[test]
    fn phones_and_fingers() {
        assert!(!is_phone() && !is_finger(&[]));
        assert!(is_finger(&[val("pointer-type", "touch")]));
        assert!(!is_finger(&[val("pointer-type", "pen")]));
        assert!(configured(&[val("device", "phone")]));
        assert!(is_phone() && is_finger(&[]));
        assert!(!configured(&[val("device", "phone")]));
        assert!(configured(&[val("width", "800")]));
        assert!(!is_phone());
    }
}
