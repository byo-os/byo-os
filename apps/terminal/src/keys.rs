//! What programs in a terminal get for keys, the mouse and what is pasted.

use std::path::PathBuf;

use byo::Prop;
use byo_kit::props::{get, has};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
}

impl Mods {
    pub fn from_props(props: &[Prop]) -> Self {
        Self {
            shift: has(props, "mod-shift"),
            alt: has(props, "mod-alt"),
            ctrl: has(props, "mod-ctrl"),
            meta: has(props, "mod-meta"),
        }
    }

    /// As in what xterm sends: 1 for none
    fn number(self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl)
    }
}

/// Which parts of the mouse a program wants to know about
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd)]
pub enum Mouse {
    #[default]
    None,
    Click,
    Drag,
    Motion,
}

/// How a program wants it, from the `!mode` event
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modes {
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    pub sgr_mouse: bool,
    pub focus_events: bool,
    /// Turning the wheel is like pressing arrows.
    pub wheel_is_arrows: bool,
    /// Keys that would be the same as others are written in another way.
    pub disambiguate: bool,
    pub mouse: Mouse,
}

impl Modes {
    pub fn from_props(props: &[Prop]) -> Self {
        Self {
            app_cursor: has(props, "app-cursor"),
            bracketed_paste: has(props, "bracketed-paste"),
            sgr_mouse: has(props, "sgr-mouse"),
            focus_events: has(props, "focus-events"),
            wheel_is_arrows: has(props, "alternate-screen") && has(props, "alternate-scroll"),
            disambiguate: has(props, "disambiguate"),
            mouse: match get(props, "mouse") {
                Some("click") => Mouse::Click,
                Some("drag") => Mouse::Drag,
                Some("motion") => Mouse::Motion,
                _ => Mouse::None,
            },
        }
    }
}

/// The code of a character that is held together with Ctrl
fn control(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 & 0x1f,
        ' ' | '@' | '2' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '/' | '-' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

/// `None` for keys that insert text, or that programs don't know.
pub fn encode(key: &str, mods: Mods, modes: Modes) -> Option<Vec<u8>> {
    if mods.meta {
        return None;
    }
    let number = mods.number();
    let has_mods = number > 1;
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if !mods.ctrl && !mods.alt {
            return None;
        }
        if modes.disambiguate {
            let c = c.to_lowercase().next().unwrap_or(c);
            return Some(format!("\x1b[{};{number}u", c as u32).into_bytes());
        }
        let mut data = Vec::new();
        if mods.alt {
            data.push(0x1b);
        }
        match mods.ctrl {
            true => data.push(control(c)?),
            false => data.extend(c.to_string().bytes()),
        }
        return Some(data);
    }
    // Those that are older than all of this
    let plain = |code: u8, normal: &[u8]| {
        if modes.disambiguate && (has_mods || code == 27) {
            let mods = if has_mods {
                format!(";{number}")
            } else {
                String::new()
            };
            return Some(format!("\x1b[{code}{mods}u").into_bytes());
        }
        let alt: &[u8] = if mods.alt { b"\x1b" } else { b"" };
        Some([alt, normal].concat())
    };
    match key {
        "Enter" => return plain(13, b"\r"),
        "Escape" => return plain(27, b"\x1b"),
        "Backspace" => return plain(127, if mods.ctrl { b"\x08" } else { b"\x7f" }),
        "Tab" if mods.shift && !modes.disambiguate => return Some(b"\x1b[Z".to_vec()),
        "Tab" => return plain(9, b"\t"),
        _ => {}
    }
    let letter = match key {
        "ArrowUp" => 'A',
        "ArrowDown" => 'B',
        "ArrowRight" => 'C',
        "ArrowLeft" => 'D',
        "Home" => 'H',
        "End" => 'F',
        "F1" => 'P',
        "F2" => 'Q',
        "F3" => 'R',
        "F4" => 'S',
        _ => {
            let code = match key {
                "Insert" => 2,
                "Delete" => 3,
                "PageUp" => 5,
                "PageDown" => 6,
                "F5" => 15,
                "F6" => 17,
                "F7" => 18,
                "F8" => 19,
                "F9" => 20,
                "F10" => 21,
                "F11" => 23,
                "F12" => 24,
                _ => return None,
            };
            let text = match has_mods {
                true => format!("\x1b[{code};{number}~"),
                false => format!("\x1b[{code}~"),
            };
            return Some(text.into_bytes());
        }
    };
    let text = match has_mods {
        true => format!("\x1b[1;{number}{letter}"),
        false if modes.app_cursor || key.starts_with('F') => format!("\x1bO{letter}"),
        false => format!("\x1b[{letter}"),
    };
    Some(text.into_bytes())
}

/// Files as words for a shell, so that nothing in their names means anything to it
pub fn as_words(paths: &[PathBuf]) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "/._-+:@%,".contains(c);
    let word = |path: &PathBuf| {
        let path = path.to_string_lossy();
        if path.chars().any(char::is_control) {
            // Bash and others know these, and only there.
            let one = |c: char| match c {
                '\\' | '\'' => format!("\\{c}"),
                c if c.is_control() => {
                    let bytes = c.to_string().into_bytes();
                    bytes.iter().map(|b| format!("\\x{b:02x}")).collect()
                }
                c => c.to_string(),
            };
            return format!("$'{}'", path.chars().map(one).collect::<String>());
        }
        match path.chars().all(is_plain) {
            true => path.into_owned(),
            false => format!("'{}'", path.replace('\'', r"'\''")),
        }
    };
    paths.iter().map(word).collect::<Vec<_>>().join(" ")
}

/// What is pasted is only text. Otherwise, a web page could have a key in it that ends the
/// pasting, and a command after that.
pub fn paste(text: &str, modes: Modes) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    let text: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\r' | '\t'))
        .collect();
    match modes.bracketed_paste {
        true => format!("\x1b[200~{text}\x1b[201~").into_bytes(),
        false => text.into_bytes(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Down,
    Up,
    Move,
}

/// `button` is 0 to 2, 3 for none, or 64 and more for the wheel. Cells count from 0.
pub fn mouse(
    press: Press,
    button: u8,
    (column, row): (u16, u16),
    mods: Mods,
    modes: Modes,
) -> Option<Vec<u8>> {
    let least = match press {
        Press::Move if button == 3 => Mouse::Motion,
        Press::Move => Mouse::Drag,
        _ => Mouse::Click,
    };
    if modes.mouse < least {
        return None;
    }
    let mods = 8 * u8::from(mods.alt) + 16 * u8::from(mods.ctrl);
    let code = button + mods + if press == Press::Move { 32 } else { 0 };
    let (column, row) = (column + 1, row + 1);
    if modes.sgr_mouse {
        let end = if press == Press::Up { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{column};{row}{end}").into_bytes());
    }
    // The old way, which doesn't know which button was released, or more than 223 cells
    let code = if press == Press::Up { 3 + mods } else { code };
    let cell = |n: u16| u8::try_from(n + 32).ok();
    Some(vec![0x1b, b'[', b'M', code + 32, cell(column)?, cell(row)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(keys: &str, modes: Modes) -> String {
        let mods = Mods {
            shift: keys.contains("S-"),
            alt: keys.contains("A-"),
            ctrl: keys.contains("C-"),
            meta: keys.contains("M-"),
        };
        let key = keys.rsplit_once('-').map_or(keys, |k| k.1);
        let data = encode(key, mods, modes);
        data.map_or("none".into(), |d| {
            String::from_utf8(d).unwrap().replace('\x1b', "^")
        })
    }

    #[test]
    fn files_are_words() {
        let words = |paths: &[&str]| {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            as_words(&paths)
        };
        assert_eq!(words(&["/a/ü-1.txt", "/b c"]), "/a/ü-1.txt '/b c'");
        assert_eq!(words(&["/it's $(x) `y`!"]), r"'/it'\''s $(x) `y`!'");
        assert_eq!(words(&["/a\nrm 'x"]), r"$'/a\x0arm \'x'");
        // Bash gets back what it was.
        let path = "/a\u{1b}é\u{85}0' \\ \"$HOME\"\n;&|*?~#";
        let script = format!("printf %s {} {}", words(&[path]), words(&["/$x ' y"]));
        let output = std::process::Command::new("bash")
            .args(["-c", &script])
            .output();
        let output = output.unwrap().stdout;
        assert_eq!(String::from_utf8(output).unwrap(), format!("{path}/$x ' y"));
    }

    #[test]
    fn keys() {
        let normal = Modes::default();
        for (keys, expected) in [
            ("a", "none"),
            ("M-a", "none"),
            ("Shift", "none"),
            ("C-c", "\x03"),
            ("A-b", "^b"),
            ("C-A-a", "^\x01"),
            ("C- ", "\0"),
            ("C-é", "none"),
            ("Enter", "\r"),
            ("A-Enter", "^\r"),
            ("Backspace", "\x7f"),
            ("S-Tab", "^[Z"),
            ("Escape", "^"),
            ("ArrowUp", "^[A"),
            ("C-ArrowLeft", "^[1;5D"),
            ("F1", "^OP"),
            ("S-F5", "^[15;2~"),
            ("Delete", "^[3~"),
            ("Home", "^[H"),
        ] {
            assert_eq!(key(keys, normal), expected, "{keys}");
        }
        let app = Modes {
            app_cursor: true,
            disambiguate: true,
            ..normal
        };
        assert_eq!(key("ArrowUp", app), "^OA");
        assert_eq!(key("C-i", app), "^[105;5u");
        assert_eq!(key("S-Enter", app), "^[13;2u");
        assert_eq!(key("Escape", app), "^[27u");
        assert_eq!(key("Enter", app), "\r");
    }

    #[test]
    fn pasting() {
        let modes = Modes {
            bracketed_paste: true,
            ..Modes::default()
        };
        assert_eq!(paste("a\r\nb\tc\n", Modes::default()), b"a\rb\tc\r");
        // It can't end by itself.
        assert_eq!(
            paste("a\x1b[201~\x03b\u{9b}", modes),
            b"\x1b[200~a[201~b\x1b[201~"
        );
    }

    #[test]
    fn the_mouse() {
        let modes = Modes {
            mouse: Mouse::Drag,
            sgr_mouse: true,
            ..Modes::default()
        };
        let mouse = |press, button, modes| {
            mouse(press, button, (4, 9), Mods::default(), modes)
                .map(|d| String::from_utf8(d).unwrap())
        };
        assert_eq!(mouse(Press::Down, 0, modes).unwrap(), "\x1b[<0;5;10M");
        assert_eq!(mouse(Press::Up, 0, modes).unwrap(), "\x1b[<0;5;10m");
        assert_eq!(mouse(Press::Move, 0, modes).unwrap(), "\x1b[<32;5;10M");
        assert_eq!(mouse(Press::Move, 3, modes), None);
        assert_eq!(mouse(Press::Down, 0, Modes::default()), None);
        let old = Modes {
            sgr_mouse: false,
            ..modes
        };
        assert_eq!(mouse(Press::Down, 64, old).unwrap(), "\x1b[M`%*");
    }
}
