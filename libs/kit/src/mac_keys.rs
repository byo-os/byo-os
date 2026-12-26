//! Keys as on a Mac, for what only knows those of others, such as apps for Wayland and websites:
//! Command does what Control does there. Apps for BYO/OS know both, and don't need this.
//!
//! Control stays what it is, so nobody has to forget what they are used to.

use byo::Prop;

use crate::props::{get as prop, has as flag};

/// Terminals need Control for what runs in them, and have their own keys with Shift, too.
const TERMINALS: [&str; 22] = [
    "alacritty",
    "blackbox",
    "com.mitchellh.ghostty",
    "com.raggesilver.blackbox",
    "cool-retro-term",
    "deepin-terminal",
    "foot",
    "footclient",
    "kitty",
    "konsole",
    "lxterminal",
    "mate-terminal",
    "org.gnome.console",
    "org.gnome.ptyxis",
    "org.gnome.terminal",
    "org.kde.konsole",
    "org.wezfurlong.wezterm",
    "qterminal",
    "terminator",
    "tilix",
    "xfce4-terminal",
    "xterm",
];

pub fn is_terminal(app: &str) -> bool {
    let app = app.to_lowercase();
    TERMINALS.contains(&app.as_str()) || app.ends_with("terminal")
}

/// What an app gets instead of a key. `None` if it gets the key as it is, and nothing if there
/// is no key in it.
#[derive(Debug, PartialEq)]
pub struct Other {
    pub key: String,
    pub code: String,
    mods: Vec<&'static str>,
    is_repeated: bool,
}

impl Other {
    pub fn props(&self) -> Vec<Prop> {
        let mut props = vec![
            Prop::val("key", self.key.as_str()),
            Prop::val("code", self.code.as_str()),
        ];
        props.extend(self.mods.iter().map(|m| Prop::flag(*m)));
        props.extend(self.is_repeated.then(|| Prop::flag("repeat")));
        props
    }
}

pub fn translate(props: &[Prop], is_terminal: bool) -> Option<Other> {
    let [key, code] = ["key", "code"].map(|n| prop(props, n).unwrap_or_default());
    let has = |name| flag(props, name);
    let (shift, alt) = (has("mod-shift"), has("mod-alt"));
    let other = |key: &str, code: &str, mods: &[(&'static str, bool)]| {
        let mods = mods.iter().filter(|(_, is_there)| *is_there);
        Some(Other {
            key: key.to_owned(),
            code: code.to_owned(),
            mods: mods.map(|(m, _)| *m).collect(),
            is_repeated: has("repeat"),
        })
    };
    let (shift, alt) = (("mod-shift", shift), ("mod-alt", alt));
    let ctrl = ("mod-ctrl", true);
    if matches!(key, "Meta" | "Super") {
        let code = code.replace("Meta", "Control");
        return other("Control", &code, &[ctrl, shift, alt]);
    }
    if !has("mod-meta") {
        // Option goes by words.
        let by_words = matches!(key, "ArrowLeft" | "ArrowRight" | "Backspace" | "Delete");
        let is_wanted = by_words && alt.1 && !has("mod-ctrl") && !is_terminal;
        return is_wanted
            .then(|| other(key, code, &[ctrl, shift]))
            .flatten();
    }
    match key {
        "ArrowLeft" => other("Home", "Home", &[shift]),
        "ArrowRight" => other("End", "End", &[shift]),
        "ArrowUp" => other("Home", "Home", &[ctrl, shift]),
        "ArrowDown" => other("End", "End", &[ctrl, shift]),
        // Back and forward, and with Shift, the tabs
        _ if code == "BracketLeft" && !is_terminal => match shift.1 {
            false => other("ArrowLeft", "ArrowLeft", &[("mod-alt", true)]),
            true => other("Tab", "Tab", &[ctrl, shift]),
        },
        _ if code == "BracketRight" && !is_terminal => match shift.1 {
            false => other("ArrowRight", "ArrowRight", &[("mod-alt", true)]),
            true => other("Tab", "Tab", &[ctrl]),
        },
        // Control with these is for what runs in it.
        _ if is_terminal && code.starts_with("Key") => {
            let key = key.to_uppercase();
            other(&key, code, &[ctrl, ("mod-shift", true), alt])
        }
        _ => other(key, code, &[ctrl, shift, alt]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_control() {
        let of = |key: &str, code: &str, mods: &[&'static str], is_terminal| {
            let mut props = vec![Prop::val("key", key), Prop::val("code", code)];
            props.extend(mods.iter().map(|m| Prop::flag(*m)));
            translate(&props, is_terminal).map(|o| (o.key, o.mods.join(" ")))
        };
        let some = |key: &str, mods: &str| Some((key.to_owned(), mods.to_owned()));
        assert_eq!(of("c", "KeyC", &["mod-meta"], false), some("c", "mod-ctrl"));
        assert_eq!(
            of("c", "KeyC", &["mod-meta"], true),
            some("C", "mod-ctrl mod-shift")
        );
        assert_eq!(of("c", "KeyC", &["mod-ctrl"], true), None);
        assert_eq!(
            of("ArrowLeft", "ArrowLeft", &["mod-meta"], false),
            some("Home", "")
        );
        assert_eq!(
            of("ArrowLeft", "ArrowLeft", &["mod-alt"], false),
            some("ArrowLeft", "mod-ctrl")
        );
        assert_eq!(
            of("[", "BracketLeft", &["mod-meta"], false),
            some("ArrowLeft", "mod-alt")
        );
        assert_eq!(
            of("Meta", "MetaLeft", &["mod-meta"], false),
            some("Control", "mod-ctrl")
        );
        assert_eq!(of("a", "KeyA", &[], false), None);
        assert!(is_terminal("org.gnome.Terminal") && !is_terminal("org.gnome.TextEditor"));
    }
}
