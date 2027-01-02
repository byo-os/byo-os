//! What keys are called, and which ones people are used to.

use byo::Prop;

/// What the `key-bindings` object says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyStyle {
    /// Command does what Control does elsewhere.
    Mac,
    Pc,
}

impl Default for KeyStyle {
    /// Until someone has said it. This is what doesn't change anything.
    fn default() -> Self {
        Self::Pc
    }
}

/// An invisible letter of a language that is written from left to right
const LEFT_TO_RIGHT: char = '\u{200e}';

impl KeyStyle {
    pub fn from_props(props: &[Prop]) -> Self {
        Self::from_name(crate::props::get(props, "style"))
    }

    pub fn from_name(name: Option<&str>) -> Self {
        match name {
            Some("mac") => Self::Mac,
            _ => Self::Pc,
        }
    }

    /// How to show keys such as `Ctrl+Shift+N`, which is what apps say. On a Mac, that is ⇧⌘N.
    pub fn show(self, keys: &str) -> String {
        if self == Self::Pc || keys.is_empty() {
            return keys.replace("Control+", "Ctrl+");
        }
        let Some((mods, key)) = self.pressed(keys) else {
            return keys.to_owned();
        };
        let symbol = match key.as_str() {
            "ArrowLeft" => "←",
            "ArrowRight" => "→",
            "ArrowUp" => "↑",
            "ArrowDown" => "↓",
            "Enter" => "↩",
            "Backspace" => "⌫",
            "Delete" => "⌦",
            "Escape" => "⎋",
            "Tab" => "⇥",
            "Home" => "↖",
            "End" => "↘",
            "PageUp" => "⇞",
            "PageDown" => "⇟",
            other => other,
        };
        let symbols = ["⌃", "⌥", "⇧", "⌘"].iter().zip(mods);
        let symbols = symbols.filter(|(_, is_there)| *is_there).map(|(s, _)| *s);
        let all: String = symbols.chain([symbol]).collect();
        match crate::language::is_rtl(&crate::localized::code()) {
            // The signs would be after the letter otherwise.
            true => format!("{LEFT_TO_RIGHT}{all}{LEFT_TO_RIGHT}"),
            false => all,
        }
    }

    /// The keys that are really pressed for these, for menus of the platform: `Shift+Meta+N` on a Mac. The names are those of
    /// the W3C, and `Space`. Nothing if it has a modifier that we don't know.
    pub fn plain(self, keys: &str) -> Option<String> {
        let (mods, key) = self.pressed(keys).filter(|(_, key)| !key.is_empty())?;
        let names = ["Control", "Alt", "Shift", "Meta"].iter().zip(mods);
        let names = names.filter(|(_, is_there)| *is_there).map(|(n, _)| *n);
        Some(names.chain([key.as_str()]).collect::<Vec<_>>().join("+"))
    }

    /// Whether Control, Alt, Shift and Meta are held, and the key
    fn pressed(self, keys: &str) -> Option<([bool; 4], String)> {
        let is_mac = self == Self::Mac;
        // The plus can be a key itself.
        let (mods, key) = match keys.strip_suffix("++") {
            Some(mods) => (mods, "+"),
            None => keys.rsplit_once('+').unwrap_or(("", keys)),
        };
        // Always in this order
        let mut found = [false; 4];
        for name in mods.split('+').map(str::trim).filter(|m| !m.is_empty()) {
            let at = match name.to_lowercase().as_str() {
                "alt" | "option" => 1,
                "shift" => 2,
                // What is really Control there, unlike Ctrl
                "control" => 0,
                "ctrl" if !is_mac => 0,
                "ctrl" | "meta" | "super" | "cmd" => 3,
                _ => return None,
            };
            found[at] = true;
        }
        let mut key = match key.trim().to_lowercase().as_str() {
            "left" | "arrowleft" => "ArrowLeft".to_owned(),
            "right" | "arrowright" => "ArrowRight".to_owned(),
            "up" | "arrowup" => "ArrowUp".to_owned(),
            "down" | "arrowdown" => "ArrowDown".to_owned(),
            "enter" | "return" => "Enter".to_owned(),
            // Closing all of an app
            "f4" if is_mac && found == [false, true, false, false] => {
                found = [false, false, false, true];
                "Q".to_owned()
            }
            "backspace" => "Backspace".to_owned(),
            "delete" | "del" => "Delete".to_owned(),
            "escape" | "esc" => "Escape".to_owned(),
            "tab" => "Tab".to_owned(),
            "space" => "Space".to_owned(),
            "home" => "Home".to_owned(),
            "end" => "End".to_owned(),
            "pageup" | "pgup" => "PageUp".to_owned(),
            "pagedown" | "pgdown" => "PageDown".to_owned(),
            one if one.chars().count() == 1 => one.to_uppercase(),
            _ => key.trim().to_owned(),
        };
        if is_mac && found == [false, true, false, false] {
            // These go back and forward, and Option with an arrow goes by words.
            match key.as_str() {
                "ArrowLeft" => (found, key) = ([false, false, false, true], "[".into()),
                "ArrowRight" => (found, key) = ([false, false, false, true], "]".into()),
                "ArrowUp" => found = [false, false, false, true],
                _ => {}
            }
        }
        Some((found, key))
    }
}

/// Whether a `keydown` is one of the shortcuts that menus show, such as `Ctrl+Shift+N`. The first
/// one that fits counts if there are several.
pub fn is_shortcut(keys: &str, props: &[Prop]) -> bool {
    let (mods, key) = match keys.strip_suffix("++") {
        Some(mods) => (mods, "+"),
        None => keys.rsplit_once('+').unwrap_or(("", keys)),
    };
    let wants = |names: &[&str]| {
        let mut mods = mods.split('+').map(|m| m.trim().to_lowercase());
        mods.any(|m| names.contains(&m.as_str()))
    };
    let has = |name| crate::props::has(props, name);
    let pressed = crate::props::get(props, "key").unwrap_or_default();
    let name = match key.trim().to_lowercase().as_str() {
        "left" => "arrowleft".to_owned(),
        "right" => "arrowright".to_owned(),
        "up" => "arrowup".to_owned(),
        "down" => "arrowdown".to_owned(),
        "return" => "enter".to_owned(),
        "space" => " ".to_owned(),
        "del" => "delete".to_owned(),
        "esc" => "escape".to_owned(),
        other => other.to_owned(),
    };
    // Plus is on another key with Shift on most keyboards, and people don't care.
    let is_plus = name == "+" && matches!(pressed, "+" | "=");
    let has_symbol = name.chars().all(|c| !c.is_alphanumeric()) && name != " ";
    (is_plus || pressed.to_lowercase() == name)
        && wants(&["ctrl", "control", "meta", "super", "cmd"])
            == (has("mod-ctrl") || has("mod-meta"))
        && wants(&["alt", "option"]) == has("mod-alt")
        && (has_symbol || wants(&["shift"]) == has("mod-shift"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_on_a_mac() {
        let show = |keys| KeyStyle::Mac.show(keys);
        assert_eq!(show("Ctrl+Shift+N"), "⇧⌘N");
        assert_eq!(show("Ctrl+Alt+s"), "⌥⌘S");
        assert_eq!(show("Control+Alt+Left"), "⌃⌥←");
        assert_eq!(show("Ctrl++"), "⌘+");
        assert_eq!(show("Shift+Del"), "⇧⌦");
        assert_eq!(show("Alt+Left"), "⌘[");
        assert_eq!(show("F2"), "F2");
        assert_eq!(show("Alt+F4"), "⌘Q");
        assert_eq!(show("Hyper+x"), "Hyper+x");
        assert_eq!(show("Alt+Return"), "⌥↩");
        assert_eq!(KeyStyle::Pc.show("Ctrl+S"), "Ctrl+S");
        let plain = |style: KeyStyle, keys| style.plain(keys).unwrap_or_default();
        assert_eq!(plain(KeyStyle::Mac, "Ctrl+Shift+n"), "Shift+Meta+N");
        assert_eq!(plain(KeyStyle::Pc, "Ctrl++"), "Control++");
        assert_eq!(plain(KeyStyle::Pc, "Alt+Left"), "Alt+ArrowLeft");
        assert_eq!(plain(KeyStyle::Mac, "Alt+Left"), "Meta+[");
        assert_eq!(plain(KeyStyle::Pc, "Hyper+x"), "");
    }

    #[test]
    fn shortcuts() {
        let press = |text: &str| {
            let all = byo::parser::parse(&format!("!keydown 0 x {text}")).unwrap();
            match all.into_iter().next() {
                Some(byo::Command::Event { props, .. }) => props,
                _ => panic!("not an event"),
            }
        };
        assert!(is_shortcut(
            "Ctrl+Shift+N",
            &press("key=N mod-ctrl mod-shift")
        ));
        assert!(!is_shortcut("Ctrl+N", &press("key=N mod-ctrl mod-shift")));
        assert!(is_shortcut("Ctrl++", &press("key='=' mod-meta")));
        assert!(is_shortcut("Ctrl+0", &press("key=0 mod-ctrl")));
        assert!(is_shortcut("Alt+Left", &press("key=ArrowLeft mod-alt")));
        assert!(!is_shortcut("Alt+Left", &press("key=ArrowLeft")));
        assert!(is_shortcut("Space", &press("key=' '")));
        assert!(is_shortcut("F2", &press("key=F2")));
    }
}
