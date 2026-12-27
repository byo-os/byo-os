//! Single settings of others, each with a `setting` object. The IDs of these begin with `set-`.
//!
//! Controls that only change one of them have its name in their ID, and nothing else to say: `opt-dock-autohide`
//! is a switch or menu for `autohide` in the domain `dock`, and `pick-dock-position-left` a picture for one value.

use byo::Prop;
use byo_kit::out::{SharedOut, val};
use byo_kit::props::get;

/// Domains, keys, and what they are by default, which has to be the same as in the programs that read them
const KEYS: [(&str, &str, &str); 94] = [
    // What is set in the file, as the `appearance` object also has what the theme says
    ("appearance", "scroll-bars", ""),
    ("appearance", "overscroll", ""),
    ("appearance", "titlebars", ""),
    ("appearance", "window-animation", ""),
    ("appearance", "window-zoom", ""),
    ("appearance", "window-buttons", ""),
    ("appearance", "menu-bar", ""),
    ("appearance", "menu-bar-style", ""),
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
    ("display", "scale", "1"),
    ("display", "rendering", "mixed"),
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
    ("region", "locale", "auto"),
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
    ("keyboard", "show", "auto"),
    ("keyboard", "layouts", "auto"),
    ("keyboard", "size", "normal"),
    ("keyboard", "capitals", "true"),
    ("keyboard", "full-stops", "true"),
    ("keyboard", "previews", "true"),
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
    ("dictation", "model", "balanced"),
    ("speech", "voice", "auto"),
    ("speech", "rate", "1"),
    ("speech", "controls", "true"),
    ("files", "open-archives", "extract"),
    ("search", "content", "true"),
    ("lock", "after", "10"),
    ("lock", "sleep", "true"),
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
];

/// What they are now, in the order of [`KEYS`]
pub struct Settings([String; KEYS.len()]);

impl Default for Settings {
    fn default() -> Self {
        Self(KEYS.map(|(.., default)| default.to_owned()))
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
        position(name).map_or("", |i| self.0[i].as_str())
    }

    /// Whether it is on. What makes no sense is as it is by default.
    pub fn is(&self, name: &str) -> bool {
        match position(name).map(|i| (KEYS[i].2, self.0[i].as_str())) {
            Some(("true", value)) => value != "false",
            Some((_, value)) => value == "true",
            None => false,
        }
    }

    /// Change one. Nobody tells us about that again, unless it doesn't work.
    pub fn set(&mut self, name: &str, value: &str, out: &SharedOut) {
        if let Some(i) = position(name) {
            value.clone_into(&mut self.0[i]);
            let id = format!("set-{name}");
            out.batch(|em| em.message("set", &id, &[val("value", value)]));
        }
    }

    /// Have one as it is by default again, without anything in the file.
    pub fn unset(&mut self, name: &str, out: &SharedOut) {
        if let Some(i) = position(name) {
            KEYS[i].2.clone_into(&mut self.0[i]);
            let id = format!("set-{name}");
            out.batch(|em| em.message("unset", &id, &[] as &[Prop]));
        }
    }

    /// Change one that is a list.
    pub fn set_list(&mut self, name: &str, value: &[String], out: &SharedOut) {
        if let Some(i) = position(name) {
            self.0[i] = value.join("\n");
            let id = format!("set-{name}");
            let props = [val("value", self.0[i].as_str()), val("type", "list")];
            out.batch(|em| em.message("set", &id, &props));
        }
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
        if let Some(i) = id.strip_prefix("set-").and_then(position) {
            // From elsewhere
            value.clone_into(&mut self.0[i]);
            return true;
        }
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
}
