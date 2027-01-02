//! Single settings of others, each with a `setting` object. The IDs of these begin with `set-`.
//!
//! Controls that only change one of them have its name in their ID, and nothing else to say: `opt-dock-autohide`
//! is a switch or menu for `autohide` in the domain `dock`, and `pick-dock-position-left` a picture for one value.
//!
//! All that people change here can be undone, so whatever is changed in another way has to be told, see [`Settings::note`].

use std::collections::BTreeMap;
use std::time::Instant;

use byo::Prop;
use byo_kit::localized::second;
use byo_kit::out::{SharedOut, val};
use byo_kit::props::{get, has};

use crate::undo::{Change, Undo, Value, is_same};

/// Domains, keys, and what they are by default, which has to be the same as in the programs that read them
const KEYS: [(&str, &str, &str); 286] = [
    // What is set in the file, as the `appearance` object also has what the theme says
    ("appearance", "scroll-bars", ""),
    ("appearance", "overscroll", ""),
    ("appearance", "titlebars", ""),
    ("appearance", "toolbar-look", ""),
    ("appearance", "window-animation", ""),
    ("appearance", "window-drag", ""),
    ("appearance", "window-zoom", ""),
    ("appearance", "window-buttons", ""),
    ("appearance", "menu-bar", ""),
    ("appearance", "menu-bar-style", ""),
    ("appearance", "panel-look", ""),
    ("appearance", "dock-look", ""),
    ("appearance", "launcher-look", ""),
    ("appearance", "dock-side", ""),
    ("appearance", "sheet-look", ""),
    ("appearance", "scroll-bar-side", ""),
    ("appearance", "desktop-look", ""),
    // These are changed with that object. They are here to know what they were.
    ("appearance", "theme", ""),
    ("appearance", "theme-accent", ""),
    ("appearance", "accent", ""),
    ("appearance", "color-scheme", ""),
    ("appearance", "text-scale", ""),
    ("appearance", "text-smoothing", ""),
    ("appearance", "text-contrast", ""),
    ("appearance", "text-sharpness", ""),
    ("appearance", "icon-theme", ""),
    ("appearance", "symbol-theme", ""),
    ("appearance", "app-icon-shape", ""),
    ("appearance", "app-icon-background", "auto"),
    ("appearance", "app-icon-shading", ""),
    ("appearance", "icon-colors", ""),
    ("appearance", "app-accents", ""),
    ("appearance", "contrast", ""),
    ("appearance", "reduced-motion", ""),
    ("appearance", "differentiate-without-color", ""),
    ("appearance", "pointer-size", ""),
    ("appearance", "pointer-color", ""),
    ("appearance", "pointer-shake", ""),
    ("appearance", "pointer-theme", ""),
    ("keys", "style", ""),
    ("keys", "text-editing", ""),
    ("keys", "keyboard-navigation", ""),
    ("appearance", "device", "auto"),
    ("desktop", "wallpaper", ""),
    ("desktop", "wallpaper-dark", ""),
    ("desktop", "fit", "cover"),
    ("desktop", "color", ""),
    ("desktop", "icons", "true"),
    ("desktop", "icon-size", ""),
    ("desktop", "sort", "name"),
    ("desktop", "descending", "false"),
    ("desktop", "stacks", "false"),
    ("desktop", "stack-by", "kind"),
    ("wallpapers", "source", "off"),
    ("wallpapers", "topic", ""),
    ("wallpapers", "change", "day"),
    ("wallpapers", "dark", "false"),
    ("wallpapers", "per-screen", "false"),
    ("widgets", "live-icons", "true"),
    ("apps", "badges", "true"),
    ("apps", "without-badge", ""),
    ("background", "enabled", "true"),
    ("background", "without", ""),
    ("devices", "one-pointer", "true"),
    ("display", "scale", "1"),
    ("display", "rendering", "mixed"),
    ("display", "renderer", "auto"),
    ("display", "colors", "auto"),
    ("display", "pixel-size", "1"),
    ("display", "hdr", "off"),
    // A list
    ("display", "screens", ""),
    ("dock", "position", "auto"),
    ("dock", "autohide", "false"),
    ("dock", "minimize-into-app", "false"),
    ("dock", "background", "true"),
    ("dock", "style", "auto"),
    ("dock", "taskbar-pinned", "true"),
    ("dock", "taskbar-group", "auto"),
    ("dock", "previews", "true"),
    ("launcher", "style", "auto"),
    ("launcher", "on-desktop", "false"),
    // A list. It is only of interest whether there is one.
    ("launcher", "pinned", ""),
    // Lists, with one in each line
    ("dock", "apps", ""),
    ("panel", "tray-icons", ""),
    ("panel", "tray-order", ""),
    ("panel", "hide", "fullscreen"),
    ("panel", "logo", ""),
    ("panel", "do-not-disturb", "false"),
    ("panel", "clock-weekday", "true"),
    ("panel", "clock-date", "true"),
    ("panel", "clock-seconds", "false"),
    ("appearance", "second-language", ""),
    ("appearance", "second-language-for", ""),
    ("region", "locale", "auto"),
    ("region", "language", "auto"),
    ("region", "vertical", "auto"),
    ("region", "short-date", "auto"),
    ("region", "numbers", "auto"),
    ("region", "digits", "auto"),
    ("region", "currency", "auto"),
    ("region", "clock", "auto"),
    ("region", "date", "auto"),
    ("region", "temperature", "auto"),
    ("region", "units", "auto"),
    ("calendar", "week-starts-on", "auto"),
    // It can also have entries for single apps.
    ("sidebars", "navigation-tabs", ""),
    // A list. It is only of interest whether there is one.
    ("home", "pages", ""),
    ("home", "dock-size", "4"),
    // A list of input methods, which the page “Input Sources” changes
    ("input", "sources", "abc"),
    ("controllers", "show", "auto"),
    ("controllers", "place", "auto"),
    ("controllers", "left-stick", "auto"),
    ("controllers", "size", "1"),
    ("controllers", "opacity", "1"),
    ("controllers", "labels", "auto"),
    ("controllers", "rest", "0.12"),
    ("controllers", "swap-confirm", "false"),
    ("controllers", "navigate", "true"),
    ("controllers", "rumble", "1"),
    ("controllers", "speed", "1"),
    ("controllers", "pointer-speed", "1"),
    ("controllers", "others", "auto"),
    ("controllers", "changes", ""),
    ("keyboard", "show", "auto"),
    ("keyboard", "layouts", "auto"),
    ("keyboard", "size", "normal"),
    ("keyboard", "capitals", "true"),
    ("keyboard", "full-stops", "true"),
    ("keyboard", "previews", "true"),
    ("keyboard", "suggestions", "true"),
    ("keyboard", "corrections", "true"),
    ("keyboard", "learn", "true"),
    ("keyboard", "never", ""),
    ("keyboard", "emoji-suggestions", "true"),
    ("keyboard", "multilingual", "true"),
    ("keyboard", "swipe", "true"),
    ("keyboard", "phrases", "false"),
    ("keyboard", "smart-punctuation", "true"),
    ("keyboard", "number-row", "false"),
    ("keyboard", "modifiers", "auto"),
    ("keyboard", "arrows", "false"),
    ("keyboard", "number-pad", "phone"),
    ("keyboard", "dictation-key", "true"),
    ("keyboard", "writing-tools", "false"),
    ("keyboard", "trackpad", "false"),
    ("keyboard", "pads", ""),
    ("keyboard", "pad-typing", "predictive"),
    ("keyboard", "place", "full"),
    ("keyboard", "place-sideways", "full"),
    ("keyboard", "haptics", "false"),
    ("keyboard", "sounds", "false"),
    ("keyboard", "large-keys", ""),
    ("keyboard", "function-keys", "false"),
    ("keyboard", "panel", "false"),
    ("keyboard", "panel-place", "floating"),
    ("keyboard", "panel-keys", ""),
    ("keyboard", "panel-trackpad", "false"),
    ("keyboard", "stickers", "true"),
    ("shelf", "show", "edge"),
    ("shelf", "side", "auto"),
    ("windows", "buttons", "left"),
    ("windows", "handle", "auto"),
    ("windows", "spaces", "separate"),
    ("windows", "corner-top-left", "none"),
    ("windows", "corner-top-right", "none"),
    ("windows", "corner-bottom-left", "none"),
    ("windows", "corner-bottom-right", "none"),
    ("text", "spelling", "auto"),
    ("dictation", "enabled", "false"),
    ("dictation", "shortcut", "Control*2"),
    ("dictation", "language", "system"),
    ("dictation", "engine", "whisper"),
    ("dictation", "model", "balanced"),
    ("dictation", "live-model", "accurate"),
    ("dictation", "address", "https://api.openai.com"),
    ("speech", "voice", "auto"),
    ("speech", "rate", "1"),
    ("speech", "controls", "true"),
    ("files", "open-archives", "extract"),
    ("search", "content", "true"),
    ("search", "devices", "false"),
    ("search", "pause", "false"),
    ("screensaver", "saver", "aurora"),
    ("screensaver", "after", "5"),
    ("screensaver", "text", ""),
    ("screensaver", "folder", ""),
    ("screensaver", "options", ""),
    ("screensaver", "display-off", "15"),
    ("screensaver", "sleep-power", "0"),
    ("screensaver", "sleep-battery", "20"),
    ("lock", "after", "10"),
    ("lock", "sleep", "true"),
    ("appearance", "phobias", ""),
    ("accessibility", "reader", "false"),
    ("accessibility", "reader-rate", "1.25"),
    ("accessibility", "reader-voice", ""),
    ("accessibility", "reader-detail", "normal"),
    ("accessibility", "reader-punctuation", "some"),
    ("accessibility", "reader-emoji", "once"),
    ("accessibility", "reader-clean", "true"),
    ("accessibility", "reader-longest", "1000"),
    ("accessibility", "reader-typing", "both"),
    ("accessibility", "reader-notifications", "true"),
    ("accessibility", "reader-modifier", "CapsLock Insert"),
    ("accessibility", "reader-quick-keys", "true"),
    ("accessibility", "reader-navigation", "flat"),
    (
        "accessibility",
        "reader-rotor",
        "headings links controls fields landmarks text lists tables images lines words characters rate detail punctuation",
    ),
    ("accessibility", "reader-touch", "true"),
    ("accessibility", "reader-ring", "true"),
    ("accessibility", "zoom", "false"),
    ("accessibility", "zoom-scale", "2"),
    ("accessibility", "zoom-kind", "full"),
    ("accessibility", "zoom-filter", ""),
    ("accessibility", "zoom-smooth", "true"),
    ("accessibility", "zoom-follow", "true"),
    ("accessibility", "hover-text", "false"),
    ("accessibility", "hover-typing", "false"),
    ("accessibility", "hover-color", "false"),
    ("accessibility", "hover-size", "32"),
    ("accessibility", "color-filter", ""),
    ("accessibility", "color-intensity", "1"),
    ("accessibility", "color-tint", "#ff9500"),
    ("accessibility", "invert", ""),
    ("accessibility", "white-point", "1"),
    ("accessibility", "sticky-keys", "false"),
    ("accessibility", "slow-keys", "0"),
    ("accessibility", "bounce-keys", "0"),
    ("accessibility", "key-repeat", "true"),
    ("accessibility", "key-repeat-delay", "0"),
    ("accessibility", "mouse-keys", "false"),
    ("accessibility", "mouse-keys-speed", "600"),
    ("accessibility", "steady", "0"),
    ("accessibility", "hold-still", "0"),
    ("accessibility", "double-click", "500"),
    ("accessibility", "click-distance", "0"),
    ("accessibility", "dwell", "false"),
    ("accessibility", "dwell-time", "1.2"),
    ("accessibility", "dwell-radius", "12"),
    ("accessibility", "dwell-panel", "true"),
    ("accessibility", "head-pointer", ""),
    ("accessibility", "head-speed", "900"),
    ("accessibility", "head-gestures", "true"),
    ("accessibility", "head-camera", ""),
    ("accessibility", "gaze", ""),
    ("accessibility", "switch-control", "false"),
    ("accessibility", "switch-choose", "Space"),
    ("accessibility", "switch-next", ""),
    ("accessibility", "switch-auto", "true"),
    ("accessibility", "switch-time", "1.2"),
    ("accessibility", "switch-rounds", "3"),
    ("accessibility", "voice-control", "false"),
    ("accessibility", "voice-labels", ""),
    ("accessibility", "voice-dictation", "true"),
    ("accessibility", "focus-mode", ""),
    ("accessibility", "focus-dim", "0.7"),
    ("accessibility", "single-app", "false"),
    ("accessibility", "motion-cues", "false"),
    ("accessibility", "motion-cues-more", "false"),
    ("accessibility", "bridge", "true"),
    ("accessibility", "shortcut-reader", "Meta+F5"),
    ("accessibility", "reader-captions", "false"),
    ("accessibility", "live-captions", "false"),
    ("accessibility", "shortcut-zoom", "Alt+Meta+Digit8"),
    ("accessibility", "shortcut-zoom-in", "Alt+Meta+Equal"),
    ("accessibility", "shortcut-zoom-out", "Alt+Meta+Minus"),
    ("accessibility", "shortcut-invert", "Ctrl+Alt+Meta+Digit8"),
    ("accessibility", "shortcut-focus", "Ctrl+Alt+Meta+KeyF"),
    ("passwords", "lock-after", "10"),
    ("capture", "save-to", "desktop"),
    ("capture", "pointer", "false"),
    ("capture", "thumbnail", "true"),
    ("capture", "shadow", "true"),
    ("capture", "computer-sound", "false"),
    ("capture", "pictures-per-second", "30"),
    ("clipboard", "history", "true"),
    ("clipboard", "paste", "true"),
    ("clipboard", "count", "200"),
    ("clipboard", "days", "7"),
    ("clipboard", "pictures", "true"),
    ("clipboard", "save", "false"),
    ("clipboard", "share-with-host", "true"),
    ("together", "clipboard", "true"),
    ("together", "notifications", "false"),
    ("together", "players", "true"),
    ("together", "continue", "true"),
    ("together", "printers", "true"),
];

pub struct Settings {
    /// What they are now, in the order of [`KEYS`]
    values: [String; KEYS.len()],
    /// What is in the file, or `None` if there is nothing
    own: [Option<Value>; KEYS.len()],
    /// The same for those that depend on which themes there are, by their domain and key
    of_themes: BTreeMap<String, Option<Value>>,
    /// What was changed since the last step
    changes: Vec<Change>,
    /// The step that these belong to, if it isn't one of its own
    pub group: Option<u32>,
    undo: Undo,
    started: Instant,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            values: KEYS.map(|(.., default)| default.to_owned()),
            own: std::array::from_fn(|_| None),
            of_themes: BTreeMap::new(),
            changes: Vec::new(),
            group: None,
            undo: Undo::default(),
            started: Instant::now(),
        }
    }
}

/// The type that `byo-settings` gives to the value of a prop
fn guess(text: &str) -> &'static str {
    match text {
        "true" | "false" => "bool",
        _ if text.parse::<f64>().is_ok_and(f64::is_finite) => "number",
        _ if text.contains('\n') => "list",
        _ => "string",
    }
}

/// What comes after the domain and key at the start of `name`, such as `-left` in `dock-position-left`
fn after<'a>(name: &'a str, (domain, key, _): &(&str, &str, &str)) -> Option<&'a str> {
    name.strip_prefix(domain)?
        .strip_prefix('-')?
        .strip_prefix(key)
}

fn position(name: &str) -> Option<usize> {
    KEYS.iter().position(|key| after(name, key) == Some(""))
}

impl Settings {
    pub fn start(&self, out: &SharedOut) {
        out.batch(|em| {
            for (domain, key, default) in KEYS {
                let props = [
                    val("domain", domain),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", &format!("set-{domain}-{key}"), &props)?;
            }
            Ok(())
        });
    }

    /// The value of one, by its domain and key, such as `dock-position`
    pub fn get(&self, name: &str) -> &str {
        position(name).map_or("", |i| self.values[i].as_str())
    }

    /// What someone has chosen, if anything. Some have a word in the file for that nobody has.
    pub fn chosen(&self, name: &str) -> Option<&str> {
        let own = self.own[position(name)?].as_ref()?;
        Some(own.text.as_str()).filter(|v| !matches!(*v, "" | "usual" | "theme"))
    }

    /// Whether it is on. What makes no sense is as it is by default.
    pub fn is(&self, name: &str) -> bool {
        match position(name).map(|i| (KEYS[i].2, self.values[i].as_str())) {
            Some(("true", value)) => value != "false",
            Some((_, value)) => value == "true",
            None => false,
        }
    }

    /// Change one. Nobody tells us about that again, unless it doesn't work.
    pub fn set(&mut self, name: &str, value: &str, out: &SharedOut) {
        if position(name).is_some() {
            self.change(name, Some(Value::new(value)));
            let id = format!("set-{name}");
            out.batch(|em| em.message("set", &id, &[val("value", value)]));
        }
    }

    /// Have one as it is by default again, without anything in the file.
    pub fn unset(&mut self, name: &str, out: &SharedOut) {
        if position(name).is_some() {
            self.change(name, None);
            let id = format!("set-{name}");
            out.batch(|em| em.message("unset", &id, &[] as &[Prop]));
        }
    }

    /// Change one that is a list.
    pub fn set_list(&mut self, name: &str, value: &[String], out: &SharedOut) {
        if position(name).is_some() {
            let value = value.join("\n");
            self.change(name, Some(Value::of_kind(&value, "list")));
            let id = format!("set-{name}");
            let props = [val("value", value), val("type", "list")];
            out.batch(|em| em.message("set", &id, &props));
        }
    }

    // -- Undoing it ------------------------------------------------------------------------------

    /// Ask for one that is only there for a theme.
    pub fn follow(&mut self, domain: &str, key: &str, out: &SharedOut) {
        let name = format!("{domain}-{key}");
        if self.of_themes.contains_key(&name) {
            return;
        }
        let props = [val("domain", domain), val("key", key)];
        out.batch(|em| em.upsert("setting", &format!("set-{name}"), &props));
        self.of_themes.insert(name, None);
    }

    /// Have a value in here. Returns what it was before.
    fn put(&mut self, name: &str, new: Option<Value>) -> Option<Value> {
        let Some(i) = position(name) else {
            let old = self.of_themes.get_mut(name)?;
            return std::mem::replace(old, new);
        };
        let text = new.as_ref().map_or(KEYS[i].2, |v| v.text.as_str());
        text.clone_into(&mut self.values[i]);
        std::mem::replace(&mut self.own[i], new)
    }

    /// Someone changes one here.
    fn change(&mut self, name: &str, new: Option<Value>) {
        if position(name).is_none() && !self.of_themes.contains_key(name) {
            return;
        }
        let old = self.put(name, new.clone());
        self.note_change(format!("set-{name}"), old, new);
    }

    /// Someone has changed a `setting` object that isn't here.
    pub fn note_change(&mut self, id: String, old: Option<Value>, new: Option<Value>) {
        if !is_same(old.as_ref(), new.as_ref()) {
            self.changes.push(Change { id, old, new });
        }
    }

    /// Someone changes these props of the object for a whole domain.
    pub fn note(&mut self, domain: &str, props: &[Prop]) {
        for prop in props {
            let new = match prop {
                Prop::Value { value, .. } => Some(Value::of_kind(value, guess(value))),
                Prop::Boolean { .. } => Some(Value::of_kind("true", "bool")),
                Prop::Remove { .. } | Prop::Refer { .. } => None,
            };
            self.change(&format!("{domain}-{}", prop.key()), new);
        }
    }

    /// All that was changed since the last time is one step now.
    pub fn finish_step(&mut self) {
        let changes = std::mem::take(&mut self.changes);
        let group = self.group.take();
        self.undo.push(changes, group, self.started.elapsed());
    }

    /// What is in the file, for the ID of a `setting` object. `others` knows it for those that aren't here.
    fn now(&self, id: &str, others: &dyn Fn(&str) -> Option<Value>) -> Option<Value> {
        let Some(name) = id.strip_prefix("set-") else {
            return others(id);
        };
        match position(name) {
            Some(i) => self.own[i].clone(),
            None => self.of_themes.get(name)?.clone(),
        }
    }

    /// What can be undone or redone, for the menu
    pub fn next_step(
        &self,
        is_undo: bool,
        others: &dyn Fn(&str) -> Option<Value>,
    ) -> Option<&'static str> {
        self.undo.name(is_undo, &|id| self.now(id, others))
    }

    /// Undo or redo the last step. Returns the IDs and values of those that aren't here.
    pub fn step(
        &mut self,
        is_undo: bool,
        others: &dyn Fn(&str) -> Option<Value>,
        out: &SharedOut,
    ) -> Vec<(String, Value)> {
        let mut undo = std::mem::take(&mut self.undo);
        let wanted = undo.take(is_undo, &|id| self.now(id, others));
        self.undo = undo;
        let Some(wanted) = wanted else {
            return Vec::new();
        };
        // All at once, so that nobody sees only half of it
        out.batch(|em| {
            for (id, value) in &wanted {
                let Some(value) = value else {
                    em.message("unset", id, &[] as &[Prop])?;
                    continue;
                };
                let mut props = vec![val("value", value.text.as_str())];
                props.extend(value.kind.as_deref().map(|kind| val("type", kind)));
                em.message("set", id, &props)?;
            }
            Ok(())
        });
        let mut rest = Vec::new();
        for (id, value) in wanted {
            match id.strip_prefix("set-") {
                Some(name) => drop(self.put(name, value)),
                None => rest.extend(value.map(|v| (id, v))),
            }
        }
        rest
    }

    /// Returns whether it was about one of them.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> bool {
        let value = get(props, "value").unwrap_or_default();
        if kind == "pointerdown"
            && let Some(picked) = id.strip_prefix("pick-")
        {
            let found = KEYS.iter().find_map(|key| {
                let value = after(picked, key)?.strip_prefix('-')?;
                Some((format!("{}-{}", key.0, key.1), value))
            });
            let Some((name, value)) = found else {
                return false;
            };
            self.set(&name, value, out);
            return true;
        }
        if kind != "change" {
            return false;
        }
        if let Some(name) = id.strip_prefix("set-") {
            // From elsewhere
            let kind = get(props, "type").map(str::to_owned);
            let text = value.to_owned();
            let new = (!has(props, "unset")).then_some(Value { text, kind });
            self.put(name, new);
            return position(name).is_some() || self.of_themes.contains_key(name);
        }
        if id == "second-language" {
            let value = if value == "auto" { "" } else { value };
            self.set("appearance-second-language", value, out);
            return true;
        }
        if let Some(kind) = id.strip_prefix("second-size-") {
            let all = second::with(self.get("appearance-second-language-for"), kind, value);
            self.set("appearance-second-language-for", &all, out);
            return true;
        }
        // They are in the same setting as the language, after it.
        let id = match id {
            "missing-texts" => "opt-region-language",
            _ => id,
        };
        let Some(name) = id.strip_prefix("opt-").filter(|n| position(n).is_some()) else {
            return false;
        };
        self.set(name, get(props, "checked").unwrap_or(value), out);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::test_out;

    #[test]
    fn names_and_values() {
        let (out, take) = test_out();
        let mut settings = Settings::default();
        settings.start(&out);
        assert!(
            take().contains("+setting set-dock-position domain=dock key=position default=auto")
        );
        // One name is the start of another.
        assert_eq!(settings.get("desktop-wallpaper"), "");
        settings.set("desktop-wallpaper-dark", "/a.png", &out);
        assert_eq!(settings.get("desktop-wallpaper"), "");
        assert_eq!(settings.get("desktop-wallpaper-dark"), "/a.png");
        assert!(settings.is("lock-sleep") && !settings.is("dock-autohide"));
        take();
        assert!(settings.event("change", "opt-lock-sleep", &[val("checked", "false")], &out));
        assert!(take().contains(".set set-lock-sleep value=false"));
        assert!(!settings.is("lock-sleep"));
        assert!(settings.event("change", "set-lock-sleep", &[val("value", "x")], &out));
        assert!(settings.is("lock-sleep") && take().is_empty());
        assert!(settings.event("pointerdown", "pick-windows-buttons-right", &[], &out));
        assert_eq!(settings.get("windows-buttons"), "right");
        assert!(!settings.event("change", "opt-nothing", &[], &out));
    }

    #[test]
    fn all_have_a_name_in_the_menu() {
        for (domain, key, _) in KEYS {
            let label = crate::undo::label(&format!("set-{domain}-{key}"));
            assert_ne!(label, crate::undo::SEVERAL, "{domain} {key}");
        }
    }

    #[test]
    fn undoing() {
        let (out, take) = test_out();
        let mut settings = Settings::default();
        let nobody = |_: &str| None;
        settings.follow("appearance", "colors-a", &out);
        let wanted = "+setting set-appearance-colors-a domain=appearance key=colors-a";
        assert!(take().contains(wanted));
        let unset = [val("value", "auto"), val("unset", "true")];
        settings.event("change", "set-dock-position", &unset, &out);
        let props = [val("value", "#ff0000"), val("type", "string")];
        settings.event("change", "set-appearance-accent", &props, &out);
        settings.finish_step();
        assert_eq!(settings.next_step(true, &nobody), None);

        settings.set("dock-position", "left", &out);
        settings.finish_step();
        let both = [val("accent", "#00ff00"), val("colors-a", "sand")];
        settings.note("appearance", &both);
        settings.finish_step();
        assert_eq!(settings.next_step(true, &nobody), Some("Accent Color"));
        take();
        settings.step(true, &nobody, &out);
        let text = take();
        let wanted = ".set set-appearance-accent value=\"#ff0000\" type=string";
        assert!(text.contains(wanted), "{text}");
        assert!(text.contains(".unset set-appearance-colors-a"), "{text}");
        settings.step(true, &nobody, &out);
        assert!(take().contains(".unset set-dock-position"));
        assert_eq!(settings.get("dock-position"), "auto");
        settings.step(false, &nobody, &out);
        assert!(take().contains(".set set-dock-position value=left"));
        // Another program counts more.
        settings.event(
            "change",
            "set-dock-position",
            &[val("value", "right")],
            &out,
        );
        assert_eq!(settings.next_step(true, &nobody), None);
        assert!(settings.step(true, &nobody, &out).is_empty() && take().is_empty());
        assert_eq!(settings.get("dock-position"), "right");
    }
}
