//! Menu bars that people have written for apps, in TOML. See `MENUS.md`.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The menu bar of an app
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Bar {
    /// Those of the apps, or patterns with `*`. The name of the file if there are none.
    #[serde(default)]
    pub app_id: Vec<String>,
    /// It is shown even if the app has one of its own.
    #[serde(default)]
    pub replace: bool,
    /// More for the menu that has the name of the app
    #[serde(default)]
    pub app: Vec<Item>,
    #[serde(default)]
    pub menu: Vec<Item>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Item {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub separator: bool,
    /// It is shown, and pressed if there is nothing else to do.
    pub shortcut: Option<String>,
    /// What is pressed, if that is something else
    pub keys: Option<String>,
    /// One of the app, such as `win.save`
    pub action: Option<String>,
    /// Goes to the shell
    pub command: Option<String>,
    /// `close`, `minimize` and other messages for windows
    pub window: Option<String>,
    #[serde(default)]
    pub items: Vec<Item>,
}

impl Item {
    /// What is wrong with it, if there is something.
    fn problem(&self) -> Option<String> {
        let does = [
            &self.shortcut,
            &self.keys,
            &self.action,
            &self.command,
            &self.window,
        ];
        let label = &self.label;
        if self.separator {
            return None;
        }
        if label.is_empty() {
            return Some("an item has no label".into());
        }
        if self.items.is_empty() && does.iter().all(|d| d.is_none()) {
            return Some(format!("“{label}” does nothing"));
        }
        let keys = self.keys.as_ref().or(self.shortcut.as_ref());
        let is_pressed = [&self.action, &self.command, &self.window];
        if is_pressed.iter().all(|a| a.is_none())
            && let Some(keys) = keys
            && self.items.is_empty()
            && crate::keys::parse(keys).is_none()
        {
            return Some(format!("“{label}”: there are no keys “{keys}”"));
        }
        self.items.iter().find_map(Self::problem)
    }
}

/// Whether a name fits a pattern, in which `*` is anything.
fn fits(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((start, rest)) => name.strip_prefix(start).is_some_and(|name| {
            let ends = name.char_indices().map(|(i, _)| i).chain([name.len()]);
            ends.into_iter().any(|i| fits(rest, &name[i..]))
        }),
    }
}

/// All that there are. Those that come first count more.
#[derive(Debug, Default)]
pub struct Bars(Vec<Bar>);

impl Bars {
    pub fn read(folders: &[PathBuf]) -> Self {
        let mut bars = Vec::new();
        for folder in folders {
            let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
            let mut files: Vec<_> = entries.map(|e| e.path()).collect();
            files.retain(|f| f.extension().is_some_and(|e| e == "toml"));
            files.sort();
            for file in files {
                match read(&file) {
                    Ok(bar) => bars.push(bar),
                    Err(e) => tracing::warn!("{}: {e}", file.display()),
                }
            }
        }
        Self(bars)
    }

    pub fn find(&self, app: &str) -> Option<&Bar> {
        let app = app.to_lowercase();
        let is_it = |pattern: &String| fits(&pattern.to_lowercase(), &app);
        self.0.iter().find(|b| b.app_id.iter().any(is_it))
    }
}

fn read(file: &Path) -> Result<Bar, String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let mut bar: Bar = toml::from_str(&text).map_err(|e| e.to_string())?;
    if bar.app_id.is_empty() {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        bar.app_id.push(name.into_owned());
    }
    let problem = bar.app.iter().chain(&bar.menu).find_map(Item::problem);
    problem.map_or(Ok(bar), Err)
}

/// Where the definitions are, those of the person before all others.
pub fn folders() -> Vec<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".config"));
    let config = config.filter(|c| c.is_absolute()).or_else(home);
    let shared = byo_kit::types::data_folders().into_iter().rev();
    let all = config.into_iter().chain(shared);
    let mut all: Vec<PathBuf> = all.map(|f| f.join("byo-os/menus")).collect();
    // Those that aren't installed yet, with `cargo run`
    all.extend(std::env::var_os("CARGO_MANIFEST_DIR").map(|f| PathBuf::from(f).join("menus")));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions() {
        let folder = std::env::temp_dir().join(format!("byo-menus-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let write = |name: &str, text: &str| std::fs::write(folder.join(name), text).unwrap();
        write(
            "org.x.Named.toml",
            "[[menu]]\nlabel = \"File\"\nshortcut = \"Ctrl+N\"",
        );
        write("b.toml", "app-id = [\"org.y.*\"]\nreplace = true");
        write("c.toml", "app-id = [\"z\"]\n[[menu]]\nlabel = \"Nothing\"");
        write(
            "d.toml",
            "app-id = [\"k\"]\n[[menu]]\nlabel = \"A\"\nkeys = \"Ctrl+Hello\"",
        );
        write("e.txt", "nonsense");
        let bars = Bars::read(&[folder.clone(), folder.join("none")]);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(bars.0.len(), 2);
        let named = bars.find("org.x.named").unwrap();
        assert_eq!(named.menu[0].label, "File");
        assert!(bars.find("org.y.App").unwrap().replace);
        assert!(bars.find("z").is_none());
    }

    #[test]
    fn those_that_are_shipped() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("menus");
        for file in std::fs::read_dir(folder).unwrap().flatten() {
            read(&file.path()).unwrap_or_else(|e| panic!("{file:?}: {e}"));
        }
    }

    #[test]
    fn patterns() {
        assert!(fits("a*c*", "abcd") && fits("*", "") && fits("*.b", "a.b"));
        assert!(!fits("a*c", "abcd") && !fits("a", "ab"));
    }
}
