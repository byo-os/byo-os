//! Which keys there are. Only these can be pressed from somewhere else, and each is one byte on the way there: its place in this
//! list. So new ones only ever go to the end.

const CODES: &[&str] = &[
    "Escape",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
    "F13",
    "F14",
    "F15",
    "F16",
    "F17",
    "F18",
    "F19",
    "F20",
    "F21",
    "F22",
    "F23",
    "F24",
    "Backquote",
    "Digit1",
    "Digit2",
    "Digit3",
    "Digit4",
    "Digit5",
    "Digit6",
    "Digit7",
    "Digit8",
    "Digit9",
    "Digit0",
    "Minus",
    "Equal",
    "Backspace",
    "Tab",
    "KeyQ",
    "KeyW",
    "KeyE",
    "KeyR",
    "KeyT",
    "KeyY",
    "KeyU",
    "KeyI",
    "KeyO",
    "KeyP",
    "BracketLeft",
    "BracketRight",
    "Backslash",
    "CapsLock",
    "KeyA",
    "KeyS",
    "KeyD",
    "KeyF",
    "KeyG",
    "KeyH",
    "KeyJ",
    "KeyK",
    "KeyL",
    "Semicolon",
    "Quote",
    "Enter",
    "ShiftLeft",
    "IntlBackslash",
    "KeyZ",
    "KeyX",
    "KeyC",
    "KeyV",
    "KeyB",
    "KeyN",
    "KeyM",
    "Comma",
    "Period",
    "Slash",
    "ShiftRight",
    "ControlLeft",
    "AltLeft",
    "MetaLeft",
    "Space",
    "MetaRight",
    "AltRight",
    "ControlRight",
    "ContextMenu",
    "Fn",
    "Insert",
    "Delete",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ArrowUp",
    "ArrowLeft",
    "ArrowDown",
    "ArrowRight",
    "PrintScreen",
    "ScrollLock",
    "Pause",
    "NumLock",
    "Numpad0",
    "Numpad1",
    "Numpad2",
    "Numpad3",
    "Numpad4",
    "Numpad5",
    "Numpad6",
    "Numpad7",
    "Numpad8",
    "Numpad9",
    "NumpadAdd",
    "NumpadSubtract",
    "NumpadMultiply",
    "NumpadDivide",
    "NumpadDecimal",
    "NumpadEnter",
    "NumpadEqual",
    "NumpadComma",
    "IntlRo",
    "IntlYen",
    "KanaMode",
    "Lang1",
    "Lang2",
    "Convert",
    "NonConvert",
    "AudioVolumeUp",
    "AudioVolumeDown",
    "AudioVolumeMute",
    "MediaPlayPause",
    "MediaTrackNext",
    "MediaTrackPrevious",
    "MediaStop",
    "BrightnessUp",
    "BrightnessDown",
    "BrowserBack",
    "BrowserForward",
    "BrowserRefresh",
    "BrowserHome",
    "BrowserSearch",
];

/// Its number, from 1
pub fn number(code: &str) -> Option<u8> {
    let at = CODES.iter().position(|c| *c == code)?;
    u8::try_from(at + 1).ok()
}

pub fn name(number: u8) -> Option<&'static str> {
    CODES.get(usize::from(number).checked_sub(1)?).copied()
}

/// Whether it does nothing by itself, so holding it doesn't press it again
pub fn is_modifier(code: &str) -> bool {
    let is_sided = ["Shift", "Control", "Alt", "Meta"].iter().any(|m| {
        code.strip_prefix(m)
            .is_some_and(|s| matches!(s, "Left" | "Right"))
    });
    is_sided || matches!(code, "CapsLock" | "NumLock" | "ScrollLock" | "Fn")
}

/// Whether that can be what a key means: a letter or two, or a name such as `ArrowLeft`
pub fn is_key(key: &str) -> bool {
    let is_name = key.bytes().all(|b| b.is_ascii_alphanumeric());
    let is_short = key.chars().count() <= 4 && !key.contains(char::is_control);
    !key.is_empty() && key.len() <= 32 && (is_name || is_short)
}

/// ⌘ on one computer is what Ctrl is on the other, if only one of them has keys as on a Mac.
pub fn swapped(code: &'static str) -> &'static str {
    match code {
        "ControlLeft" => "MetaLeft",
        "ControlRight" => "MetaRight",
        "MetaLeft" => "ControlLeft",
        "MetaRight" => "ControlRight",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_names() {
        for (i, code) in CODES.iter().enumerate() {
            let number = number(code).unwrap();
            assert_eq!(usize::from(number), i + 1, "{code} is there twice");
            assert_eq!(name(number), Some(*code));
        }
        assert_eq!((name(0), name(255), number("KeyÄ")), (None, None, None));
        // Others count on these.
        assert_eq!((name(1), name(55)), (Some("Escape"), Some("KeyA")));
    }

    #[test]
    fn what_keys_mean() {
        for good in ["a", "ß", "€", "ArrowLeft", "Dead", " ", "न्"] {
            assert!(is_key(good), "{good}");
        }
        for bad in ["", "\x1b", "a b c d e", "\u{9b}x"] {
            assert!(!is_key(bad), "{bad:?}");
        }
        assert!(is_modifier("AltRight") && is_modifier("CapsLock"));
        assert!(!is_modifier("KeyA") && !is_modifier("AltGraph"));
    }
}
