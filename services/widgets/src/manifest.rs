//! Which widgets there are, from files that say so without any program having to run.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use byo_kit::widgets::Size;
use serde::Deserialize;

/// What they are called, and say about themselves, in other languages
pub const TEXTS: byo_kit::localized::Domain = byo_kit::localized::Domain("widgets");

/// A file with the widgets of one provider. Its name is that of the file.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Manifest {
    #[serde(skip)]
    pub name: String,
    /// What starts the provider. Without it, widgets are only there while it runs.
    #[serde(default)]
    pub command: String,
    /// An app whose process can be the provider while it runs, such as `byo-notes`
    #[serde(default)]
    pub app: String,
    /// The same for a daemon, by its name in `system.toml`
    #[serde(default)]
    pub service: String,
    #[serde(default)]
    pub widget: Vec<Widget>,
    #[serde(default)]
    pub icon: Vec<Icon>,
    #[serde(default)]
    pub badge: Vec<Badge>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Widget {
    pub id: String,
    pub name: String,
    /// One sentence for the gallery
    #[serde(default)]
    pub about: String,
    /// The names of an icon for the gallery
    #[serde(default)]
    pub icon: String,
    /// The first one is that which it has at the beginning.
    pub sizes: Vec<String>,
    /// It has a dialog with settings.
    #[serde(default)]
    pub settings: bool,
    /// The provider runs as long as someone sees it, as it changes at any time.
    #[serde(default)]
    pub live: bool,
}

/// The icon of an app that is drawn by a provider
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Icon {
    /// As in the name of its `.desktop` file
    pub app: String,
    /// What the provider calls it
    pub widget: String,
    /// It is only there while the app runs.
    #[serde(default)]
    pub while_running: bool,
    /// The provider runs as long as this is shown.
    #[serde(default)]
    pub live: bool,
}

/// The badge of an app that a provider knows, so that it is also right while the app is closed
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Badge {
    /// As in the name of its `.desktop` file
    pub app: String,
    /// What the provider calls it
    pub widget: String,
}

impl Widget {
    pub fn sizes(&self) -> Vec<Size> {
        let sizes: Vec<Size> = self.sizes.iter().filter_map(|s| Size::of(s)).collect();
        match sizes.is_empty() {
            true => vec![Size::default()],
            false => sizes,
        }
    }

    /// The one after `size`, in the order of how large they are
    pub fn next_size(&self, size: Size) -> Size {
        let mut all = self.sizes();
        all.sort();
        let next = all.iter().find(|s| **s > size).or(all.first());
        next.copied().unwrap_or_default()
    }
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

impl Manifest {
    fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut manifest: Self = toml::from_str(&text).map_err(|e| e.to_string())?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        manifest.name = name.into_owned();
        let mut names = manifest.widget.iter().map(|w| &w.id).collect::<Vec<_>>();
        names.extend(manifest.icon.iter().flat_map(|i| [&i.app, &i.widget]));
        names.extend(manifest.badge.iter().flat_map(|b| [&b.app, &b.widget]));
        names.push(&manifest.name);
        match names.into_iter().find(|n| !is_name(n)) {
            Some(name) => Err(format!(
                "“{name}” can only have letters, digits, “-” and “_”"
            )),
            None => Ok(manifest),
        }
    }

    /// What its process is called. Only programs of ours can be called `byo-…`, which the orchestrator checks.
    pub fn process(&self) -> String {
        match self.command.starts_with("byo-") {
            true => format!("byo-widget-{}", self.name),
            false => format!("widget-{}", self.name),
        }
    }

    /// Whether the program that the orchestrator calls `client` may draw these
    pub fn is_provider(&self, client: &str) -> bool {
        // A second one has a number after its name.
        let is = |name: &str| {
            let rest = client
                .strip_prefix("app-")
                .and_then(|c| c.strip_prefix(name));
            rest.is_some_and(|r| {
                let number = r
                    .strip_prefix('-')
                    .unwrap_or(if r.is_empty() { "1" } else { "x" });
                number.chars().all(|c| c.is_ascii_digit())
            })
        };
        (!self.command.is_empty() && is(&self.process()))
            || (!self.app.is_empty() && is(&self.app))
            || (!self.service.is_empty() && client == self.service)
    }
}

#[derive(Debug, Default)]
pub struct Manifests(BTreeMap<String, Manifest>);

impl Manifests {
    /// Those in the first folders count.
    pub fn read(folders: &[PathBuf]) -> Self {
        let mut all = BTreeMap::new();
        for folder in folders {
            let Ok(files) = std::fs::read_dir(folder) else {
                continue;
            };
            for path in files.flatten().map(|f| f.path()) {
                if path.extension().is_none_or(|e| e != "toml") {
                    continue;
                }
                match Manifest::read(&path) {
                    Ok(manifest) => drop(all.entry(manifest.name.clone()).or_insert(manifest)),
                    Err(e) => tracing::warn!("{} is wrong: {e}", path.display()),
                }
            }
        }
        Self(all)
    }

    #[cfg(test)]
    pub fn of(all: Vec<Manifest>) -> Self {
        Self(all.into_iter().map(|m| (m.name.clone(), m)).collect())
    }

    pub fn get(&self, name: &str) -> Option<&Manifest> {
        self.0.get(name)
    }

    pub fn all(&self) -> impl Iterator<Item = &Manifest> {
        self.0.values()
    }

    /// By its full name, such as `clock.analog`
    pub fn widget(&self, kind: &str) -> Option<(&Manifest, &Widget)> {
        let (manifest, widget) = kind.split_once('.')?;
        let manifest = self.0.get(manifest)?;
        let widget = manifest.widget.iter().find(|w| w.id == widget)?;
        Some((manifest, widget))
    }

    pub fn icon(&self, app: &str) -> Option<(&Manifest, &Icon)> {
        self.icons().find(|(_, icon)| icon.app == app)
    }

    pub fn badge(&self, app: &str) -> Option<(&Manifest, &Badge)> {
        let mut all = self.0.values();
        all.find_map(|m| Some((m, m.badge.iter().find(|b| b.app == app)?)))
    }

    pub fn icons(&self) -> impl Iterator<Item = (&Manifest, &Icon)> {
        self.0
            .values()
            .flat_map(|m| m.icon.iter().map(move |i| (m, i)))
    }
}

/// Where these files are, those of the person before all others
pub fn folders() -> Vec<PathBuf> {
    let shared = byo_kit::types::data_folders().into_iter().rev();
    let all = std::iter::once(byo_kit::folders::config()).chain(shared);
    let mut all: Vec<PathBuf> = all.map(|f| f.join("byo-os/widgets")).collect();
    // Those that aren't installed yet, with `cargo run`
    all.extend(std::env::var_os("CARGO_MANIFEST_DIR").map(|f| PathBuf::from(f).join("widgets")));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ours_are_right() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("widgets");
        let count = std::fs::read_dir(&folder).unwrap().count();
        let all = Manifests::read(&[folder]);
        assert_eq!(all.all().count(), count);
        for manifest in all.all() {
            for widget in &manifest.widget {
                let name = format!("{}.{}", manifest.name, widget.id);
                assert!(all.widget(&name).is_some(), "{name}");
                assert!(!widget.sizes.is_empty(), "{name}");
                assert!(widget.sizes.iter().all(|s| Size::of(s).is_some()), "{name}");
                assert!(
                    !widget.about.is_empty() && !widget.icon.is_empty(),
                    "{name}"
                );
            }
            for icon in &manifest.icon {
                assert_eq!(all.icon(&icon.app).unwrap().1, icon);
            }
        }
    }

    #[test]
    fn who_may_draw_them() {
        let clock = Manifest {
            name: "clock".into(),
            command: "byo-clock".into(),
            app: "org_x_Clock".into(),
            service: "time".into(),
            ..Manifest::default()
        };
        for client in [
            "app-byo-widget-clock",
            "app-byo-widget-clock-2",
            "app-org_x_Clock",
            "time",
        ] {
            assert!(clock.is_provider(client), "{client}");
        }
        for client in [
            "app-byo-widget-clocks",
            "app-widget-clock",
            "byo-widget-clock",
            "app-",
            "",
            "app-byo-widget-clock-x",
        ] {
            assert!(!clock.is_provider(client), "{client}");
        }
        assert!(!Manifest::default().is_provider("app-"));
        let other = Manifest {
            name: "x".into(),
            command: "/bin/x".into(),
            ..Manifest::default()
        };
        assert!(other.is_provider("app-widget-x") && !other.is_provider("app-byo-widget-x"));
    }

    #[test]
    fn sizes_go_around() {
        let widget = Widget {
            sizes: vec!["medium".into(), "small".into()],
            ..Widget::default()
        };
        assert_eq!(widget.next_size(Size::Small), Size::Medium);
        assert_eq!(widget.next_size(Size::Medium), Size::Small);
        assert_eq!(Widget::default().sizes(), [Size::Small]);
    }
}
