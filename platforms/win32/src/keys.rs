//! What the W3C calls keys: `code` for where one is on the keyboard, and `key` for what it does

/// The name of the place of a key. `scan` is what the keyboard says, with 0xE000 for those that were added later.
pub fn code(scan: u16) -> &'static str {
    match scan {
        0x01 => "Escape",
        0x02 => "Digit1",
        0x03 => "Digit2",
        0x04 => "Digit3",
        0x05 => "Digit4",
        0x06 => "Digit5",
        0x07 => "Digit6",
        0x08 => "Digit7",
        0x09 => "Digit8",
        0x0a => "Digit9",
        0x0b => "Digit0",
        0x0c => "Minus",
        0x0d => "Equal",
        0x0e => "Backspace",
        0x0f => "Tab",
        0x10 => "KeyQ",
        0x11 => "KeyW",
        0x12 => "KeyE",
        0x13 => "KeyR",
        0x14 => "KeyT",
        0x15 => "KeyY",
        0x16 => "KeyU",
        0x17 => "KeyI",
        0x18 => "KeyO",
        0x19 => "KeyP",
        0x1a => "BracketLeft",
        0x1b => "BracketRight",
        0x1c => "Enter",
        0x1d => "ControlLeft",
        0x1e => "KeyA",
        0x1f => "KeyS",
        0x20 => "KeyD",
        0x21 => "KeyF",
        0x22 => "KeyG",
        0x23 => "KeyH",
        0x24 => "KeyJ",
        0x25 => "KeyK",
        0x26 => "KeyL",
        0x27 => "Semicolon",
        0x28 => "Quote",
        0x29 => "Backquote",
        0x2a => "ShiftLeft",
        0x2b => "Backslash",
        0x2c => "KeyZ",
        0x2d => "KeyX",
        0x2e => "KeyC",
        0x2f => "KeyV",
        0x30 => "KeyB",
        0x31 => "KeyN",
        0x32 => "KeyM",
        0x33 => "Comma",
        0x34 => "Period",
        0x35 => "Slash",
        0x36 => "ShiftRight",
        0x37 => "NumpadMultiply",
        0x38 => "AltLeft",
        0x39 => "Space",
        0x3a => "CapsLock",
        0x3b => "F1",
        0x3c => "F2",
        0x3d => "F3",
        0x3e => "F4",
        0x3f => "F5",
        0x40 => "F6",
        0x41 => "F7",
        0x42 => "F8",
        0x43 => "F9",
        0x44 => "F10",
        0x45 => "Pause",
        0x46 => "ScrollLock",
        0x47 => "Numpad7",
        0x48 => "Numpad8",
        0x49 => "Numpad9",
        0x4a => "NumpadSubtract",
        0x4b => "Numpad4",
        0x4c => "Numpad5",
        0x4d => "Numpad6",
        0x4e => "NumpadAdd",
        0x4f => "Numpad1",
        0x50 => "Numpad2",
        0x51 => "Numpad3",
        0x52 => "Numpad0",
        0x53 => "NumpadDecimal",
        0x54 | 0xe037 => "PrintScreen",
        0x56 => "IntlBackslash",
        0x57 => "F11",
        0x58 => "F12",
        0x59 => "NumpadEqual",
        0x64 => "F13",
        0x65 => "F14",
        0x66 => "F15",
        0x67 => "F16",
        0x68 => "F17",
        0x69 => "F18",
        0x6a => "F19",
        0x6b => "F20",
        0x6c => "F21",
        0x6d => "F22",
        0x6e => "F23",
        0x70 => "KanaMode",
        0x73 => "IntlRo",
        0x76 => "F24",
        0x79 => "Convert",
        0x7b => "NonConvert",
        0x7d => "IntlYen",
        0x7e => "NumpadComma",
        0xe010 => "MediaTrackPrevious",
        0xe019 => "MediaTrackNext",
        0xe01c => "NumpadEnter",
        0xe01d => "ControlRight",
        0xe020 => "AudioVolumeMute",
        0xe022 => "MediaPlayPause",
        0xe024 => "MediaStop",
        0xe02e => "AudioVolumeDown",
        0xe030 => "AudioVolumeUp",
        0xe035 => "NumpadDivide",
        0xe038 => "AltRight",
        0xe045 => "NumLock",
        0xe046 => "Pause",
        0xe047 => "Home",
        0xe048 => "ArrowUp",
        0xe049 => "PageUp",
        0xe04b => "ArrowLeft",
        0xe04d => "ArrowRight",
        0xe04f => "End",
        0xe050 => "ArrowDown",
        0xe051 => "PageDown",
        0xe052 => "Insert",
        0xe053 => "Delete",
        0xe05b => "MetaLeft",
        0xe05c => "MetaRight",
        0xe05d => "ContextMenu",
        _ => "Unidentified",
    }
}

/// What a key does that writes nothing. `vk` is what Windows calls it.
pub fn named(vk: u16) -> Option<&'static str> {
    Some(match vk {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0c => "Clear",
        0x0d => "Enter",
        0x10 | 0xa0 | 0xa1 => "Shift",
        0x11 | 0xa2 | 0xa3 => "Control",
        0x12 | 0xa4 | 0xa5 => "Alt",
        0x13 => "Pause",
        0x14 => "CapsLock",
        0x1b => "Escape",
        0x1c => "Convert",
        0x1d => "NonConvert",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "ArrowLeft",
        0x26 => "ArrowUp",
        0x27 => "ArrowRight",
        0x28 => "ArrowDown",
        0x2c => "PrintScreen",
        0x2d => "Insert",
        0x2e => "Delete",
        0x2f => "Help",
        0x5b | 0x5c => "Meta",
        0x5d => "ContextMenu",
        0x70..=0x87 => FUNCTIONS[usize::from(vk - 0x70)],
        0x90 => "NumLock",
        0x91 => "ScrollLock",
        0xa6 => "BrowserBack",
        0xa7 => "BrowserForward",
        0xa8 => "BrowserRefresh",
        0xac => "BrowserHome",
        0xad => "AudioVolumeMute",
        0xae => "AudioVolumeDown",
        0xaf => "AudioVolumeUp",
        0xb0 => "MediaTrackNext",
        0xb1 => "MediaTrackPrevious",
        0xb2 => "MediaStop",
        0xb3 => "MediaPlayPause",
        _ => return None,
    })
}

const FUNCTIONS: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

/// Text without what isn't text, such as what Control makes of a letter
pub fn written(text: &str) -> Option<&str> {
    let is_text = !text.is_empty() && !text.chars().any(char::is_control);
    is_text.then_some(text)
}

/// How many characters there are up to a place in UTF-16
pub fn characters(units: &[u16], caret: usize) -> usize {
    let before = &units[..caret.min(units.len())];
    char::decode_utf16(before.iter().copied()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carets() {
        let units: Vec<u16> = "a😀b".encode_utf16().collect();
        assert_eq!(characters(&units, 0), 0);
        assert_eq!(characters(&units, 3), 2);
        assert_eq!(characters(&units, usize::MAX), 3);
    }

    #[test]
    fn names() {
        assert_eq!(code(0x1e), "KeyA");
        assert_eq!(code(0xe01c), "NumpadEnter");
        assert_eq!(code(0x7f), "Unidentified");
        assert_eq!(named(0x70), Some("F1"));
        assert_eq!(named(0x87), Some("F24"));
        assert_eq!(named(0x41), None);
    }

    #[test]
    fn only_text_is_written() {
        assert_eq!(written("é"), Some("é"));
        assert_eq!(written("\u{1}"), None);
        assert_eq!(written(""), None);
    }
}
