//! What apps should look like: `org.freedesktop.impl.portal.Settings`.
//!
//! Any client can say so with an `appearance` object.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use byo::Prop;
use zbus::{Connection, OwnedVariant, Variant, fdo, interface};

pub const NAME: &str = "org.freedesktop.impl.portal.desktop.byo";
pub const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.impl.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";
/// GTK looks here for some of it.
const GNOME: &str = "org.gnome.desktop.interface";
const GNOME_ACCESS: &str = "org.gnome.desktop.a11y.interface";
const WINDOWS: &str = "org.gnome.desktop.wm.preferences";

/// The namespace, the key and the value of each.
type All = Vec<(&'static str, &'static str, Variant<'static>)>;

#[derive(Debug, Clone, PartialEq)]
struct Appearance {
    is_dark: bool,
    accent: (f64, f64, f64),
    has_contrast: bool,
    has_reduced_motion: bool,
    has_shapes: bool,
    text_scale: f64,
    icon_theme: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            is_dark: true,
            accent: parse_color("#3b82f6").expect("it is valid"),
            has_contrast: false,
            has_reduced_motion: false,
            has_shapes: false,
            text_scale: 1.0,
            icon_theme: "Adwaita".to_owned(),
        }
    }
}

fn parse_color(color: &str) -> Option<(f64, f64, f64)> {
    let hex = color.strip_prefix('#').filter(|h| h.len() == 6)?;
    let number = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = number.to_be_bytes().map(|c| f64::from(c) / 255.0);
    Some((r, g, b))
}

impl Appearance {
    fn set(&mut self, props: &[Prop]) {
        let default = Self::default();
        for prop in props {
            let (key, value) = match prop {
                Prop::Value { key, value } => (key, Some(value.as_ref())),
                Prop::Boolean { key } => (key, Some("true")),
                Prop::Remove { key } | Prop::Refer { key, .. } => (key, None),
            };
            match key.as_ref() {
                "color-scheme" => self.is_dark = value.unwrap_or("dark") != "light",
                "accent" => self.accent = value.and_then(parse_color).unwrap_or(default.accent),
                "text-scale" => {
                    let scale = value.and_then(|v| v.parse::<f64>().ok());
                    self.text_scale = scale.unwrap_or(default.text_scale).clamp(0.5, 3.0);
                }
                "icon-theme" => {
                    self.icon_theme =
                        value.map_or_else(|| default.icon_theme.clone(), str::to_owned);
                }
                "contrast" => self.has_contrast = value == Some("high"),
                "reduced-motion" => {
                    self.has_reduced_motion = value.is_some_and(|v| v != "false");
                }
                "differentiate-without-color" => {
                    self.has_shapes = value.is_some_and(|v| v != "false");
                }
                _ => {}
            }
        }
    }

    fn all(&self) -> All {
        let scheme = if self.is_dark {
            "prefer-dark"
        } else {
            "prefer-light"
        };
        vec![
            (
                APPEARANCE,
                "color-scheme",
                (if self.is_dark { 1u32 } else { 2 }).into(),
            ),
            (APPEARANCE, "accent-color", self.accent.into()),
            (APPEARANCE, "contrast", u32::from(self.has_contrast).into()),
            (
                APPEARANCE,
                "reduced-motion",
                u32::from(self.has_reduced_motion).into(),
            ),
            (GNOME, "color-scheme", scheme.into()),
            (
                GNOME,
                "enable-animations",
                (!self.has_reduced_motion).into(),
            ),
            (GNOME_ACCESS, "show-status-shapes", self.has_shapes.into()),
            (GNOME, "text-scaling-factor", self.text_scale.into()),
            (GNOME, "icon-theme", self.icon_theme.clone().into()),
        ]
    }
}

/// The objects that say so. The last one counts.
#[derive(Clone, Default)]
pub struct Settings(Arc<Mutex<Vec<(String, Appearance)>>>, Arc<Mutex<Theme>>);

/// What a `toolkit-theme` object says.
#[derive(Default, Clone)]
struct Theme(Vec<Prop>);

impl Theme {
    fn all(&self) -> All {
        let known = [
            ("gtk-theme", GNOME, "gtk-theme"),
            ("font", GNOME, "font-name"),
            ("font", GNOME, "document-font-name"),
            ("monospace-font", GNOME, "monospace-font-name"),
            ("cursor-theme", GNOME, "cursor-theme"),
            ("window-buttons", WINDOWS, "button-layout"),
        ];
        let found = known.into_iter().filter_map(|(prop, namespace, key)| {
            let value = byo_kit::props::get(&self.0, prop)?.to_owned();
            Some((namespace, key, value.into()))
        });
        let size = byo_kit::props::number(&self.0, "cursor-size");
        let size = size.map(|size| (GNOME, "cursor-size", (size as i32).into()));
        found.chain(size).collect()
    }
}

impl Settings {
    fn current(&self) -> Appearance {
        let all = self.0.lock().expect("nobody panics with it");
        all.last().map(|(_, a)| a.clone()).unwrap_or_default()
    }

    fn all(&self) -> All {
        let theme = self.1.lock().expect("nobody panics with it").all();
        self.current().all().into_iter().chain(theme).collect()
    }

    /// Others have made a theme.
    pub async fn set_theme(&self, connection: &Connection, props: &[Prop]) {
        let old = self.all();
        *self.1.lock().expect("nobody panics with it") = Theme(props.to_vec());
        self.tell(connection, &old).await;
    }

    async fn tell(&self, connection: &Connection, old: &All) {
        for new in self.all().iter().filter(|n| !old.contains(n)) {
            let to = None::<&str>;
            let result = connection.emit_signal(to, PATH, INTERFACE, "SettingChanged", new);
            if let Err(e) = result.await {
                tracing::warn!("can't tell about a setting: {e}");
            }
        }
    }

    /// An object was made or changed, or destroyed if there are no props.
    pub async fn change(
        &self,
        connection: &Connection,
        id: &str,
        props: Option<&[Prop]>,
        is_patch: bool,
    ) {
        let old = self.all();
        {
            let mut all = self.0.lock().expect("nobody panics with it");
            let at = all.iter().position(|(i, _)| i == id);
            match (at, props) {
                (Some(at), None) => drop(all.remove(at)),
                (Some(at), Some(props)) => {
                    if !is_patch {
                        all[at].1 = Appearance::default();
                    }
                    all[at].1.set(props);
                }
                (None, Some(props)) => {
                    let mut new = Appearance::default();
                    new.set(props);
                    all.push((id.to_owned(), new));
                }
                (None, None) => {}
            }
        }
        self.tell(connection, &old).await;
    }
}

/// `org.gnome.*` and so on. Nothing at all means everything.
fn matches(patterns: &[String], namespace: &str) -> bool {
    let is_match = |p: &String| match p.strip_suffix('*') {
        Some(start) => namespace.starts_with(start),
        None => p.is_empty() || p == namespace,
    };
    patterns.is_empty() || patterns.iter().any(is_match)
}

#[interface(name = "org.freedesktop.impl.portal.Settings")]
impl Settings {
    fn read_all(
        &self,
        namespaces: Vec<String>,
    ) -> fdo::Result<HashMap<String, HashMap<String, OwnedVariant>>> {
        let mut found: HashMap<String, HashMap<String, OwnedVariant>> = HashMap::new();
        for (namespace, key, value) in self.all() {
            if matches(&namespaces, namespace) {
                let keys = found.entry(namespace.to_owned()).or_default();
                keys.insert(key.to_owned(), value.try_into_owned()?);
            }
        }
        Ok(found)
    }

    fn read(&self, namespace: &str, key: &str) -> fdo::Result<OwnedVariant> {
        let mut all = self.all().into_iter();
        match all.find(|(n, k, _)| *n == namespace && *k == key) {
            Some((_, _, value)) => Ok(value.try_into_owned()?),
            None => Err(fdo::Error::Failed("there is no such setting".into())),
        }
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_apps_should_look_like() {
        let mut appearance = Appearance::default();
        assert!(appearance.is_dark);
        appearance.set(&[
            Prop::val("color-scheme", "light"),
            Prop::val("accent", "#ff0000"),
        ]);
        assert!(!appearance.is_dark);
        assert_eq!(appearance.accent, (1.0, 0.0, 0.0));
        assert_eq!(appearance.all()[0].2, Variant::U32(2));
        appearance.set(&[Prop::remove("color-scheme"), Prop::val("accent", "?")]);
        assert_eq!(appearance, Appearance::default());
    }

    #[test]
    fn namespaces() {
        let check = |p: &str| matches(&[p.to_owned()], APPEARANCE);
        assert!(check("") && check(APPEARANCE) && check("org.freedesktop.*"));
        assert!(!check("org.gnome.*") && !check("org.freedesktop"));
        assert!(matches(&[], GNOME));
    }
}
