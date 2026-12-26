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
                "ctrl" | "meta" | "super" | "cmd" => 3,
                // Something that we don't know
                _ => return keys.to_owned(),
            };
            found[at] = true;
        }
        let mut key = match key.trim().to_lowercase().as_str() {
            "left" | "arrowleft" => "←".to_owned(),
            "right" | "arrowright" => "→".to_owned(),
            "up" | "arrowup" => "↑".to_owned(),
            "down" | "arrowdown" => "↓".to_owned(),
            "enter" | "return" => "↩".to_owned(),
            // Closing all of an app
            "f4" if found == [false, true, false, false] => {
                found = [false, false, false, true];
                "Q".to_owned()
            }
            "backspace" => "⌫".to_owned(),
            "delete" | "del" => "⌦".to_owned(),
            "escape" | "esc" => "⎋".to_owned(),
            "tab" => "⇥".to_owned(),
            "space" => "Space".to_owned(),
            "home" => "↖".to_owned(),
            "end" => "↘".to_owned(),
            "pageup" | "pgup" => "⇞".to_owned(),
            "pagedown" | "pgdown" => "⇟".to_owned(),
            one if one.chars().count() == 1 => one.to_uppercase(),
            _ => key.trim().to_owned(),
        };
        if found == [false, true, false, false] {
            // These go back and forward, and Option with an arrow goes by words.
            match key.as_str() {
                "←" => (found, key) = ([false, false, false, true], "[".into()),
                "→" => (found, key) = ([false, false, false, true], "]".into()),
                "↑" => found = [false, false, false, true],
                _ => {}
            }
        }
        let symbols = ["⌃", "⌥", "⇧", "⌘"].iter().zip(found);
        let symbols = symbols.filter(|(_, is_there)| *is_there).map(|(s, _)| *s);
        symbols.chain([key.as_str()]).collect()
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
