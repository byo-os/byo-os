//! A small extension of ours in the engine, which gives pages the [style sheet](crate::style) of the desktop.
//!
//! The engine has no message for user styles, but it takes them from extensions. This one isn't in private pages.
//!
//! It also says where pages are scrolled to and what is selected in them, see [`sight`](crate::sight), and gives pages what
//! installed apps can do and the engine doesn't know, see [`Role`] and [`bridge`](crate::bridge).

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::bridge::{self, Bridge};
use crate::theme::Look;
use crate::url::Url;

const MANIFEST: &str = include_str!("../extension/manifest.json");
const FILES: [(&str, &str); 7] = [
    ("background.js", include_str!("../extension/background.js")),
    ("relay.js", include_str!("../extension/relay.js")),
    ("bridge.js", include_str!("../extension/bridge.js")),
    ("app.js", include_str!("../extension/app.js")),
    ("titlebar.js", include_str!("../extension/titlebar.js")),
    ("offer.js", include_str!("../extension/offer.js")),
    ("sight.js", include_str!("../extension/sight.js")),
];

/// What a sheet begins with if we draw the scroll bar of a page, and what takes away that of the engine
pub const OURS: &str = "/* Scroll bars by BYO/OS */\n";
const NO_BARS: &str = ":root{scrollbar-width:none!important}";

/// The key in the manifest. Nobody has to press it, and pages still get it: the engine only looks at keys of extensions
/// if it is told about them, and this is how it hears that there is another style sheet.
pub const SIGNAL: &str = "Ctrl+Shift+F12";

/// What pages can do apart from being drawn, see “Apps from websites” in `WEBVIEW.md`
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Role {
    /// Nothing else
    #[default]
    Plain,
    /// Those of the browser can offer to be installed.
    Browser,
    /// Those of an installed app have badges and so on, as far as they are within it.
    App { scope: Url, display: String },
}

impl Role {
    /// Which pages get scripts of ours. A `*` in a scope would fit more, but only on the same website, and what a page
    /// says is only heard if it is within the scope.
    fn pages(&self) -> Vec<String> {
        match self {
            Self::Plain => Vec::new(),
            Self::Browser => ["https://*/*", "http://localhost/*", "http://127.0.0.1/*"]
                .map(str::to_owned)
                .to_vec(),
            Self::App { scope, .. } => vec![format!("{scope}*")],
        }
    }

    fn manifest(&self) -> String {
        let mut all: Value = serde_json::from_str(MANIFEST).unwrap_or_default();
        let files: &[&str] = match self {
            Self::Plain => &[],
            Self::Browser => &["offer.js"],
            // The second one adds to what the first one has made.
            Self::App { .. } => &["app.js", "titlebar.js"],
        };
        // The engine starts our program only for this name.
        all["browser_specific_settings"] = json!({ "gecko": { "id": bridge::EXTENSION } });
        all["permissions"] = json!(["scripting", "nativeMessaging"]);
        all["background"] = json!({ "scripts": ["background.js", "relay.js"] });
        // This one is in all pages, as it says nothing to them. Those that an app has made have no address.
        let mut scripts = vec![json!({
            "matches": ["<all_urls>"],
            "match_about_blank": true,
            "match_origin_as_fallback": true,
            "js": ["sight.js"],
            "run_at": "document_start",
            "world": "ISOLATED",
        })];
        if !files.is_empty() {
            let more = [("ISOLATED", &["bridge.js"][..]), ("MAIN", files)];
            scripts.extend(more.map(|(world, files)| {
                json!({
                    "matches": self.pages(),
                    "js": files,
                    "run_at": "document_start",
                    "world": world,
                })
            }));
        }
        all["content_scripts"] = Value::from(scripts);
        format!("{all:#}\n")
    }

    /// A script with what it has to know
    fn script(&self, content: &str) -> String {
        let (role, display) = match self {
            Self::Plain => ("plain", ""),
            Self::Browser => ("browser", ""),
            Self::App { display, .. } => ("app", display.as_str()),
        };
        // This is put into a script, so it can only be one of ours.
        let known = ["fullscreen", "minimal-ui", "standalone"];
        let display = known.into_iter().find(|k| *k == display);
        content
            .replace("@ROLE@", role)
            .replace("@DISPLAY@", display.unwrap_or("standalone"))
    }
}

/// Where it is. The engine knows it by its folder, so that has to stay the same for a profile.
#[derive(Debug)]
pub struct Extension {
    folder: PathBuf,
    /// What pages say to us through it, if they can
    pub bridge: Option<Bridge>,
}

impl Extension {
    /// Writes it into the folder of a profile, before the engine starts.
    pub fn write(profile: &Path, sheet: &str, role: &Role) -> io::Result<Self> {
        let folder = profile.join("byo-extension");
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("manifest.json"), role.manifest())?;
        for (name, content) in FILES {
            std::fs::write(folder.join(name), role.script(content))?;
        }
        let extension = Self {
            folder,
            bridge: None,
        };
        extension.set_sheet(sheet)?;
        Ok(extension)
    }

    /// The same for what the desktop looks like. Pages can do without it. What they say to us goes to `tell`, unless their
    /// role is none.
    pub fn try_write(
        profile: &Path,
        look: &Look,
        role: &Role,
        tell: impl FnMut(bridge::News) + Send + 'static,
    ) -> Option<Self> {
        let mut extension = Self::write(profile, &look.sheet(), role)
            .map_err(|error| tracing::warn!("pages can't look like the desktop: {error}"))
            .ok()?;
        extension.bridge = Bridge::open(tell)
            .map_err(|error| tracing::warn!("pages can't talk to the desktop: {error}"))
            .ok();
        Some(extension)
    }

    /// The engine never sees half of it.
    pub fn set_sheet(&self, sheet: &str) -> io::Result<()> {
        // The engine only notices that the page itself has no bar if it is so from the beginning.
        let bars = if sheet.starts_with(OURS) { NO_BARS } else { "" };
        byo_kit::files::store(&self.folder.join("bars.css"), bars)?;
        byo_kit::files::store(&self.folder.join("style.css"), sheet)
    }

    pub fn argument(&self) -> String {
        format!("--load-extension={}", self.folder.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_written_and_changed() {
        let profile = std::env::temp_dir().join(format!("byo-extension-{}", std::process::id()));
        let extension = Extension::write(&profile, "a{}", &Role::Plain).unwrap();
        extension.set_sheet("b{}").unwrap();
        let folder = profile.join("byo-extension");
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
        assert_eq!(read("style.css"), "b{}");
        assert!(read("manifest.json").contains(SIGNAL));
        // Nothing of ours is where the page could see it.
        assert!(!read("manifest.json").contains("MAIN"));
        assert!(read("sight.js").contains("name: \"sight\""));
        assert!(extension.argument().ends_with("/byo-extension"));
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn it_is_never_in_private_pages() {
        let scope = Url::parse("https://a.org/notes/").unwrap();
        let app = Role::App {
            scope,
            display: "minimal-ui".into(),
        };
        for role in [Role::Plain, Role::Browser, app] {
            let manifest: Value = serde_json::from_str(&role.manifest()).unwrap();
            assert_eq!(manifest["incognito"], "not_allowed");
        }
    }

    #[test]
    fn an_app_has_scripts_only_in_its_scope() {
        let app = |display: &str| Role::App {
            scope: Url::parse("https://a.org:8443/notes/").unwrap(),
            display: display.into(),
        };
        let manifest: Value = serde_json::from_str(&app("fullscreen").manifest()).unwrap();
        let scripts = manifest["content_scripts"].as_array().unwrap();
        assert_eq!(scripts.len(), 3);
        assert_eq!(scripts[0]["js"], json!(["sight.js"]));
        for script in &scripts[1..] {
            assert_eq!(script["matches"], json!(["https://a.org:8443/notes/*"]));
            // Only at the top, which is what the engine does if nothing is said about it
            assert!(script.get("all_frames").is_none());
        }
        assert_eq!(scripts[2]["js"], json!(["app.js", "titlebar.js"]));
        assert_eq!(app("fullscreen").script("\"@DISPLAY@\""), "\"fullscreen\"");
        assert_eq!(app("\";x").script("\"@DISPLAY@\""), "\"standalone\"");
        assert!(!Role::Browser.manifest().contains("app.js"));
        let bridge = Role::Browser.script(FILES[2].1);
        assert!(bridge.contains("\"browser\" === \"app\""));
    }
}
