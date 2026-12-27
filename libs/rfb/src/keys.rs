//! Keys: from the W3C's names, which our events have, to those of X11 and the numbers of old PCs.

/// Which key it is, as QEMU wants to know it: its number in the first set of codes of PC keyboards. Those that begin with
/// `e0` have the highest bit instead.
const NUMBERS: &[(&str, u32)] = &[
    ("Escape", 0x01),
    ("Digit1", 0x02),
    ("Digit2", 0x03),
    ("Digit3", 0x04),
    ("Digit4", 0x05),
    ("Digit5", 0x06),
    ("Digit6", 0x07),
    ("Digit7", 0x08),
    ("Digit8", 0x09),
    ("Digit9", 0x0a),
    ("Digit0", 0x0b),
    ("Minus", 0x0c),
    ("Equal", 0x0d),
    ("Backspace", 0x0e),
    ("Tab", 0x0f),
    ("KeyQ", 0x10),
    ("KeyW", 0x11),
    ("KeyE", 0x12),
    ("KeyR", 0x13),
    ("KeyT", 0x14),
    ("KeyY", 0x15),
    ("KeyU", 0x16),
    ("KeyI", 0x17),
    ("KeyO", 0x18),
    ("KeyP", 0x19),
    ("BracketLeft", 0x1a),
    ("BracketRight", 0x1b),
    ("Enter", 0x1c),
    ("ControlLeft", 0x1d),
    ("KeyA", 0x1e),
    ("KeyS", 0x1f),
    ("KeyD", 0x20),
    ("KeyF", 0x21),
    ("KeyG", 0x22),
    ("KeyH", 0x23),
    ("KeyJ", 0x24),
    ("KeyK", 0x25),
    ("KeyL", 0x26),
    ("Semicolon", 0x27),
    ("Quote", 0x28),
    ("Backquote", 0x29),
    ("ShiftLeft", 0x2a),
    ("Backslash", 0x2b),
    ("KeyZ", 0x2c),
    ("KeyX", 0x2d),
    ("KeyC", 0x2e),
    ("KeyV", 0x2f),
    ("KeyB", 0x30),
    ("KeyN", 0x31),
    ("KeyM", 0x32),
    ("Comma", 0x33),
    ("Period", 0x34),
    ("Slash", 0x35),
    ("ShiftRight", 0x36),
    ("NumpadMultiply", 0x37),
    ("AltLeft", 0x38),
    ("Space", 0x39),
    ("CapsLock", 0x3a),
    ("F1", 0x3b),
    ("F2", 0x3c),
    ("F3", 0x3d),
    ("F4", 0x3e),
    ("F5", 0x3f),
    ("F6", 0x40),
    ("F7", 0x41),
    ("F8", 0x42),
    ("F9", 0x43),
    ("F10", 0x44),
    ("NumLock", 0x45),
    ("ScrollLock", 0x46),
    ("Numpad7", 0x47),
    ("Numpad8", 0x48),
    ("Numpad9", 0x49),
    ("NumpadSubtract", 0x4a),
    ("Numpad4", 0x4b),
    ("Numpad5", 0x4c),
    ("Numpad6", 0x4d),
    ("NumpadAdd", 0x4e),
    ("Numpad1", 0x4f),
    ("Numpad2", 0x50),
    ("Numpad3", 0x51),
    ("Numpad0", 0x52),
    ("NumpadDecimal", 0x53),
    ("Lang5", 0x76),
    ("IntlBackslash", 0x56),
    ("F11", 0x57),
    ("F12", 0x58),
    ("IntlRo", 0x73),
    ("Lang3", 0x78),
    ("Lang4", 0x77),
    ("Convert", 0x79),
    ("KanaMode", 0x70),
    ("NonConvert", 0x7b),
    ("NumpadEnter", 0x9c),
    ("ControlRight", 0x9d),
    ("NumpadDivide", 0xb5),
    ("PrintScreen", 0x54),
    ("AltRight", 0xb8),
    ("Home", 0xc7),
    ("ArrowUp", 0xc8),
    ("PageUp", 0xc9),
    ("ArrowLeft", 0xcb),
    ("ArrowRight", 0xcd),
    ("End", 0xcf),
    ("ArrowDown", 0xd0),
    ("PageDown", 0xd1),
    ("Insert", 0xd2),
    ("Delete", 0xd3),
    ("AudioVolumeMute", 0xa0),
    ("AudioVolumeDown", 0xae),
    ("AudioVolumeUp", 0xb0),
    ("Power", 0xde),
    ("NumpadEqual", 0x59),
    ("Pause", 0xc6),
    ("NumpadComma", 0x7e),
    ("Lang1", 0xf2),
    ("Lang2", 0xf1),
    ("IntlYen", 0x7d),
    ("MetaLeft", 0xdb),
    ("MetaRight", 0xdc),
    ("ContextMenu", 0xdd),
    ("BrowserStop", 0xe8),
    ("Copy", 0xf8),
    ("Paste", 0x65),
    ("Find", 0xc1),
    ("Cut", 0xbc),
    ("Help", 0xf5),
    ("LaunchApp2", 0xa1),
    ("Sleep", 0xdf),
    ("WakeUp", 0xe3),
    ("LaunchMail", 0xec),
    ("BrowserFavorites", 0xe6),
    ("BrowserBack", 0xea),
    ("BrowserForward", 0xe9),
    ("Eject", 0x6c),
    ("MediaTrackNext", 0x99),
    ("MediaPlayPause", 0xa2),
    ("MediaTrackPrevious", 0x90),
    ("MediaStop", 0xa4),
    ("BrowserHome", 0xb2),
    ("BrowserRefresh", 0xe7),
    ("F13", 0x5d),
    ("F14", 0x5e),
    ("F15", 0x5f),
    ("F16", 0x55),
    ("F17", 0x83),
    ("F18", 0xf7),
    ("F19", 0x84),
    ("F20", 0x5a),
    ("F21", 0x74),
    ("F22", 0xf9),
    ("F23", 0x6d),
    ("F24", 0x6f),
    ("BrowserSearch", 0xe5),
];

/// What a key means, by its name, with the number that X11 has for it
const SYMBOLS: &[(&str, u32)] = &[
    ("Backspace", 0xff08),
    ("Tab", 0xff09),
    ("Enter", 0xff0d),
    ("Pause", 0xff13),
    ("ScrollLock", 0xff14),
    ("Escape", 0xff1b),
    ("Convert", 0xff23),
    ("NonConvert", 0xff22),
    ("KanaMode", 0xff27),
    ("ZenkakuHankaku", 0xff2a),
    ("HangulMode", 0xff31),
    ("HanjaMode", 0xff34),
    ("Home", 0xff50),
    ("ArrowLeft", 0xff51),
    ("ArrowUp", 0xff52),
    ("ArrowRight", 0xff53),
    ("ArrowDown", 0xff54),
    ("PageUp", 0xff55),
    ("PageDown", 0xff56),
    ("End", 0xff57),
    ("PrintScreen", 0xff61),
    ("Insert", 0xff63),
    ("ContextMenu", 0xff67),
    ("Help", 0xff6a),
    ("NumLock", 0xff7f),
    ("Shift", 0xffe1),
    ("Control", 0xffe3),
    ("CapsLock", 0xffe5),
    ("Alt", 0xffe9),
    ("AltGraph", 0xfe03),
    ("Meta", 0xffeb),
    ("Super", 0xffeb),
    ("Delete", 0xffff),
    ("AudioVolumeDown", 0x1008_ff11),
    ("AudioVolumeMute", 0x1008_ff12),
    ("AudioVolumeUp", 0x1008_ff13),
    ("MediaPlayPause", 0x1008_ff14),
    ("MediaStop", 0x1008_ff15),
    ("MediaTrackPrevious", 0x1008_ff16),
    ("MediaTrackNext", 0x1008_ff17),
];

/// The number of a key by its `code`, such as `KeyA`
pub fn number(code: &str) -> Option<u32> {
    let found = NUMBERS.iter().find(|(name, _)| *name == code)?;
    Some(found.1)
}

/// The number that X11 has for a character
pub fn symbol_of(c: char) -> u32 {
    match u32::from(c) {
        0x0a | 0x0d => 0xff0d,
        c @ (0x08 | 0x09 | 0x1b) => 0xff00 | c,
        c @ (0x20..=0x7e | 0xa0..=0xff) => c,
        c => 0x0100_0000 | c,
    }
}

/// What a key means, from the props `key` and `code` of an event. It is 0 if nobody knows.
pub fn symbol(key: &str, code: &str) -> u32 {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        // The same characters at the side are other keys.
        let at_side = code.strip_prefix("Numpad");
        return match (at_side, c) {
            (Some(_), '0'..='9' | '*' | '+' | ',' | '-' | '.' | '/') => 0xff80 | u32::from(c),
            (Some(_), '=') => 0xffbd,
            _ => symbol_of(c),
        };
    }
    if key == "Enter" && code == "NumpadEnter" {
        return 0xff8d;
    }
    let number = key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok());
    if let Some(number) = number.filter(|n| (1..=35).contains(n)) {
        return 0xffbd + number;
    }
    let found = SYMBOLS.iter().find(|(name, _)| *name == key);
    let symbol = found.map_or(0, |(_, symbol)| *symbol);
    // Those that there are two of have the right one after the left one.
    let has_two = matches!(key, "Shift" | "Control" | "Alt" | "Meta" | "Super");
    symbol + u32::from(has_two && code.ends_with("Right"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        // The examples of the specification, and its exceptions
        assert_eq!(number("KeyA"), Some(0x1e));
        assert_eq!(number("ArrowRight"), Some(0xcd));
        assert_eq!(number("PrintScreen"), Some(0x54));
        assert_eq!(number("Pause"), Some(0xc6));
        assert_eq!(number("MetaLeft"), Some(0xdb));
        assert_eq!(number("Nothing"), None);
    }

    #[test]
    fn symbols() {
        assert_eq!(symbol("a", "KeyA"), 0x61);
        assert_eq!(symbol("é", "Digit2"), 0xe9);
        assert_eq!(symbol("π", "KeyP"), 0x0100_03c0);
        assert_eq!(symbol("5", "Numpad5"), 0xffb5);
        assert_eq!(symbol("5", "Digit5"), 0x35);
        assert_eq!(symbol("F5", "F5"), 0xffc2);
        assert_eq!(symbol("Shift", "ShiftRight"), 0xffe2);
        assert_eq!(symbol("Meta", "MetaLeft"), 0xffeb);
        assert_eq!(symbol("Enter", "NumpadEnter"), 0xff8d);
        assert_eq!(symbol("Dead", "Quote"), 0);
    }
}
