//! The apps that were made from websites, as files: what is known about each, its icon, and the `.desktop` file that makes
//! it an app for everyone else.

use byo_kit::tr;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use byo_kit::files::{store, write};
use byo_webview::url::Url;
use serde_json::{Value, json};

use crate::fetch::Found;
use crate::handlers::Handlers;
use crate::manifest::{Display, Manifest, OVERLAY, Shortcut};

/// What the names of our `.desktop` files begin with
const PREFIX: &str = "org.byo.WebApp.";
/// How long a manifest isn't asked for again, in seconds
const DAY: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub id: String,
    /// What someone calls it
    pub name: String,
    /// What the website called it when that was last looked at
    pub said_name: String,
    pub start: Url,
    pub scope: Url,
    pub display: Display,
    pub is_overlay: bool,
    pub theme: Option<u32>,
    /// The one while everything is dark, if there is one for that
    pub theme_dark: Option<u32>,
    pub background: Option<u32>,
    pub shortcuts: Vec<Shortcut>,
    pub handlers: Handlers,
}

/// What an app remembers apart from what it is
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Memory {
    /// When its website was last asked for changes, in seconds since 1970
    checked: u64,
    /// A name and an icon that someone didn't want
    refused: Option<u64>,
    /// Someone doesn't want to be asked whether the website gets what is opened with it.
    pub may_open: bool,
    /// Whether someone wants buttons to go back and so on, if not what the website says
    pub navigation: Option<bool>,
    /// The same for a page that fills the window
    pub hides_title: Option<bool>,
}

/// What a website wants to change that someone has to agree to
#[derive(Debug, Clone, PartialEq)]
pub struct Wish {
    pub name: Option<String>,
    pub icon: Option<Vec<u8>>,
}

impl Wish {
    fn hash(&self) -> u64 {
        let icon = self.icon.iter().flatten().map(|b| format!("{b:02x}"));
        let name = self.name.as_deref().unwrap_or_default();
        hash(&format!("{name}\n{}", icon.collect::<String>()))
    }
}

pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |n| n.as_secs())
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
            said_name: manifest.name.clone(),
            start: manifest.start.clone(),
            scope: manifest.scope.clone(),
            display: manifest.display,
            is_overlay: manifest.is_overlay,
            theme: manifest.theme,
            theme_dark: manifest.theme_dark,
            background: manifest.background,
            shortcuts: manifest.shortcuts.clone(),
            handlers: manifest.handlers.clone(),
        }
    }

    /// Whether an address belongs to it
    pub fn has(&self, url: &str) -> bool {
        Url::parse(url).is_some_and(|url| url.is_within(&self.scope))
    }

    /// What windows and so on call it
    pub fn app_id(&self) -> String {
        format!("{PREFIX}{}", self.id)
    }

    fn write(&self) -> String {
        let shortcuts = self.shortcuts.iter();
        let shortcuts = shortcuts.map(|s| json!({ "name": s.name, "url": s.url.to_string() }));
        let mut all = json!({
            "name": self.name,
            "said_name": self.said_name,
            "start_url": self.start.to_string(),
            "scope": self.scope.to_string(),
            "display": self.display.name(),
            "theme_color": color(self.theme),
            "theme_color_dark": color(self.theme_dark),
            "background_color": color(self.background),
            "shortcuts": shortcuts.collect::<Vec<Value>>(),
        });
        if self.is_overlay {
            all["display_override"] = json!([OVERLAY]);
        }
        for (key, value) in self.handlers.write() {
            all[key] = value;
        }
        format!("{all:#}\n")
    }

    /// It is a manifest, too, with all addresses in full.
    fn read(id: &str, data: &[u8]) -> Option<Self> {
        let all: Value = serde_json::from_slice(data).ok()?;
        let start = Url::parse(all["start_url"].as_str()?)?;
        let manifest = Manifest::parse(data, &start, &start)?;
        let mut app = Self::new(&manifest, &manifest.name);
        id.clone_into(&mut app.id);
        if let Some(name) = all["said_name"].as_str().and_then(crate::manifest::name) {
            app.said_name = name;
        }
        // Manifests of websites have no such thing.
        app.theme_dark = all["theme_color_dark"]
            .as_str()
            .and_then(crate::manifest::color);
        Some(app)
    }

    /// The `.desktop` file, for `byo-apps`
    fn entry(&self, icon: Option<&Path>) -> String {
        let mut out = String::from("[Desktop Entry]\nType=Application\n");
        let mut line = |key: &str, value: &str| {
            out.push_str(&format!("{key}={}\n", escaped(value)));
        };
        line("Name", &self.name);
        line("Comment", &tr!("From {site}", site = self.start.host()));
        line("Keywords", "web;");
        line(
            "Icon",
            &icon.map_or("web-browser".into(), |i| i.to_string_lossy()),
        );
        let types = self.handlers.types();
        match types.is_empty() {
            true => line("Exec", &format!("byo-web-app {}", self.id)),
            false => line("Exec", &format!("byo-web-app {} --open %U", self.id)),
        }
        // They have only letters that mean nothing here, see `handlers.rs`.
        let list = |words: &[String]| words.iter().map(|w| format!("{w};")).collect::<String>();
        if !types.is_empty() {
            line("MimeType", &list(&types));
        }
        if let Some(share) = &self.handlers.share {
            line("X-BYO-Share", &list(&share.takes()));
        }
        line("Categories", "Network;");
        line("StartupWMClass", &self.app_id());
        line("X-BYO-Protocol", "true");
        // Others are better to open something with, if nobody has chosen one.
        line("X-BYO-Web", "true");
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
        Self::new(byo_kit::folders::data())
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
        self.save(&app, found.icon.as_deref())?;
        let memory = Memory {
            checked: now(),
            ..self.memory(&app.id)
        };
        self.remember(&app.id, &memory);
        Ok(app)
    }

    /// Without another icon, the one that is there stays.
    fn save(&self, app: &App, icon: Option<&[u8]>) -> io::Result<()> {
        let folder = self.folder(&app.id);
        std::fs::create_dir_all(&folder)?;
        write(&folder.join("app.json"), app.write())?;
        let path = folder.join("icon.png");
        if let Some(data) = icon {
            write(&path, data)?;
        }
        let path = Some(path).filter(|p| p.exists());
        // This is what others see, so the rest has to be there.
        let entry = self.entry(&app.id);
        entry.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        let content = app.entry(path.as_deref());
        if std::fs::read_to_string(&entry).is_ok_and(|old| old == content) {
            return Ok(());
        }
        write(&entry, content)
    }

    // What an app remembers

    pub fn memory(&self, id: &str) -> Memory {
        let data = std::fs::read(self.folder(id).join("memory.json")).unwrap_or_default();
        let all: Value = serde_json::from_slice(&data).unwrap_or_default();
        Memory {
            checked: all["checked"].as_u64().unwrap_or(0),
            refused: all["refused"].as_u64(),
            may_open: all["may_open"].as_bool().unwrap_or(false),
            navigation: all["navigation"].as_bool(),
            hides_title: all["hides_title"].as_bool(),
        }
    }

    /// It isn't bad if that doesn't work, as it only means to be asked again.
    pub fn remember(&self, id: &str, memory: &Memory) {
        let all = json!({
            "checked": memory.checked,
            "refused": memory.refused,
            "may_open": memory.may_open,
            "navigation": memory.navigation,
            "hides_title": memory.hides_title,
        });
        if let Err(error) = store(&self.folder(id).join("memory.json"), format!("{all:#}\n")) {
            tracing::warn!("can't write what the app remembers: {error}");
        }
    }

    // Changes on the website

    /// Whether its website should be asked for changes now. The next time is in a day.
    pub fn wants_check(&self, id: &str, now: u64) -> bool {
        let memory = self.memory(id);
        // The clock may have been wrong.
        let is_new = memory.checked <= now && now - memory.checked < DAY;
        if !is_new {
            let checked = now;
            self.remember(id, &Memory { checked, ..memory });
        }
        !is_new
    }

    /// What a website says now about an app that is there. Shortcuts, colors and what it can open change at once. Nobody
    /// should take the app for another one, so its name and icon stay, and are in the wish.
    pub fn update(&self, app: &App, found: &Found) -> io::Result<(App, Option<Wish>)> {
        let manifest = &found.manifest;
        // It may ask to log in now, or be another app.
        if !found.is_app || id_of(manifest) != app.id {
            return Ok((app.clone(), None));
        }
        let mut new = App::new(manifest, &app.name);
        new.said_name.clone_from(&app.said_name);
        let has_own_name = app.name != app.said_name;
        if has_own_name {
            // Someone has chosen another one, which is better than both.
            new.said_name.clone_from(&manifest.name);
        }
        if new != *app {
            self.save(&new, None)?;
        }
        let old = std::fs::read(self.folder(&app.id).join("icon.png")).ok();
        let name = Some(&manifest.name).filter(|n| !has_own_name && **n != app.said_name);
        let wish = Wish {
            name: name.cloned(),
            icon: found.icon.clone().filter(|_| found.icon != old),
        };
        let is_known = self.memory(&app.id).refused == Some(wish.hash());
        let is_empty = wish.name.is_none() && wish.icon.is_none();
        Ok((new, Some(wish).filter(|_| !is_known && !is_empty)))
    }

    /// Someone has agreed.
    pub fn accept(&self, app: &App, wish: &Wish) -> io::Result<App> {
        let mut new = app.clone();
        if let Some(name) = &wish.name {
            new.name.clone_from(name);
            new.said_name.clone_from(name);
        }
        self.save(&new, wish.icon.as_deref())?;
        Ok(new)
    }

    /// Someone hasn't, and isn't asked for the same again.
    pub fn refuse(&self, id: &str, wish: &Wish) {
        let refused = Some(wish.hash());
        let memory = self.memory(id);
        self.remember(id, &Memory { refused, ..memory });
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
        manifest.display = Display::Standalone;
        manifest.theme = Some(0x00_1020);
        manifest.shortcuts = vec![Shortcut {
            name: "New\\note".into(),
            url: Url::parse("https://www.a.org/notes/new").unwrap(),
        }];
        let all = json!({
            "file_handlers": [{ "action": "open", "accept": { "text/plain": [".txt"] } }],
            "protocol_handlers": [{ "protocol": "web+note", "url": "?n=%s" }],
            "share_target": {
                "action": "share", "method": "POST", "enctype": "multipart/form-data",
                "params": { "text": "t", "files": [{ "name": "f", "accept": ["image/*"] }] },
            },
        });
        manifest.handlers = Handlers::read(&all, |text| page.join(text));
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
            format!("Exec=byo-web-app {} --open %U", app.id),
            "MimeType=text/plain;x-scheme-handler/web+note;".into(),
            "X-BYO-Share=text/plain;image/*;".into(),
            "X-BYO-Web=true".into(),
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
    fn an_app_that_changes() {
        let folder = Folder::new("changes");
        let store = Store::new(folder.0.clone());
        let mut found = found();
        let app = store.install(&found, "Notes").unwrap();
        assert!(!store.wants_check(&app.id, now()));
        assert!(store.wants_check(&app.id, now() + DAY + 5));
        // Only once a day, also if the clock goes back.
        assert!(!store.wants_check(&app.id, now() + DAY + 10));
        assert!(store.wants_check(&app.id, now()));

        assert_eq!(store.update(&app, &found).unwrap(), (app.clone(), None));
        found.manifest.theme = Some(0x11_2233);
        found.manifest.theme_dark = Some(0x00_0011);
        found.manifest.is_overlay = true;
        found.manifest.handlers = Handlers::default();
        let (app, wish) = store.update(&app, &found).unwrap();
        assert_eq!((app.theme, wish), (Some(0x11_2233), None));
        assert_eq!(app.theme_dark, Some(0x00_0011));
        assert_eq!(store.load(&app.id).as_ref(), Some(&app));
        assert!(app.is_overlay);
        // What someone has chosen stays.
        let memory = Memory {
            navigation: Some(true),
            hides_title: Some(false),
            ..store.memory(&app.id)
        };
        store.remember(&app.id, &memory);
        assert_eq!(store.memory(&app.id), memory);
        let entry = std::fs::read_to_string(store.entry(&app.id)).unwrap();
        assert!(!entry.contains("MimeType") && !entry.contains("--open"));
        assert!(entry.contains("icon.png"));

        // A name and an icon have to be agreed to.
        found.manifest.name = "My Bank".into();
        found.icon = Some(vec![4]);
        let (same, wish) = store.update(&app, &found).unwrap();
        assert_eq!(same, app);
        let wish = wish.unwrap();
        assert_eq!(wish.name.as_deref(), Some("My Bank"));
        assert_eq!(wish.icon, Some(vec![4]));
        assert_eq!(store.load(&app.id).unwrap().name, "Notes");
        store.refuse(&app.id, &wish);
        assert_eq!(store.update(&app, &found).unwrap().1, None);
        let app = store.accept(&app, &wish).unwrap();
        assert_eq!(store.load(&app.id), Some(app.clone()));
        assert_eq!(app.name, "My Bank");
        assert_eq!(store.update(&app, &found).unwrap(), (app.clone(), None));

        // Without a manifest, or as another app, nothing changes.
        found.manifest.theme = None;
        found.is_app = false;
        assert_eq!(store.update(&app, &found).unwrap(), (app.clone(), None));
        found.is_app = true;
        found.manifest.id = "https://www.a.org/other".into();
        assert_eq!(store.update(&app, &found).unwrap(), (app, None));
    }

    #[test]
    fn a_name_that_someone_has_chosen_stays() {
        let folder = Folder::new("chosen");
        let store = Store::new(folder.0.clone());
        let mut found = found();
        let app = store.install(&found, "Mine").unwrap();
        found.manifest.name = "Another".into();
        let (app, wish) = store.update(&app, &found).unwrap();
        assert_eq!((app.name.as_str(), wish), ("Mine", None));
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
