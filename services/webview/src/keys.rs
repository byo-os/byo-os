//! What someone does with keys and pointers, as the engine wants to know it.

use byo::Prop;
use byo_kit::props::{get, has, number};

use crate::record;
use crate::wire::Value;

/// What the compositor scrolls for one step of a wheel, and how much a page does
const STEP: f64 = 20.0;
const PAGE_STEP: f64 = 120.0;

/// Bits of `Web::UIEvents::KeyModifier`
fn modifiers(props: &[Prop]) -> i32 {
    let all = [
        ("mod-alt", 1),
        ("mod-ctrl", 2),
        ("mod-shift", 4),
        ("mod-meta", 8),
    ];
    all.iter()
        .filter(|(name, _)| has(props, name))
        .map(|(_, bit)| bit)
        .sum()
}

/// The name of a key by the character on it
fn symbol(c: char) -> Option<&'static str> {
    Some(match c {
        ' ' => "Space",
        ')' => "RightParen",
        '!' => "ExclamationPoint",
        '@' => "AtSign",
        '#' => "Hashtag",
        '$' => "Dollar",
        '%' => "Percent",
        '^' => "Circumflex",
        '&' => "Ampersand",
        '*' => "Asterisk",
        '(' => "LeftParen",
        '+' => "Plus",
        '-' => "Minus",
        '/' => "Slash",
        ',' => "Comma",
        '.' => "Period",
        ':' => "Colon",
        '"' => "DoubleQuote",
        '\'' => "Apostrophe",
        ';' => "Semicolon",
        '<' => "LessThan",
        '=' => "Equal",
        '>' => "GreaterThan",
        '?' => "QuestionMark",
        '[' => "LeftBracket",
        ']' => "RightBracket",
        '\\' => "Backslash",
        '_' => "Underscore",
        '{' => "LeftBrace",
        '}' => "RightBrace",
        '|' => "Pipe",
        '~' => "Tilde",
        '`' => "Backtick",
        _ => return None,
    })
}

/// The engine knows the keys of a Mac on a Mac, so those of someone who is used to others have to be written in them:
/// Control is ⌘, except for moving by words, which is Option. `None` if it stays as it is.
pub fn for_a_mac(props: &[Prop]) -> Option<Vec<Prop>> {
    if !has(props, "mod-ctrl") || has(props, "mod-meta") || has(props, "mod-alt") {
        return None;
    }
    let is_by_word = matches!(
        get(props, "key"),
        Some("ArrowLeft" | "ArrowRight" | "Backspace" | "Delete")
    );
    let other = if is_by_word { "mod-alt" } else { "mod-meta" };
    let is_control = |p: &Prop| matches!(p, Prop::Boolean { key } if &**key == "mod-ctrl");
    let kept = props.iter().filter(|p| !is_control(p)).cloned();
    Some(kept.chain([Prop::flag(other)]).collect())
}

/// Which `Web::UIEvents::KeyCode` it is. `code` says at which side, if there are two.
fn name(key: &str, code: &str) -> String {
    let side = if code.ends_with("Right") {
        "Right"
    } else {
        "Left"
    };
    let name = match key {
        "Shift" => format!("{side}Shift"),
        "Control" => format!("{side}Control"),
        "Alt" => format!("{side}Alt"),
        "Meta" | "Super" => format!("{side}Super"),
        "AltGraph" => "AltGr".into(),
        "Enter" => "Return".into(),
        "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" => key[5..].into(),
        "ContextMenu" => "Menu".into(),
        "Pause" => "PauseBreak".into(),
        "Backspace" | "Tab" | "CapsLock" | "Escape" | "PageUp" | "PageDown" | "End" | "Home"
        | "PrintScreen" | "Delete" | "Insert" | "NumLock" | "ScrollLock" => key.into(),
        _ if key.len() > 1
            && key.starts_with('F')
            && key[1..].parse().is_ok_and(|n: u8| (1..=19).contains(&n)) =>
        {
            key.into()
        }
        _ => {
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase().to_string(),
                (Some(c), None) => symbol(c).unwrap_or("Invalid").into(),
                _ => "Invalid".into(),
            }
        }
    };
    format!("Key_{name}")
}

/// What is on the key at that place of an American keyboard
fn physical(code: &str) -> String {
    let key = match code {
        "Minus" => "-",
        "Equal" => "=",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" | "IntlBackslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "Backquote" => "`",
        "Comma" => ",",
        "Period" | "NumpadDecimal" => ".",
        "Slash" | "NumpadDivide" => "/",
        "NumpadAdd" => "+",
        "NumpadSubtract" => "-",
        "NumpadMultiply" => "*",
        "NumpadEnter" => "Enter",
        "Space" => " ",
        _ => ["Key", "Digit", "Numpad"]
            .iter()
            .find_map(|start| code.strip_prefix(start))
            .unwrap_or(code),
    };
    let key = key
        .strip_suffix("Left")
        .or_else(|| key.strip_suffix("Right"))
        .filter(|k| !k.starts_with("Arrow"))
        .unwrap_or(key);
    name(key, code)
}

/// A `Web::KeyEvent`
pub fn key(is_down: bool, props: &[Prop]) -> Value {
    let (key, code) = (
        get(props, "key").unwrap_or_default(),
        get(props, "code").unwrap_or_default(),
    );
    let text = get(props, "text").unwrap_or_default();
    let modifiers = modifiers(props);
    // With Control or Super, it is for something else than text. AltGr is neither.
    let is_text = !text.is_empty() && modifiers & 0b1010 == 0;
    let mut chars = key.chars();
    let char = match (chars.next(), chars.next()) {
        _ if key == "Enter" => Some('\n'),
        _ if key == "Tab" => Some('\t'),
        _ if is_text => text.chars().next(),
        (Some(c), None) => Some(c),
        _ => None,
    };
    record! {
        type: if is_down { "KeyDown" } else { "KeyUp" },
        key: name(key, code),
        modifiers: modifiers + if code.starts_with("Numpad") { 16 } else { 0 },
        code_point: char.map_or(0, u32::from),
        repeat: has(props, "repeat"),
        should_insert_text: is_down && (is_text || matches!(key, "Enter" | "Tab")),
        physical_key: physical(code),
        unmodified_key: name(key, code),
    }
}

/// Where something is, in pixels of the page
fn at(props: &[Prop], names: [&str; 2], ratio: f64) -> Value {
    let [x, y] = names.map(|name| (number(props, name).unwrap_or(0.0) * ratio).round() as i32);
    record! { x: x, y: y }
}

/// The bit of a button, by the number that it has in our events and on the web
fn button(props: &[Prop]) -> u8 {
    match number(props, "button").map(|n| n as i32) {
        Some(0) => 1,
        Some(1) => 4,
        Some(2) => 2,
        Some(3) => 8,
        Some(4) => 16,
        _ => 0,
    }
}

/// A `Web::MouseEvent`. `clicks` is how many there were in a row.
pub fn pointer(kind: &str, props: &[Prop], ratio: f64, clicks: i32) -> Value {
    let held = number(props, "buttons").unwrap_or(0.0) as u8 & 31;
    record! {
        type: kind,
        position: at(props, ["x", "y"], ratio),
        screen_position: at(props, ["client-x", "client-y"], ratio),
        button: button(props),
        buttons: held,
        modifiers: modifiers(props),
        click_count: clicks,
    }
}

/// Fingers that move apart or together, or a wheel with Ctrl or ⌘: a `Web::PinchEvent`. The page can take it, or else the
/// engine makes everything larger around the fingers. There is none for a double tap.
pub fn pinch(props: &[Prop], ratio: f64) -> Option<Value> {
    let phase = get(props, "phase")?;
    if phase == "double-tap" {
        return None;
    }
    let delta = number(props, "delta").filter(|d| d.is_finite() && *d > 0.0);
    Some(record! {
        position: at(props, ["x", "y"], ratio),
        modifiers: modifiers(props),
        scale_delta: delta.unwrap_or(1.0) - 1.0,
        // Only the first one asks the page whether it wants all of them.
        continues_gesture: phase != "start",
    })
}

/// The release of a finger that was pressed, but scrolls now. It is outside of the page, so nothing is clicked.
pub fn cancelled(props: &[Prop]) -> Vec<Prop> {
    let new = [("x", "-10"), ("y", "-10"), ("button", "0")];
    let is_kept = |prop: &&Prop| new.iter().all(|(name, _)| *name != prop.key());
    let mut props: Vec<Prop> = props.iter().filter(is_kept).cloned().collect();
    props.extend(new.map(|(name, value)| Prop::val(name, value)));
    props
}

/// Scrolling, also a `Web::MouseEvent`. With `is_elastic`, one can go a bit further than the ends, for which the engine has to
/// know when the fingers are gone.
pub fn wheel(props: &[Prop], ratio: f64, is_elastic: bool) -> Value {
    let phase = match get(props, "phase").filter(|_| is_elastic) {
        Some("move") => "Ongoing",
        Some("momentum") => "Momentum",
        Some("end") => "Ended",
        _ => "None",
    };
    // We say how far the content moves, and it wants to know how far what is seen of it does.
    let delta = |name| number(props, name).map_or(0.0, |delta| -delta);
    let (mut x, mut y) = (delta("delta-x"), delta("delta-y"));
    let is_step = |v: f64| (v / STEP).fract() == 0.0;
    let is_wheel = is_step(x) && is_step(y) && !has(props, "phase");
    if is_wheel && x == 0.0 && has(props, "mod-shift") {
        (x, y) = (y, x);
    }
    let (size, ticks) = if is_wheel {
        (PAGE_STEP / STEP, 120.0 / STEP)
    } else {
        (1.0, 120.0 / 40.0)
    };
    record! {
        type: "MouseWheel",
        position: at(props, ["x", "y"], ratio),
        screen_position: at(props, ["client-x", "client-y"], ratio),
        modifiers: modifiers(props),
        wheel_delta_x: x * size,
        wheel_delta_y: y * size,
        wheel_tick_120ths_x: x * ticks,
        wheel_tick_120ths_y: y * ticks,
        wheel_delta_precision: if is_wheel { "Discrete" } else { "Precise" },
        scroll_gesture_phase: phase,
    }
}

/// What `cursor` is called here for a `Gfx::StandardCursor`
pub fn cursor(name: &str) -> &'static str {
    match name {
        "Hidden" => "none",
        "Crosshair" => "crosshair",
        "IBeam" => "text",
        "ResizeHorizontal" => "ew-resize",
        "ResizeVertical" => "ns-resize",
        "ResizeDiagonalTLBR" => "nwse-resize",
        "ResizeDiagonalBLTR" => "nesw-resize",
        "ResizeColumn" => "col-resize",
        "ResizeRow" => "row-resize",
        "Hand" => "pointer",
        "Help" => "help",
        "OpenHand" => "grab",
        "Drag" => "grabbing",
        "DragCopy" => "copy",
        "DragLink" => "alias",
        "Move" => "move",
        "Wait" => "wait",
        "Progress" => "progress",
        "Disallowed" => "not-allowed",
        "Eyedropper" => "crosshair",
        "ZoomIn" => "zoom-in",
        "ZoomOut" => "zoom-out",
        _ => "default",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{Kind, Writer};

    fn props(text: &str) -> Vec<Prop> {
        match byo::parser::parse(&format!("!x 0 x {text}"))
            .unwrap()
            .remove(0)
        {
            byo::Command::Event { props, .. } => props,
            _ => panic!("not an event"),
        }
    }

    /// The engine has to know all names.
    fn check(kind: &str, value: &Value) {
        let schema = crate::hub::schema();
        Writer::default()
            .value(&schema, &Kind::Named(kind.into()), value)
            .unwrap();
    }

    #[test]
    fn keys_have_names() {
        let press = |text: &str| {
            let event = key(true, &props(text));
            check("Web::KeyEvent", &event);
            (
                event.get("key").text(),
                event.get("physical_key").text(),
                event.get("should_insert_text").flag(),
            )
        };
        let is = |k: &str, p: &str, t: bool| (format!("Key_{k}"), format!("Key_{p}"), t);
        assert_eq!(press("key=a code=KeyA text=a"), is("A", "A", true));
        assert_eq!(press("key=c code=KeyC mod-ctrl"), is("C", "C", false));
        assert_eq!(press("key=é code=Digit2 text=é"), is("Invalid", "2", true));
        assert_eq!(
            press("key=Enter code=NumpadEnter"),
            is("Return", "Return", true)
        );
        assert_eq!(
            press("key=Shift code=ShiftRight"),
            is("RightShift", "RightShift", false)
        );
        assert_eq!(
            press("key=ArrowLeft code=ArrowLeft"),
            is("Left", "Left", false)
        );
        assert_eq!(
            press("key='?' code=Slash text='?' mod-shift"),
            is("QuestionMark", "Slash", true)
        );
        assert_eq!(press("key=F5 code=F5"), is("F5", "F5", false));
        for code in [
            "Backquote",
            "Minus",
            "BracketRight",
            "Numpad5",
            "NumpadAdd",
            "Space",
            "MetaLeft",
            "AltRight",
            "IntlRo",
            "PageUp",
        ] {
            press(&format!("key=Dead code={code}"));
        }
        for c in " )!@#$%^&*(+-/,.:\"';<=>?[]\\_{}|~`".chars() {
            assert!(!name(&c.to_string(), "").ends_with("Invalid"));
            check("Web::UIEvents::KeyCode", &name(&c.to_string(), "").into());
        }
    }

    #[test]
    fn control_on_a_mac() {
        let bits = |text: &str| for_a_mac(&props(text)).map(|p| modifiers(&p));
        assert_eq!(bits("key=c mod-ctrl mod-shift"), Some(12));
        assert_eq!(bits("key=ArrowLeft mod-ctrl"), Some(1));
        assert_eq!(bits("key=c"), None);
        assert_eq!(bits("key=c mod-meta"), None);
        // This is text on some keyboards.
        assert_eq!(bits("key=q mod-ctrl mod-alt"), None);
    }

    #[test]
    fn pointers_and_wheels() {
        let down = pointer(
            "MouseDown",
            &props("x=10.4 y=20 button=2 buttons=2 client-x=1 client-y=1"),
            2.0,
            1,
        );
        check("Web::MouseEvent", &down);
        assert_eq!(
            (
                down.get("position").get("x").number(),
                down.get("button").number()
            ),
            (21.0, 2.0)
        );
        let step = wheel(&props("delta-y=-20"), 1.0, true);
        check("Web::MouseEvent", &step);
        assert_eq!(
            (
                step.get("wheel_delta_y").number(),
                step.get("wheel_tick_120ths_y").number()
            ),
            (120.0, 120.0)
        );
        assert!(step.get("wheel_delta_precision").text() == "Discrete");
        let side = wheel(&props("delta-y=-20 mod-shift"), 1.0, true);
        assert_eq!(
            (
                side.get("wheel_delta_x").number(),
                side.get("wheel_delta_y").number()
            ),
            (120.0, 0.0)
        );
        let smooth = wheel(&props("delta-y=7.5"), 1.0, true);
        assert_eq!(
            (
                smooth.get("wheel_delta_y").number(),
                smooth.get("wheel_tick_120ths_y").number()
            ),
            (-7.5, -22.5)
        );
    }

    #[test]
    fn fingers() {
        let phase = |text: &str, is_elastic| {
            let event = wheel(&props(text), 1.0, is_elastic);
            check("Web::MouseEvent", &event);
            let precision = event.get("wheel_delta_precision").text();
            assert_eq!(precision == "Discrete", !text.contains("phase"));
            event.get("scroll_gesture_phase").text().to_owned()
        };
        assert_eq!(phase("delta-y=-20 phase=move", true), "Ongoing");
        assert_eq!(phase("delta-y=-3 phase=momentum", true), "Momentum");
        assert_eq!(phase("delta-y=0 phase=end", true), "Ended");
        assert_eq!(phase("delta-y=-20 phase=move", false), "None");
        assert_eq!(phase("delta-y=-20", true), "None");

        let start = pinch(&props("phase=start delta=1 x=10 y=20"), 2.0).unwrap();
        check("Web::PinchEvent", &start);
        assert_eq!(start.get("position").get("y").number(), 40.0);
        assert!(!start.get("continues_gesture").flag());
        let more = pinch(&props("phase=move delta=1.25 x=10 y=20"), 1.0).unwrap();
        assert_eq!(more.get("scale_delta").number(), 0.25);
        assert!(more.get("continues_gesture").flag());
        assert!(pinch(&props("phase=double-tap"), 1.0).is_none());
    }
}
