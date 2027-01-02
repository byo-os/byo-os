//! Keys that work wherever the focus is: `shortcut` objects.
//!
//! ```text
//! +shortcut search keys="Meta+Space Ctrl+Escape"
//! !activate 0 search seat=compositor:seat
//! ```

use bevy::prelude::*;
use byo::FromProps;

use super::engine::Modifiers;
use crate::locked::Locked;
use crate::style::theme::Made;
use crate::tree::ByoNode;

/// Several ones have spaces between them.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct ShortcutProps {
    pub keys: Option<String>,
    /// It happens again while they are held.
    pub repeat: bool,
    /// It gets `!release` when Ctrl, Alt and Meta aren't held any more.
    pub hold: bool,
    pub disabled: bool,
    /// It works while the screen is locked, too.
    pub while_locked: bool,
    /// Also while a view with `all-keys` has the keyboard, so that there is a way out of it
    pub always: bool,
}

/// Which ones count for a key
#[derive(Clone, Copy, Debug)]
pub enum Which<'a> {
    All,
    /// A view of this client has `all-keys`: only its own, and those for `always`.
    Only(&'a str),
}

/// The name of the client that an object is of
pub fn client_of(id: &str) -> &str {
    id.split_once(':').map_or("", |(client, _)| client)
}

/// The name of the key that a modifier is on, as in the W3C's `key`.
pub fn is_modifier(key: &str) -> bool {
    matches!(key, "Shift" | "Control" | "Alt" | "Meta" | "AltGraph")
}

/// Keys that nobody types with, so they can be taken without a modifier.
fn is_special(key: &str) -> bool {
    let is_function = |k: &str| {
        k.strip_prefix('F')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let starts = [
        "Audio",
        "Media",
        "Brightness",
        "Launch",
        "Print",
        "Browser",
        "Lang",
        "Gamepad",
    ];
    is_function(key)
        || starts.iter().any(|s| key.starts_with(s))
        || matches!(
            key,
            "Power" | "Sleep" | "WakeUp" | "Eject" | "Meta" | "HangulMode" | "Eisu"
        )
}

impl ShortcutProps {
    /// Whether a key that was pressed is one of these. `code` is for those that mean
    /// something else in other layouts, or with Shift.
    pub fn matches(&self, key: &str, code: &str, modifiers: Modifiers) -> bool {
        let all = self.keys.as_deref().unwrap_or_default();
        !self.disabled
            && all
                .split_whitespace()
                .any(|keys| is_match(keys, key, code, modifiers))
    }

    /// Whether it is a modifier that was pressed twice: `Control*2`
    fn matches_twice(&self, key: &str) -> bool {
        let all = self.keys.as_deref().unwrap_or_default().split_whitespace();
        let wanted = all.filter_map(|keys| keys.strip_suffix("*2"));
        let mut wanted = wanted.map(|name| match name {
            "Ctrl" => "Control",
            "Super" => "Meta",
            name => name,
        });
        !self.disabled && is_modifier(key) && wanted.any(|name| name == key)
    }
}

fn is_match(keys: &str, key: &str, code: &str, modifiers: Modifiers) -> bool {
    // The last one can be a plus.
    let (names, wanted) = match keys.strip_suffix('+') {
        Some(rest) => (rest.strip_suffix('+').unwrap_or(rest), "+"),
        None => keys.rsplit_once('+').unwrap_or(("", keys)),
    };
    let mut needed = Modifiers::default();
    for name in names.split('+').filter(|n| !n.is_empty()) {
        match name {
            "Shift" => needed.shift = true,
            "Ctrl" | "Control" => needed.ctrl = true,
            "Alt" => needed.alt = true,
            "Meta" | "Super" => needed.meta = true,
            _ => return false,
        }
    }
    if !(needed.ctrl || needed.alt || needed.meta || is_special(wanted)) {
        return false;
    }
    let wanted = match wanted {
        "Space" => " ",
        "Super" => "Meta",
        wanted => wanted,
    };
    needed == modifiers && (key.to_lowercase() == wanted.to_lowercase() || code == wanted)
}

/// The object for a key that was pressed. The one that was made last counts.
pub fn find(
    world: &World,
    which: Which,
    key: &str,
    code: &str,
    modifiers: Modifiers,
) -> Option<Entity> {
    find_with(world, which, |s| s.matches(key, code, modifiers))
}

/// The object for a modifier that was pressed twice, with nothing in between.
pub fn find_twice(world: &World, which: Which, key: &str) -> Option<Entity> {
    find_with(world, which, |s| s.matches_twice(key))
}

fn find_with(
    world: &World,
    which: Which,
    matches: impl Fn(&ShortcutProps) -> bool,
) -> Option<Entity> {
    let is_locked = world.contains_resource::<Locked>();
    let mut shortcuts = world.try_query::<(Entity, &ByoNode, &ShortcutProps, &Made)>()?;
    let counts = |node: &ByoNode, s: &ShortcutProps| match which {
        Which::All => true,
        Which::Only(client) => {
            s.always || (node.id.as_deref()).is_some_and(|id| client_of(id) == client)
        }
    };
    let matching = shortcuts
        .iter(world)
        .filter(|(_, _, s, _)| s.while_locked || !is_locked)
        .filter(|(_, node, s, _)| counts(node, s) && matches(s));
    matching.max_by_key(|(.., made)| made.0).map(|(e, ..)| e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_keys_match() {
        let is = |keys: &str, key: &str, code: &str, held: &str| {
            let has = |m| held.contains(m);
            let modifiers = Modifiers {
                shift: has('s'),
                ctrl: has('c'),
                alt: has('a'),
                meta: has('m'),
            };
            let keys = Some(keys.to_owned());
            let props = ShortcutProps {
                keys,
                ..Default::default()
            };
            props.matches(key, code, modifiers)
        };
        assert!(is("Meta+Space", " ", "Space", "m"));
        assert!(!is("Meta+Space", " ", "Space", "ms"));
        assert!(is("Ctrl+Alt+T Meta+Shift+a", "A", "KeyA", "ms"));
        assert!(is("Ctrl+Digit1", "&", "Digit1", "c"));
        assert!(is("Ctrl++", "+", "Equal", "c"));
        assert!(is("F5", "F5", "F5", "") && is("MediaPlayPause", "MediaPlayPause", "", ""));
        assert!(is("Meta", "Meta", "MetaLeft", ""));
        // Nobody may take what one types with.
        assert!(!is("a", "a", "KeyA", "") && !is("Shift+a", "A", "KeyA", "s"));
        assert!(!is("Enter", "Enter", "Enter", "") && !is("F", "F", "KeyF", ""));
        assert!(!is("Hyper+a", "a", "KeyA", "m"));
        assert!(!is("Control*2", "Control", "ControlLeft", "c"));
    }

    #[test]
    fn modifiers_that_are_pressed_twice() {
        let is = |keys: &str, key: &str| {
            let keys = Some(keys.to_owned());
            let props = ShortcutProps {
                keys,
                ..Default::default()
            };
            props.matches_twice(key)
        };
        assert!(is("F5 Control*2", "Control") && is("Ctrl*2", "Control") && is("Super*2", "Meta"));
        assert!(!is("Control*2", "Alt") && !is("Control", "Control") && !is("a*2", "a"));
    }
}
