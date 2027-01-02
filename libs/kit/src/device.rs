//! Whether a window is on a phone, and whether a finger does something. See `services/PHONES.md`. An app can have one
//! window on a phone, and another on a monitor that is connected to it, so all of this is about one window. How much space
//! there is doesn't depend on it, so few programs need this.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use byo::screens::{Colors, Place, Screens};
use byo::{Command, Prop};

use crate::props::{get, number};

// All windows are drawn by one thread. Each test has its own.
thread_local! {
    /// Whether windows are on a phone, by their ID as the app writes it
    static WINDOWS: RefCell<HashMap<String, bool>> = RefCell::default();
    /// What is most likely for those that nobody has said anything about
    static EXPECTED: Cell<bool> = const { Cell::new(false) };
    static SCREENS: RefCell<Screens> = RefCell::default();
}

/// Whether that works like a phone: one window that fills the screen, for fingers. Names that aren't done yet are what
/// comes closest to them, see `services/DEVICES.md`.
pub fn is_small(device: &str) -> bool {
    byo::screens::is_phone(device)
}

/// Whether the props of a `!configure`, `?expand` or `window-info` say that something is on a phone
pub fn says_phone(props: &[Prop]) -> bool {
    get(props, "device").is_some_and(is_small)
}

/// Whether a window is on a phone, as far as [`configured`] has heard of it
pub fn is_phone(window: &str) -> bool {
    let known = WINDOWS.with_borrow(|all| all.get(window).copied());
    known.unwrap_or(EXPECTED.get())
}

/// Learn it from the `!configure` of a window, and also in which direction all is laid out. Returns whether that is something new.
pub fn configured(window: &str, props: &[Prop]) -> bool {
    let is_turned = crate::mirror::configured(props);
    set(window, says_phone(props)) || is_turned
}

/// For those who know it from something else. Returns whether that is something new.
pub fn set(window: &str, is_phone: bool) -> bool {
    let was_phone = self::is_phone(window);
    WINDOWS.with_borrow_mut(|all| all.insert(window.to_owned(), is_phone));
    was_phone != is_phone
}

/// What to expect of windows until their `!configure` comes: the `device` of the `appearance`, which is that of the main
/// screen. Only those who have to know it earlier need it.
pub fn expect(is_phone: bool) {
    EXPECTED.set(is_phone);
}

/// A window is closed. Another one with the same ID can be anywhere.
pub fn forget(window: &str) {
    WINDOWS.with_borrow_mut(|all| all.remove(window));
}

/// Whether a finger does this in a window. On a phone, the mouse is one, too, so that one can try things out.
pub fn is_finger(window: &str, props: &[Prop]) -> bool {
    is_phone(window) || get(props, "pointer-type") == Some("touch")
}

/// Learn which screens there are, for those who have sent `#observe screen` to use [`from_edge`]. Returns whether it was
/// about one.
pub fn learn_screen(command: &Command) -> bool {
    SCREENS.with_borrow_mut(|all| all.apply(command))
}

/// Where the screen is that shows a point of the plane, for what has to fit on it. It needs the same as [`from_edge`].
pub fn screen_at(x: f64, y: f64) -> Option<Place> {
    SCREENS.with_borrow(|all| all.at(x, y).map(|s| s.place))
}

/// How far an event is from the edge of the screen that it was on where one begins to read, and where fingers go back from:
/// the left one, or the right one in Arabic and Hebrew. Its `client-x` is on the plane of all screens, where that of a phone
/// is somewhere else as soon as there is a monitor. `None` as long as that edge isn't known.
pub fn from_edge(props: &[Prop]) -> Option<f64> {
    let x = number(props, "client-x")?;
    let y = number(props, "client-y").unwrap_or(0.0);
    let place = SCREENS.with_borrow(|all| all.at(x, y).map(|s| s.place));
    match crate::mirror::is_rtl(props) {
        true => place.map(|p| p.x + p.width - x),
        false => Some(x - place.map_or(0.0, |p| p.x)),
    }
}

/// How a screen is drawn
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    pub colors: Colors,
    /// Without a GPU, so large things that move are slow
    pub is_software: bool,
    /// Nothing is blurred or mirrored behind glass.
    pub is_flat: bool,
    /// It is e-ink, where each step of something that moves leaves traces.
    pub is_paper: bool,
}

/// How everything is drawn now, for those who have sent `#observe screen` and [`learn_screen`]. Most don't need it, as there are
/// classes such as `few-colors:border`. It is for pictures of one's own, or to leave out an animation.
pub fn drawn() -> Drawn {
    SCREENS.with_borrow(|all| {
        let main = all.iter().find(|s| s.is_main).or_else(|| all.iter().next());
        main.map_or_else(Drawn::default, |screen| Drawn {
            colors: screen.palette(),
            is_software: screen.is_software(),
            is_flat: screen.is_flat(),
            is_paper: screen.is_paper,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::val;
    use byo::parser::parse;

    #[test]
    fn phones_and_fingers() {
        assert!(!is_phone("w") && !is_finger("w", &[]));
        assert!(is_finger("w", &[val("pointer-type", "touch")]));
        assert!(!is_finger("w", &[val("pointer-type", "pen")]));
        assert!(configured("w", &[val("device", "phone")]));
        assert!(is_phone("w") && is_finger("w", &[]));
        assert!(!configured("w", &[val("device", "phone")]));
        assert!(configured("w", &[val("width", "800")]));
        assert!(!is_phone("w"));
    }

    #[test]
    fn edges_are_those_of_a_screen() {
        let at = |x: &'static str| [val("client-x", x), val("client-y", "300")];
        assert_eq!(from_edge(&at("10")), Some(10.0));
        assert_eq!(from_edge(&[]), None);
        let screens = "+screen c:big x=0 y=0 width=1920 height=1080 main
            +screen c:phone x=5000 y=0 width=390 height=844 device=phone";
        for command in parse(screens).unwrap() {
            assert!(learn_screen(&command));
        }
        assert_eq!(from_edge(&at("10")), Some(10.0));
        assert_eq!(from_edge(&at("5012")), Some(12.0));
        let [x, y] = at("5385");
        assert_eq!(from_edge(&[x, y, crate::out::flag("rtl")]), Some(5.0));
    }

    #[test]
    fn colors_change_while_it_runs() {
        assert_eq!(drawn(), Drawn::default());
        let learn = |text: &str| parse(text).unwrap().iter().all(learn_screen);
        assert!(learn("+screen c:a main colors=mono renderer=plain paper"));
        let now = drawn();
        assert!(now.colors.is_mono() && now.is_software && now.is_flat && now.is_paper);
        assert!(learn("+screen c:a main colors=all renderer=gpu"));
        assert_eq!(drawn(), Drawn::default());
    }

    #[test]
    fn each_window_is_somewhere_else() {
        configured("w-1", &[val("device", "phone")]);
        configured("w-2", &[]);
        assert!(is_phone("w-1") && !is_phone("w-2"));
        assert!(!is_finger("w-2", &[]));
        // One of them is handed over.
        assert!(configured("w-1", &[]) && configured("w-2", &[val("device", "phone")]));
        assert!(!is_phone("w-1") && is_phone("w-2"));
        forget("w-2");
        assert!(!is_phone("w-2"));
    }

    #[test]
    fn what_to_expect() {
        expect(true);
        assert!(is_phone("w-1"));
        // It has come up on the monitor.
        assert!(configured("w-1", &[]));
        assert!(!is_phone("w-1") && is_phone("w-2"));
        assert!(!configured("w-2", &[val("device", "phone")]));
        expect(false);
        assert!(is_phone("w-2") && !is_phone("w-3"));
        forget("w-2");
        assert!(!is_phone("w-2"));
    }

    #[test]
    fn others_are_what_comes_closest() {
        for (device, is_like_one) in [("watch", true), ("tablet", false), ("car", false)] {
            assert_eq!(
                says_phone(&[val("device", device)]),
                is_like_one,
                "{device}"
            );
        }
        assert!(!says_phone(&[val("device", "desktop")]));
        assert!(!says_phone(&[]));
    }
}
