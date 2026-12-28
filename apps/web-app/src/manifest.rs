//! What a website says about itself as an app, as in <https://www.w3.org/TR/appmanifest/>.
//!
//! All of it is from a stranger. So what doesn't fit is left out, and addresses have to belong to the same website.

use byo_kit::out::clean;
use byo_webview::url::Url;
use serde_json::Value;

use crate::handlers::Handlers;

/// How long a name can be
const LONGEST_NAME: usize = 60;
/// How many shortcuts there are at most
const SHORTCUTS: usize = 8;

/// How much of a browser is around it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Display {
    Fullscreen,
    Standalone,
    /// With buttons to go back and to load it again. Also for a website that says nothing, or that it is for a browser, as
    /// it may have no way back of its own.
    #[default]
    MinimalUi,
}

impl Display {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fullscreen => "fullscreen",
            Self::Standalone => "standalone",
            Self::MinimalUi => "minimal-ui",
        }
    }

    pub fn of(name: &str) -> Option<Self> {
        let all = [Self::Fullscreen, Self::Standalone, Self::MinimalUi];
        all.into_iter().find(|d| d.name() == name)
    }
}

/// What `display_override` calls a page that is below the buttons of its window
pub const OVERLAY: &str = "window-controls-overlay";

#[derive(Debug, Clone, PartialEq)]
pub struct Icon {
    pub url: Url,
    /// Its longest side. 0 if it isn't known, and [`u32::MAX`] if it can be of any size.
    pub size: u32,
    /// It fills its square, and has nothing important near the edge, so that it can be cut to a shape.
    pub is_maskable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
    pub name: String,
    pub url: Url,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub name: String,
    /// What makes it the same app as one before
    pub id: String,
    pub start: Url,
    pub scope: Url,
    pub display: Display,
    /// It is made to fill the window, with our buttons on top of it.
    pub is_overlay: bool,
    /// Red, green and blue
    pub theme: Option<u32>,
    /// The one while everything is dark, which only pages can say
    pub theme_dark: Option<u32>,
    pub background: Option<u32>,
    /// The best one first
    pub icons: Vec<Icon>,
    pub shortcuts: Vec<Shortcut>,
    pub handlers: Handlers,
}

/// `#rgb`, `#rrggbb` and `#rrggbbaa`. There are more ways to write a color, but few use them here.
pub fn color(text: &str) -> Option<u32> {
    let digits = text.trim().strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digits: String = match digits.len() {
        3 | 4 => digits.chars().take(3).flat_map(|c| [c, c]).collect(),
        6 | 8 => digits[..6].to_owned(),
        _ => return None,
    };
    u32::from_str_radix(&digits, 16).ok()
}

/// A name on one line
pub fn name(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    Some(clean(&words.join(" "), LONGEST_NAME)).filter(|n| !n.trim().is_empty())
}

/// The largest of `48x48 96x96`
pub fn largest(sizes: &str) -> u32 {
    let side = |size: &str| -> Option<u32> {
        if size.eq_ignore_ascii_case("any") {
            return Some(u32::MAX);
        }
        let (width, height) = size.split_once(['x', 'X'])?;
        Some(width.parse::<u32>().ok()?.max(height.parse().ok()?))
    };
    sizes.split_whitespace().filter_map(side).max().unwrap_or(0)
}

/// Put those first that look best at `size`: the next larger one, or else the largest. Those that can be cut to our shape
/// are better than others that are as large.
pub fn sort(icons: &mut [Icon], size: u32) {
    icons.sort_by_key(|icon| {
        let is_large = icon.size >= size;
        let distance = if is_large {
            icon.size
        } else {
            u32::MAX - icon.size
        };
        (!is_large, !icon.is_maskable, distance)
    });
}

fn icons(list: &Value, base: &Url) -> Vec<Icon> {
    let icon = |icon: &Value| {
        let text = |name: &str| icon[name].as_str().unwrap_or_default();
        let purposes: Vec<&str> = text("purpose").split_whitespace().collect();
        // One that is only `monochrome` is for something else.
        let is_for = |name: &str| purposes.contains(&name);
        if !purposes.is_empty() && !is_for("any") && !is_for("maskable") {
            return None;
        }
        Some(Icon {
            url: base.join(icon["src"].as_str()?)?,
            size: largest(text("sizes")),
            is_maskable: is_for("maskable"),
        })
    };
    let list = list.as_array().into_iter().flatten();
    list.take(64).filter_map(icon).collect()
}

impl Manifest {
    /// `url` is where the manifest is, and `page` the one that has named it. `None` if it is none at all, or if there is no
    /// name in it.
    pub fn parse(data: &[u8], url: &Url, page: &Url) -> Option<Self> {
        let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
        let all: Value = serde_json::from_slice(data).ok()?;
        all.as_object()?;
        let text = |key: &str| all[key].as_str().unwrap_or_default();
        // The manifest may be somewhere else, but what it is about may not.
        let own = |url: Option<Url>| url.filter(|u| u.has_same_origin(page));

        let start = own(url
            .join(text("start_url"))
            .filter(|_| !text("start_url").is_empty()));
        let start = start.unwrap_or_else(|| page.clone());
        let scope = own(url
            .join(text("scope"))
            .filter(|_| !text("scope").is_empty()));
        // One that the start isn't in is ignored.
        let scope = scope.filter(|scope| start.is_within(scope));
        let scope = scope.unwrap_or_else(|| start.beside());
        let id = match text("id") {
            "" => start.to_string(),
            id => own(start.join("/").and_then(|root| root.join(id)))
                .unwrap_or_else(|| start.clone())
                .to_string(),
        };
        let first = all["display_override"].as_array().into_iter().flatten();
        let mut first = first.filter_map(Value::as_str);
        let mut displays = first.clone().chain([text("display")]);
        // Only the first one that we know counts.
        let is_known =
            |name: &&str| [OVERLAY, "browser"].contains(name) || Display::of(name).is_some();
        let is_overlay = first.find(is_known) == Some(OVERLAY);
        let shortcut = |shortcut: &Value| {
            let url = own(url.join(shortcut["url"].as_str()?))?;
            Some(Shortcut {
                name: name(shortcut["name"].as_str()?)?,
                url: Some(url).filter(|u| u.is_within(&scope))?,
            })
        };
        let shortcuts = all["shortcuts"].as_array().into_iter().flatten();
        let shortcuts = shortcuts.filter_map(shortcut).take(SHORTCUTS).collect();
        let inside = |text: &str| own(url.join(text)).filter(|u| u.is_within(&scope));
        let handlers = Handlers::read(&all, inside);
        Some(Self {
            // The long one is for everything here: there is space for it.
            name: name(text("name")).or_else(|| name(text("short_name")))?,
            id,
            display: displays.find_map(Display::of).unwrap_or_default(),
            is_overlay,
            theme: color(text("theme_color")),
            theme_dark: None,
            background: color(text("background_color")),
            icons: icons(&all["icons"], url),
            shortcuts,
            handlers,
            start,
            scope,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn parse(text: &str) -> Option<Manifest> {
        let manifest = url("https://a.org/static/app.webmanifest");
        Manifest::parse(
            text.as_bytes(),
            &manifest,
            &url("https://a.org/notes/list?x=1"),
        )
    }

    #[test]
    fn a_complete_one() {
        let text = r##"{
            "name": "  My\nNotes ", "short_name": "Notes", "id": "notes",
            "start_url": "/notes/?source=app", "scope": "/notes/", "display": "browser",
            "display_override": ["window-controls-overlay", "minimal-ui"],
            "theme_color": "#1af", "background_color": "#11223344",
            "icons": [
                {"src": "small.png", "sizes": "48x48"},
                {"src": "mask.png", "sizes": "192x192 512x512", "purpose": "maskable"},
                {"src": "https://cdn.org/any.svg", "sizes": "any"},
                {"src": "mono.svg", "sizes": "any", "purpose": "monochrome"},
                {"src": "javascript:x"}, 5
            ],
            "shortcuts": [
                {"name": "New note", "url": "/notes/new"},
                {"name": "Elsewhere", "url": "/other"},
                {"name": "Bad", "url": "https://b.org/notes/"},
                {"url": "/notes/unnamed"}
            ],
            "file_handlers": [{"action": "/notes/open", "accept": {"text/plain": ".txt"}}],
            "protocol_handlers": [{"protocol": "web+note", "url": "/notes/?n=%s"}],
            "share_target": {"action": "/other", "params": {"text": "t"}}
        }"##;
        let mut app = parse(text).unwrap();
        assert_eq!(app.name, "My Notes");
        assert_eq!(app.id, "https://a.org/notes");
        assert_eq!(app.start, url("https://a.org/notes/?source=app"));
        assert_eq!(app.scope, url("https://a.org/notes/"));
        assert_eq!(app.display, Display::MinimalUi);
        assert!(app.is_overlay);
        assert_eq!(
            (app.theme, app.background),
            (Some(0x11_aaff), Some(0x11_2233))
        );
        let names: Vec<&str> = app.shortcuts.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["New note"]);
        assert_eq!(
            app.handlers.types(),
            ["text/plain", "x-scheme-handler/web+note"]
        );
        assert_eq!(app.handlers.share, None);
        assert_eq!(app.icons.len(), 3);
        sort(&mut app.icons, 256);
        let all: Vec<String> = app.icons.iter().map(|i| i.url.to_string()).collect();
        assert_eq!(
            all,
            [
                "https://a.org/static/mask.png",
                "https://cdn.org/any.svg",
                "https://a.org/static/small.png"
            ]
        );
    }

    #[test]
    fn what_is_missing_or_wrong() {
        let app = parse(r#"{"short_name": "N"}"#).unwrap();
        // The page itself, and everything next to it
        assert_eq!(app.start, url("https://a.org/notes/list?x=1"));
        assert_eq!(app.scope, url("https://a.org/notes/"));
        assert_eq!(app.id, app.start.to_string());
        assert_eq!(app.display, Display::MinimalUi);
        assert!(!app.is_overlay);
        // Another website can't be opened as this one, and a scope has to have the start in it.
        let text = r#"{"name": "N", "start_url": "https://b.org/", "scope": "/other/", "id": "https://b.org/"}"#;
        let app = parse(text).unwrap();
        assert_eq!(app.start, url("https://a.org/notes/list?x=1"));
        assert_eq!(app.scope, url("https://a.org/notes/"));
        assert!(app.id.starts_with("https://a.org/"), "{}", app.id);
        for text in [
            "",
            "[]",
            "{}",
            r#"{"name": 5}"#,
            r#"{"name": " "}"#,
            "<html>",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
        assert!(parse("\u{feff}{\"name\": \"N\"}").is_some());
    }

    #[test]
    fn how_much_is_around_it() {
        let look = |text: &str| {
            let app = parse(&format!(r#"{{"name": "N", {text}}}"#)).unwrap();
            (app.display, app.is_overlay)
        };
        let alone = Display::Standalone;
        assert_eq!(look(r#""display": "standalone""#), (alone, false));
        assert_eq!(look(r#""display": "browser""#), (Display::MinimalUi, false));
        let own = r#""display": "standalone", "display_override": "#;
        for (list, is_overlay) in [
            (r#"["window-controls-overlay"]"#, true),
            (r#"["tabbed", 5, "window-controls-overlay"]"#, true),
            (r#"["standalone", "window-controls-overlay"]"#, false),
            (r#"["browser", "window-controls-overlay"]"#, false),
            (r#""window-controls-overlay""#, false),
        ] {
            assert_eq!(look(&format!("{own}{list}")), (alone, is_overlay), "{list}");
        }
    }

    #[test]
    fn colors_and_sizes() {
        assert_eq!(color("#FFF"), Some(0xff_ffff));
        assert_eq!(color(" #102030 "), Some(0x10_2030));
        for text in ["red", "#12", "#12345", "#ääa", ""] {
            assert_eq!(color(text), None, "{text}");
        }
        assert_eq!(largest("16x16 512X256 x"), 512);
        assert_eq!(largest("any"), u32::MAX);
        assert_eq!(largest(""), 0);
    }
}
