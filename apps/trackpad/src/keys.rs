//! The keys below the surface, and those that are held for the next one.

use byo::Prop;
use byo_kit::keys::KeyStyle;
use byo_kit::out::{flag, val};
use byo_kit::{here, trc_later};

/// A name, the `code` and `key` of events, what is on it or an icon, and how it is called
pub struct Key {
    pub name: &'static str,
    pub code: &'static str,
    pub key: &'static str,
    pub sign: &'static str,
    pub label: &'static str,
}

const fn key(
    name: &'static str,
    code: &'static str,
    sign: &'static str,
    label: &'static str,
) -> Key {
    // Those that aren't for text have the same name for both.
    Key {
        name,
        code,
        key: code,
        sign,
        label,
    }
}

impl Key {
    /// What is on it, or how it is called if that is an icon
    pub fn shown(&self) -> &'static str {
        let is_icon = self.sign.starts_with("sf:");
        here!().plain(Some("key"), if is_icon { self.label } else { self.sign })
    }
}

pub const TYPING: [Key; 4] = [
    // Translators: What is written on a key
    key("escape", "Escape", trc_later!("key", "Esc"), "Escape"),
    key("tab", "Tab", trc_later!("key", "Tab"), "Tab"),
    key(
        "delete",
        "Backspace",
        "sf:delete.left fd:edit-clear",
        trc_later!("key", "Delete"),
    ),
    key(
        "enter",
        "Enter",
        "sf:return fd:keyboard-enter",
        trc_later!("key", "Enter"),
    ),
];

pub const ARROWS: [Key; 4] = [
    key(
        "left",
        "ArrowLeft",
        "sf:arrow.left fd:go-previous",
        trc_later!("key", "Left"),
    ),
    key(
        "down",
        "ArrowDown",
        "sf:arrow.down fd:go-down",
        trc_later!("key", "Down"),
    ),
    key(
        "up",
        "ArrowUp",
        "sf:arrow.up fd:go-up",
        trc_later!("key", "Up"),
    ),
    key(
        "right",
        "ArrowRight",
        "sf:arrow.right fd:go-next",
        trc_later!("key", "Right"),
    ),
];

pub const MEDIA: [Key; 3] = [
    key(
        "previous",
        "MediaTrackPrevious",
        "sf:backward.end.fill fd:media-skip-backward",
        trc_later!("key", "Previous"),
    ),
    key(
        "play",
        "MediaPlayPause",
        "sf:playpause.fill fd:media-playback-start",
        trc_later!("key", "Play or Pause"),
    ),
    key(
        "next",
        "MediaTrackNext",
        "sf:forward.end.fill fd:media-skip-forward",
        trc_later!("key", "Next"),
    ),
];

pub const VOLUME: [Key; 3] = [
    key(
        "mute",
        "AudioVolumeMute",
        "sf:speaker.slash.fill fd:audio-volume-muted",
        trc_later!("key", "Mute"),
    ),
    key(
        "quieter",
        "AudioVolumeDown",
        "sf:speaker.wave.1.fill fd:audio-volume-low",
        trc_later!("key", "Volume Down"),
    ),
    key(
        "louder",
        "AudioVolumeUp",
        "sf:speaker.wave.3.fill fd:audio-volume-high",
        trc_later!("key", "Volume Up"),
    ),
];

pub fn find(name: &str) -> Option<&'static Key> {
    let mut all = TYPING.iter().chain(&ARROWS).chain(&MEDIA).chain(&VOLUME);
    all.find(|k| k.name == name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Held {
    #[default]
    No,
    /// For the next key
    Once,
    /// Until it is pressed again
    Locked,
}

/// A name, `code`, `key`, the flag in events, and what is on it on a Mac and elsewhere
type Mod = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    [&'static str; 2],
);
pub const MODS: [Mod; 4] = [
    (
        "control",
        "ControlLeft",
        "Control",
        "mod-ctrl",
        ["⌃", "Ctrl"],
    ),
    ("option", "AltLeft", "Alt", "mod-alt", ["⌥", "Alt"]),
    ("shift", "ShiftLeft", "Shift", "mod-shift", ["⇧", "Shift"]),
    ("command", "MetaLeft", "Meta", "mod-meta", ["⌘", "Super"]),
];

pub fn sign(at: usize, style: KeyStyle) -> &'static str {
    let [mac, other] = MODS[at].4;
    if style == KeyStyle::Mac { mac } else { other }
}

/// Messages for the device: what kind, and their props
pub type Said = Vec<(&'static str, Vec<Prop>)>;

/// The keys that are held for others
#[derive(Debug, Default)]
pub struct Mods([Held; 4]);

impl Mods {
    pub fn held(&self, at: usize) -> Held {
        self.0[at]
    }

    /// Whether what is typed next is a shortcut
    pub fn has_any(&self) -> bool {
        self.0.iter().any(|h| *h != Held::No)
    }

    /// One of them is pressed: for the next key, then to stay, then not any more.
    pub fn press(&mut self, name: &str, said: &mut Said) {
        let Some(at) = MODS.iter().position(|m| m.0 == name) else {
            return;
        };
        self.0[at] = match self.0[at] {
            Held::No => {
                said.push(("down", self.with([MODS[at].1, MODS[at].2])));
                Held::Once
            }
            Held::Once => Held::Locked,
            Held::Locked => {
                said.push(("up", vec![val("code", MODS[at].1)]));
                Held::No
            }
        };
    }

    fn with(&self, [code, key]: [&str; 2]) -> Vec<Prop> {
        let mut props = vec![val("code", code), val("key", key)];
        let held = MODS.iter().zip(self.0).filter(|(_, h)| *h != Held::No);
        props.extend(held.map(|(m, _)| flag(m.3)));
        props
    }

    /// Something was done with them, so those for only that are let go of.
    pub fn used(&mut self, said: &mut Said) {
        self.release(Held::Once, said);
    }

    /// All of them
    pub fn clear(&mut self, said: &mut Said) {
        self.release(Held::Once, said);
        self.release(Held::Locked, said);
    }

    fn release(&mut self, which: Held, said: &mut Said) {
        for (held, all) in self.0.iter_mut().zip(MODS) {
            if *held == which {
                *held = Held::No;
                said.push(("up", vec![val("code", all.1)]));
            }
        }
    }

    pub fn key(&mut self, key: &Key, said: &mut Said) {
        said.push(("down", self.with([key.code, key.key])));
        said.push(("up", vec![val("code", key.code)]));
        self.used(said);
    }

    /// Something was typed while they are held, such as C for copying. Other text than letters and digits has no
    /// key that we know.
    pub fn letter(&mut self, letter: char, said: &mut Said) {
        let code = match letter.to_ascii_uppercase() {
            upper @ 'A'..='Z' => format!("Key{upper}"),
            digit @ '0'..='9' => format!("Digit{digit}"),
            _ => {
                said.push(("type", vec![val("text", letter.to_string())]));
                return self.used(said);
            }
        };
        let is_large = self.0[2] != Held::No;
        let key = match is_large {
            true => letter.to_ascii_uppercase(),
            false => letter.to_ascii_lowercase(),
        };
        let mut props = self.with([&code, &key.to_string()]);
        // With others than Shift, it isn't text.
        let is_text = [0, 1, 3].iter().all(|at| self.0[*at] == Held::No);
        props.extend(is_text.then(|| val("text", key.to_string())));
        said.push(("down", props));
        said.push(("up", vec![val("code", code)]));
        self.used(said);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::props::{get, has};

    fn names(said: &Said) -> Vec<String> {
        let one = |(kind, props): &(&str, Vec<Prop>)| {
            let what = get(props, "code").or(get(props, "text")).unwrap();
            format!("{kind} {what}")
        };
        said.iter().map(one).collect()
    }

    #[test]
    fn names_are_different() {
        let all = TYPING.iter().chain(&ARROWS).chain(&MEDIA).chain(&VOLUME);
        for key in all {
            assert_eq!(find(key.name).unwrap().code, key.code);
        }
        assert!(find("command").is_none());
    }

    #[test]
    fn once_or_longer() {
        let (mut mods, mut said) = (Mods::default(), Said::new());
        mods.press("command", &mut said);
        mods.letter('C', &mut said);
        assert_eq!(
            names(&said),
            ["down MetaLeft", "down KeyC", "up KeyC", "up MetaLeft"]
        );
        assert!(has(&said[1].1, "mod-meta") && get(&said[1].1, "key") == Some("c"));
        assert_eq!(get(&said[1].1, "text"), None);
        assert!(!mods.has_any());

        said.clear();
        mods.press("shift", &mut said);
        mods.press("shift", &mut said);
        assert_eq!(mods.held(2), Held::Locked);
        mods.key(find("tab").unwrap(), &mut said);
        mods.key(find("tab").unwrap(), &mut said);
        mods.press("shift", &mut said);
        let shift = [
            "down ShiftLeft",
            "down Tab",
            "up Tab",
            "down Tab",
            "up Tab",
            "up ShiftLeft",
        ];
        assert_eq!(names(&said), shift);

        said.clear();
        mods.press("shift", &mut said);
        mods.letter('a', &mut said);
        assert_eq!(get(&said[1].1, "text"), Some("A"));
        said.clear();
        mods.press("option", &mut said);
        mods.letter('é', &mut said);
        assert_eq!(names(&said), ["down AltLeft", "type é", "up AltLeft"]);
        said.clear();
        mods.press("control", &mut said);
        mods.press("option", &mut said);
        mods.press("option", &mut said);
        mods.clear(&mut said);
        assert!(!mods.has_any());
        assert_eq!(names(&said)[2..], ["up ControlLeft", "up AltLeft"]);
    }
}
