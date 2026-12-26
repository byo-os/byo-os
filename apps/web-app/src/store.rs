//! The apps that were made from websites, as files: what is known about each, its icon, and the `.desktop` file that makes
//! it an app for everyone else.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use byo_webview::url::Url;
use serde_json::{Value, json};

use crate::fetch::Found;
use crate::manifest::{Display, Manifest, Shortcut};

/// What the names of our `.desktop` files begin with
const PREFIX: &str = "org.byo.WebApp.";

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub start: Url,
    pub scope: Url,
    pub display: Display,
    pub theme: Option<u32>,
    pub background: Option<u32>,
    pub shortcuts: Vec<Shortcut>,
}

/// The same address always has the same, and different ones hardly ever.
fn hash(text: &str) -> u64 {
    let step = |hash: u64, byte: u8| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    text.bytes().fold(0xcbf2_9ce4_8422_2325, step)
}

/// A name for files and programs, which has only small letters, digits and `_`
fn id_of(manifest: &Manifest) -> String {
    let host = manifest.start.host();
    let letters = host.strip_prefix("www.").unwrap_or(host).chars();
    let letters = letters.map(|c| if c.is_ascii_alphanumeric() { c } else { '_' });
    let start: String = letters.take(40).collect();
    let hash = hash(&manifest.id);
    format!("{start}_{:08x}", (hash >> 32) as u32 ^ hash as u32)
}

pub fn is_id(id: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
    !id.is_empty() && id.len() < 80 && id.bytes().all(is_fine)
}

fn color(color: Option<u32>) -> Value {
    color.map_or(Value::Null, |c| format!("#{c:06x}").into())
}

impl App {
    /// `name` is what someone wants to call it.
    pub fn new(manifest: &Manifest, name: &str) -> Self {
        Self {
            id: id_of(manifest),
            name: crate::manifest::name(name).unwrap_or_else(|| manifest.name.clone()),
            start: manifest.start.clone(),
            scope: manifest.scope.clone(),
            display: manifest.display,
            theme: manifest.theme,
            background: manifest.background,
            shortcuts: manifest.shortcuts.clone(),
        }
    }

    /// What windows and so on call it
    pub fn app_id(&self) -> String {
        format!("{PREFIX}{}", self.id)
    }

    fn write(&self) -> String {
        let shortcuts = self.shortcuts.iter();
        let shortcuts = shortcuts.map(|s| json!({ "name": s.name, "url": s.url.to_string() }));
        let all = json!({
            "name": self.name,
            "start_url": self.start.to_string(),
            "scope": self.scope.to_string(),
            "display": self.display.name(),
            "theme_color": color(self.theme),
            "background_color": color(self.background),
            "shortcuts": shortcuts.collect::<Vec<Value>>(),
        });
        format!("{all:#}\n")
    }

    /// It is a manifest, too, with all addresses in full.
    fn read(id: &str, data: &[u8]) -> Option<Self> {
        let all: Value = serde_json::from_slice(data).ok()?;
        let start = Url::parse(all["start_url"].as_str()?)?;
        let manifest = Manifest::parse(data, &start, &start)?;
        let mut app = Self::new(&manifest, &manifest.name);
        id.clone_into(&mut app.id);
        Some(app)
    }

    /// The `.desktop` file, for `byo-apps`
    fn entry(&self, icon: Option<&Path>) -> String {
        let mut out = String::from("[Desktop Entry]\nType=Application\n");
        let mut line = |key: &str, value: &str| {
            out.push_str(&format!("{key}={}\n", escaped(value)));
        };
        line("Name", &self.name);
        line("Comment", &format!("From {}", self.start.host()));
        line("Keywords", "web;");
        line(
            "Icon",
            &icon.map_or("web-browser".into(), |i| i.to_string_lossy()),
        );
        line("Exec", &format!("byo-web-app {}", self.id));
        line("Categories", "Network;");
        line("StartupWMClass", &self.app_id());
        line("X-BYO-Protocol", "true");
        line("OnlyShowIn", "BYO;");
        if !self.shortcuts.is_empty() {
            let ids = (0..self.shortcuts.len()).map(|i| format!("go-{i};"));
            line("Actions", &ids.collect::<String>());
        }
        for (i, shortcut) in self.shortcuts.iter().enumerate() {
            out.push_str(&format!("\n[Desktop Action go-{i}]\n"));
            out.push_str(&format!("Name={}\n", escaped(&shortcut.name)));
            out.push_str(&format!("Exec=byo-web-app {} go-{i}\n", self.id));
        }
        out
    }
}

/// A value in a `.desktop` file. A line break in it would be a line of its own.
fn escaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Others never see half of a file.
fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    let mut file = std::fs::File::create(&new)?;
    file.write_all(data)?;
    file.sync_all()?;
    std::fs::rename(new, path)
}

/// Where all of them are
#[derive(Debug, Clone)]
pub struct Store {
    /// Where the folders of programs are
    data: PathBuf,
}

impl Store {
    pub fn new(data: PathBuf) -> Self {
        Self { data }
    }

    /// That of the user
    pub fn of_user() -> Self {
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        let data = data.filter(|d| d.is_absolute());
        Self::new(data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share")))
    }

    fn folder(&self, id: &str) -> PathBuf {
        self.data.join("byo-os/web-apps").join(id)
    }

    fn entry(&self, id: &str) -> PathBuf {
        let name = format!("{PREFIX}{id}.desktop");
        self.data.join("applications").join(name)
    }

    pub fn load(&self, id: &str) -> Option<App> {
        if !is_id(id) {
            return None;
        }
        let data = std::fs::read(self.folder(id).join("app.json")).ok()?;
        App::read(id, &data)
    }

    /// The one that was made from this before
    pub fn of(&self, manifest: &Manifest) -> Option<App> {
        self.load(&id_of(manifest))
    }

    /// Make an app, or replace the one that is there.
    pub fn install(&self, found: &Found, name: &str) -> io::Result<App> {
        let app = App::new(&found.manifest, name);
        let folder = self.folder(&app.id);
        std::fs::create_dir_all(&folder)?;
        write(&folder.join("app.json"), app.write().as_bytes())?;
        let icon = folder.join("icon.png");
        let icon = match &found.icon {
            Some(data) => {
                write(&icon, data)?;
                Some(icon)
            }
            None => None,
        };
        // This is what others see, so the rest has to be there.
        let entry = self.entry(&app.id);
        entry.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        write(&entry, app.entry(icon.as_deref()).as_bytes())?;
        Ok(app)
    }

    /// Only what makes it an app. What it has stored is the business of the `web-view`.
    pub fn remove(&self, id: &str) -> io::Result<()> {
        if !is_id(id) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let is_fine = |result: io::Result<()>| match result {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
        is_fine(std::fs::remove_file(self.entry(id)))?;
        is_fine(std::fs::remove_dir_all(self.folder(id)))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::fetch::plain;

    /// A folder that is gone in the end
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("byo-web-app-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn found() -> Found {
        let page = Url::parse("https://www.a.org/notes/").unwrap();
        let mut manifest = plain(&page, "Notes");
        manifest.scope = page.clone();
        manifest.theme = Some(0x00_1020);
        manifest.shortcuts = vec![Shortcut {
            name: "New\\note".into(),
            url: Url::parse("https://www.a.org/notes/new").unwrap(),
        }];
        Found {
            manifest,
            is_app: true,
            icon: Some(vec![1, 2, 3]),
        }
    }

    #[test]
    fn an_app_comes_and_goes() {
        let folder = Folder::new("store");
        let store = Store::new(folder.0.clone());
        let found = found();
        assert_eq!(store.of(&found.manifest), None);
        let app = store.install(&found, " My\nnotes ").unwrap();
        assert_eq!(app.name, "My notes");
        assert!(app.id.starts_with("a_org_") && is_id(&app.id), "{}", app.id);
        assert_eq!(store.load(&app.id).as_ref(), Some(&app));
        assert_eq!(store.of(&found.manifest).as_ref(), Some(&app));

        let entry = std::fs::read_to_string(store.entry(&app.id)).unwrap();
        for line in [
            "Name=My notes".to_owned(),
            format!("Exec=byo-web-app {}", app.id),
            format!("StartupWMClass=org.byo.WebApp.{}", app.id),
            "X-BYO-Protocol=true".into(),
            "Actions=go-0;".into(),
            "[Desktop Action go-0]".into(),
            "Name=New\\\\note".into(),
            format!("Exec=byo-web-app {} go-0", app.id),
        ] {
            assert!(entry.lines().any(|l| l == line), "{line} in {entry}");
        }
        let icon = entry.lines().find_map(|l| l.strip_prefix("Icon=")).unwrap();
        assert_eq!(std::fs::read(icon).unwrap(), [1, 2, 3]);

        store.remove(&app.id).unwrap();
        assert!(!store.entry(&app.id).exists() && store.load(&app.id).is_none());
        // It is gone already.
        store.remove(&app.id).unwrap();
    }

    #[test]
    fn names_cant_be_more_than_names() {
        assert_eq!(escaped("a\nExec=rm\u{7}\\"), "a\\nExec=rm\\\\");
        let store = Store::new("/nowhere".into());
        for id in ["", "..", "../x", "a/b", "A", "a.b"] {
            assert!(!is_id(id) && store.load(id).is_none());
            assert!(store.remove(id).is_err());
        }
        // Two apps of one website have different ones.
        let page = |path: &str| Url::parse(&format!("https://a.org/{path}")).unwrap();
        let id = |path: &str| id_of(&plain(&page(path), ""));
        assert_ne!(id("a/"), id("b/"));
        assert_eq!(id("a/"), id("a/"));
    }
}
