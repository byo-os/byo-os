//! The W3C's names for keys, from the numbers that Linux has for them and for what they mean.

/// Keys that are next to each other have numbers that are, too.
const ROWS: &[(u16, &str)] = &[
    (
        1,
        "Escape Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal Backspace",
    ),
    (
        15,
        "Tab KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight Enter",
    ),
    (
        29,
        "ControlLeft KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote Backquote",
    ),
    (
        42,
        "ShiftLeft Backslash KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash ShiftRight",
    ),
    (
        55,
        "NumpadMultiply AltLeft Space CapsLock F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 NumLock ScrollLock",
    ),
    (
        71,
        "Numpad7 Numpad8 Numpad9 NumpadSubtract Numpad4 Numpad5 Numpad6 NumpadAdd",
    ),
    (79, "Numpad1 Numpad2 Numpad3 Numpad0 NumpadDecimal"),
    (
        85,
        "Lang5 IntlBackslash F11 F12 IntlRo Lang3 Lang4 Convert KanaMode NonConvert",
    ),
    (
        96,
        "NumpadEnter ControlRight NumpadDivide PrintScreen AltRight",
    ),
    (
        102,
        "Home ArrowUp PageUp ArrowLeft ArrowRight End ArrowDown PageDown Insert Delete",
    ),
    (
        113,
        "AudioVolumeMute AudioVolumeDown AudioVolumeUp Power NumpadEqual",
    ),
    (119, "Pause"),
    (
        121,
        "NumpadComma Lang1 Lang2 IntlYen MetaLeft MetaRight ContextMenu BrowserStop",
    ),
    (133, "Copy"),
    (135, "Paste Find Cut Help"),
    (140, "LaunchApp2"),
    (142, "Sleep WakeUp"),
    (155, "LaunchMail BrowserFavorites"),
    (158, "BrowserBack BrowserForward"),
    (161, "Eject"),
    (
        163,
        "MediaTrackNext MediaPlayPause MediaTrackPrevious MediaStop",
    ),
    (172, "BrowserHome BrowserRefresh"),
    (183, "F13 F14 F15 F16 F17 F18 F19 F20 F21 F22 F23 F24"),
    (217, "BrowserSearch"),
];

/// Which key it is, from its number in the kernel
pub fn code(number: u16) -> &'static str {
    let found = ROWS.iter().rev().find(|(first, _)| *first <= number);
    let name = found.and_then(|(first, names)| names.split(' ').nth(usize::from(number - first)));
    name.unwrap_or("Unidentified")
}

/// The number of F1 to F12, as they switch consoles together with Ctrl and Alt
pub fn console(number: u16) -> Option<i32> {
    match number {
        59..=68 => Some(i32::from(number) - 58),
        87 | 88 => Some(i32::from(number) - 76),
        _ => None,
    }
}

/// What a key means. `symbol` is the number that X11 has for it, and `text` what it writes, if anything.
pub fn key(symbol: u32, text: Option<&str>) -> String {
    let known = match symbol {
        0xff0d | 0xff8d | 0xfe34 => "Enter",
        0xff09 | 0xff89 | 0xfe20 => "Tab",
        0xff08 => "Backspace",
        0xff1b => "Escape",
        0xffff | 0xff9f => "Delete",
        0xff51 | 0xff96 => "ArrowLeft",
        0xff52 | 0xff97 => "ArrowUp",
        0xff53 | 0xff98 => "ArrowRight",
        0xff54 | 0xff99 => "ArrowDown",
        0xff50 | 0xff95 => "Home",
        0xff57 | 0xff9c => "End",
        0xff55 | 0xff9a => "PageUp",
        0xff56 | 0xff9b => "PageDown",
        0xff63 | 0xff9e => "Insert",
        0xff0b | 0xff58 | 0xff9d => "Clear",
        0xffe1 | 0xffe2 => "Shift",
        0xffe3 | 0xffe4 => "Control",
        // The second ones are the same keys while Shift is down.
        0xffe9 | 0xffea | 0xffe7 | 0xffe8 => "Alt",
        0xffeb | 0xffec => "Meta",
        0xffed | 0xffee => "Hyper",
        0xfe03 | 0xff7e => "AltGraph",
        0xffe5 => "CapsLock",
        0xff7f => "NumLock",
        0xff14 => "ScrollLock",
        0xff67 => "ContextMenu",
        0xff61 | 0xff15 => "PrintScreen",
        0xff13 | 0xff6b => "Pause",
        0xff6a => "Help",
        0xff20 => "Compose",
        0xff21 => "KanjiMode",
        0xff22 => "NonConvert",
        0xff23 => "Convert",
        0xff2a => "ZenkakuHankaku",
        0xff31 => "HangulMode",
        0xff34 => "HanjaMode",
        0x1008_ff13 => "AudioVolumeUp",
        0x1008_ff11 => "AudioVolumeDown",
        0x1008_ff12 => "AudioVolumeMute",
        0x1008_ff14 | 0x1008_ff31 => "MediaPlayPause",
        0x1008_ff15 => "MediaStop",
        0x1008_ff17 => "MediaTrackNext",
        0x1008_ff16 => "MediaTrackPrevious",
        0x1008_ff26 => "BrowserBack",
        0x1008_ff27 => "BrowserForward",
        0x1008_ff02 => "BrightnessUp",
        0x1008_ff03 => "BrightnessDown",
        0xfe50..=0xfe93 => "Dead",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    if let number @ 0xffbe..=0xffd5 = symbol {
        return format!("F{}", number - 0xffbd);
    }
    match text.filter(|t| !t.is_empty() && !t.contains(char::is_control)) {
        Some(text) => text.to_owned(),
        None => "Unidentified".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        let all = [
            (1, "Escape"),
            (14, "Backspace"),
            (28, "Enter"),
            (30, "KeyA"),
            (41, "Backquote"),
            (43, "Backslash"),
            (54, "ShiftRight"),
            (57, "Space"),
            (70, "ScrollLock"),
            (83, "NumpadDecimal"),
            (88, "F12"),
            (100, "AltRight"),
            (111, "Delete"),
            (125, "MetaLeft"),
            (127, "ContextMenu"),
            (164, "MediaPlayPause"),
            (194, "F24"),
        ];
        for (number, name) in all {
            assert_eq!(code(number), name);
        }
        for number in [0, 84, 101, 112, 118, 120, 134, 195, 700] {
            assert_eq!(code(number), "Unidentified", "{number}");
        }
    }

    #[test]
    fn meanings() {
        assert_eq!(key(0x61, Some("a")), "a");
        assert_eq!(key(0x20, Some(" ")), " ");
        assert_eq!(key(0xffc2, None), "F5");
        assert_eq!(key(0xff8d, Some("\r")), "Enter");
        assert_eq!(key(0xffb1, Some("1")), "1");
        assert_eq!(key(0xfe51, None), "Dead");
        assert_eq!(key(0x1008_ffff, None), "Unidentified");
        assert_eq!(key(0x61, Some("\u{1}")), "Unidentified");
    }

    #[test]
    fn consoles() {
        let all: Vec<_> = (0..100).filter_map(console).collect();
        assert_eq!(all, (1..=12).collect::<Vec<_>>());
    }
}
