//! The W3C's names for keys, from the numbers that Linux has for them and the names that GDK has for what they mean.

/// The same as in `services/wayland/src/keys.rs`, which needs a lot more than this to build
const CODES: &[(&str, u32)] = &[
    ("Escape", 1),
    ("Digit1", 2),
    ("Digit2", 3),
    ("Digit3", 4),
    ("Digit4", 5),
    ("Digit5", 6),
    ("Digit6", 7),
    ("Digit7", 8),
    ("Digit8", 9),
    ("Digit9", 10),
    ("Digit0", 11),
    ("Minus", 12),
    ("Equal", 13),
    ("Backspace", 14),
    ("Tab", 15),
    ("KeyQ", 16),
    ("KeyW", 17),
    ("KeyE", 18),
    ("KeyR", 19),
    ("KeyT", 20),
    ("KeyY", 21),
    ("KeyU", 22),
    ("KeyI", 23),
    ("KeyO", 24),
    ("KeyP", 25),
    ("BracketLeft", 26),
    ("BracketRight", 27),
    ("Enter", 28),
    ("ControlLeft", 29),
    ("KeyA", 30),
    ("KeyS", 31),
    ("KeyD", 32),
    ("KeyF", 33),
    ("KeyG", 34),
    ("KeyH", 35),
    ("KeyJ", 36),
    ("KeyK", 37),
    ("KeyL", 38),
    ("Semicolon", 39),
    ("Quote", 40),
    ("Backquote", 41),
    ("ShiftLeft", 42),
    ("Backslash", 43),
    ("KeyZ", 44),
    ("KeyX", 45),
    ("KeyC", 46),
    ("KeyV", 47),
    ("KeyB", 48),
    ("KeyN", 49),
    ("KeyM", 50),
    ("Comma", 51),
    ("Period", 52),
    ("Slash", 53),
    ("ShiftRight", 54),
    ("NumpadMultiply", 55),
    ("AltLeft", 56),
    ("Space", 57),
    ("CapsLock", 58),
    ("F1", 59),
    ("F2", 60),
    ("F3", 61),
    ("F4", 62),
    ("F5", 63),
    ("F6", 64),
    ("F7", 65),
    ("F8", 66),
    ("F9", 67),
    ("F10", 68),
    ("NumLock", 69),
    ("ScrollLock", 70),
    ("Numpad7", 71),
    ("Numpad8", 72),
    ("Numpad9", 73),
    ("NumpadSubtract", 74),
    ("Numpad4", 75),
    ("Numpad5", 76),
    ("Numpad6", 77),
    ("NumpadAdd", 78),
    ("Numpad1", 79),
    ("Numpad2", 80),
    ("Numpad3", 81),
    ("Numpad0", 82),
    ("NumpadDecimal", 83),
    ("Lang5", 85),
    ("IntlBackslash", 86),
    ("F11", 87),
    ("F12", 88),
    ("IntlRo", 89),
    ("Lang3", 90),
    ("Lang4", 91),
    ("Convert", 92),
    ("KanaMode", 93),
    ("NonConvert", 94),
    ("NumpadEnter", 96),
    ("ControlRight", 97),
    ("NumpadDivide", 98),
    ("PrintScreen", 99),
    ("AltRight", 100),
    ("Home", 102),
    ("ArrowUp", 103),
    ("PageUp", 104),
    ("ArrowLeft", 105),
    ("ArrowRight", 106),
    ("End", 107),
    ("ArrowDown", 108),
    ("PageDown", 109),
    ("Insert", 110),
    ("Delete", 111),
    ("AudioVolumeMute", 113),
    ("AudioVolumeDown", 114),
    ("AudioVolumeUp", 115),
    ("Power", 116),
    ("NumpadEqual", 117),
    ("Pause", 119),
    ("NumpadComma", 121),
    ("Lang1", 122),
    ("Lang2", 123),
    ("IntlYen", 124),
    ("MetaLeft", 125),
    ("MetaRight", 126),
    ("ContextMenu", 127),
    ("BrowserStop", 128),
    ("Copy", 133),
    ("Paste", 135),
    ("Find", 136),
    ("Cut", 137),
    ("Help", 138),
    ("LaunchApp2", 140),
    ("Sleep", 142),
    ("WakeUp", 143),
    ("LaunchMail", 155),
    ("BrowserFavorites", 156),
    ("BrowserBack", 158),
    ("BrowserForward", 159),
    ("Eject", 161),
    ("MediaTrackNext", 163),
    ("MediaPlayPause", 164),
    ("MediaTrackPrevious", 165),
    ("MediaStop", 166),
    ("BrowserHome", 172),
    ("BrowserRefresh", 173),
    ("F13", 183),
    ("F14", 184),
    ("F15", 185),
    ("F16", 186),
    ("F17", 187),
    ("F18", 188),
    ("F19", 189),
    ("F20", 190),
    ("F21", 191),
    ("F22", 192),
    ("F23", 193),
    ("F24", 194),
    ("BrowserSearch", 217),
];

/// Which key it is, from its number as X11 and Wayland count them: 8 more than Linux does
pub fn code(number: u32) -> &'static str {
    let found = CODES.iter().find(|(_, n)| n + 8 == number);
    found.map_or("Unidentified", |(name, _)| name)
}

/// What a key means. `name` is that of GDK, and `letter` what it writes, if anything.
pub fn key(name: &str, letter: Option<char>) -> String {
    let known = match name.strip_prefix("KP_").unwrap_or(name) {
        "Return" | "Enter" | "ISO_Enter" => "Enter",
        "Tab" | "ISO_Left_Tab" => "Tab",
        "BackSpace" => "Backspace",
        "Escape" => "Escape",
        "Delete" => "Delete",
        "Left" => "ArrowLeft",
        "Right" => "ArrowRight",
        "Up" => "ArrowUp",
        "Down" => "ArrowDown",
        "Home" => "Home",
        "End" => "End",
        "Page_Up" | "Prior" => "PageUp",
        "Page_Down" | "Next" => "PageDown",
        "Insert" => "Insert",
        "Begin" | "Clear" => "Clear",
        "Shift_L" | "Shift_R" => "Shift",
        "Control_L" | "Control_R" => "Control",
        // The second ones are the same keys while Shift is down.
        "Alt_L" | "Alt_R" | "Meta_L" | "Meta_R" => "Alt",
        "Super_L" | "Super_R" => "Meta",
        "Hyper_L" | "Hyper_R" => "Hyper",
        "ISO_Level3_Shift" | "Mode_switch" => "AltGraph",
        "Caps_Lock" => "CapsLock",
        "Num_Lock" => "NumLock",
        "Scroll_Lock" => "ScrollLock",
        "Menu" => "ContextMenu",
        "Print" => "PrintScreen",
        "Pause" => "Pause",
        "Help" => "Help",
        "Multi_key" => "Compose",
        "XF86AudioRaiseVolume" => "AudioVolumeUp",
        "XF86AudioLowerVolume" => "AudioVolumeDown",
        "XF86AudioMute" => "AudioVolumeMute",
        "XF86AudioPlay" | "XF86AudioPause" => "MediaPlayPause",
        "XF86AudioStop" => "MediaStop",
        "XF86AudioNext" => "MediaTrackNext",
        "XF86AudioPrev" => "MediaTrackPrevious",
        "XF86Back" => "BrowserBack",
        "XF86Forward" => "BrowserForward",
        dead if dead.starts_with("dead_") => "Dead",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    let number = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok());
    if number.is_some_and(|n| (1..=24).contains(&n)) {
        return name.to_owned();
    }
    match letter.filter(|c| !c.is_control()) {
        Some(letter) => letter.to_string(),
        None => "Unidentified".to_owned(),
    }
}

/// The other way around: the name that GDK has for a key, such as `Page_Up` for `PageUp`
pub fn gdk_name(key: &str) -> &str {
    match key {
        "Enter" => "Return",
        " " | "Space" => "space",
        "Backspace" => "BackSpace",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "PageUp" => "Page_Up",
        "PageDown" => "Page_Down",
        "ContextMenu" => "Menu",
        "PrintScreen" => "Print",
        "!" => "exclam",
        "\"" => "quotedbl",
        "#" => "numbersign",
        "$" => "dollar",
        "%" => "percent",
        "&" => "ampersand",
        "'" => "apostrophe",
        "(" => "parenleft",
        ")" => "parenright",
        "*" => "asterisk",
        "+" => "plus",
        "," => "comma",
        "-" => "minus",
        "." => "period",
        "/" => "slash",
        ":" => "colon",
        ";" => "semicolon",
        "<" => "less",
        "=" => "equal",
        ">" => "greater",
        "?" => "question",
        "@" => "at",
        "[" => "bracketleft",
        "\\" => "backslash",
        "]" => "bracketright",
        "^" => "asciicircum",
        "_" => "underscore",
        "`" => "grave",
        "{" => "braceleft",
        "|" => "bar",
        "}" => "braceright",
        "~" => "asciitilde",
        // Letters, digits and all others have the same.
        key => key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        assert_eq!(code(38), "KeyA");
        assert_eq!(code(9), "Escape");
        assert_eq!(code(3), "Unidentified");
    }

    #[test]
    fn meanings() {
        assert_eq!(key("a", Some('a')), "a");
        assert_eq!(key("F", Some('F')), "F");
        assert_eq!(key("F5", None), "F5");
        assert_eq!(key("space", Some(' ')), " ");
        assert_eq!(key("KP_Enter", Some('\r')), "Enter");
        assert_eq!(key("KP_1", Some('1')), "1");
        assert_eq!(key("Page_Up", None), "PageUp");
        assert_eq!(key("dead_acute", None), "Dead");
        assert_eq!(key("Something", None), "Unidentified");
    }

    #[test]
    fn there_and_back() {
        for name in ["Enter", "Backspace", "ArrowUp", "PageDown", "Delete", "F5"] {
            assert_eq!(key(gdk_name(name), None), name);
        }
        assert_eq!((gdk_name("N"), gdk_name(",")), ("N", "comma"));
    }
}
