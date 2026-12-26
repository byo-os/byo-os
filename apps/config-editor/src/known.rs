//! What our own programs keep, and what it means. They are shown even if nobody has chosen anything.

use toml_edit::Value;

pub struct Known {
    pub domain: &'static str,
    /// `*` is for all keys that aren't here by their names.
    pub key: &'static str,
    /// What the program does without it, as in a TOML file
    default: &'static str,
    /// What makes sense, if it isn't just anything
    pub options: &'static [&'static str],
    pub about: &'static str,
}

/// Domains, and what they are for
pub static DOMAINS: [(&str, &str); 18] = [
    ("appearance", "Colors, sizes and icons"),
    ("browser", "The browser"),
    ("calendar", "Calendars"),
    ("commands", "The command palette"),
    ("desktop", "The wallpaper, and the files on it"),
    ("dock", "The dock"),
    ("files", "How folders are shown"),
    ("global", "For all domains without the key"),
    ("keys", "What keys do"),
    ("lock", "Locking the screen"),
    (crate::APP, "This app"),
    ("panel", "The menu bar"),
    ("passwords", "Passwords"),
    ("search", "Finding files"),
    ("text", "Text fields everywhere"),
    ("toolbars", "Toolbars that were changed"),
    ("windows", "Frames and buttons of windows"),
    ("wine", "Programs for Windows"),
];

const fn key(
    domain: &'static str,
    key: &'static str,
    default: &'static str,
    options: &'static [&'static str],
    about: &'static str,
) -> Known {
    Known {
        domain,
        key,
        default,
        options,
        about,
    }
}

#[rustfmt::skip]
static KEYS: [Known; 56] = [
    key("appearance", "color-scheme", "'dark'", &["dark", "light"],
        "Whether everything is dark or light."),
    key("appearance", "accent", "'multicolor'", &["multicolor", "#3b82f6", "#8b5cf6", "#ec4899", "#ef4444", "#f97316", "#eab308", "#22c55e", "#71717a"],
        "The color of what is selected and what matters most, as #rrggbb. With “multicolor” it is blue, and icons keep their own colors."),
    key("appearance", "contrast", "''", &["", "high"],
        "With “high”, lines and text are easier to see."),
    key("appearance", "reduced-motion", "false", &[],
        "Nothing moves unless it has to."),
    key("appearance", "text-scale", "1", &[],
        "How much larger all text is, such as 1.2."),
    key("appearance", "icon-theme", "'Nudge'", &[],
        "The name of a folder with an icon theme, in “icons” of the data folders."),
    key("appearance", "pointer-size", "1", &[],
        "How much larger the mouse pointer is, up to 4."),
    key("appearance", "pointer-color", "''", &[],
        "The color of the mouse pointer, as #rrggbb. It is black without one."),
    key("appearance", "pointer-shake", "''", &["", "off"],
        "With “off”, the pointer doesn’t get larger when it is shaken."),
    key("appearance", "pointer-theme", "''", &["", "system"],
        "With “system”, the pointers are those of the system instead of ours."),
    key("browser", "search", "'DuckDuckGo'", &["DuckDuckGo", "Ecosia", "Startpage", "Qwant", "Brave", "Kagi", "Bing", "Google"],
        "What the address field searches with."),
    key("browser", "suggestions", "false", &[],
        "What one types is sent to the search engine, which suggests how it could go on."),
    key("browser", "block-pop-ups", "true", &[],
        "Websites can’t open windows by themselves."),
    key("browser", "scripts", "true", &[],
        "Websites can run programs. Many don’t work without that."),
    key("calendar", "week-starts-on", "'auto'", &["auto", "monday", "sunday"],
        "The first day of the week. “auto” is what is usual in the language of the system."),
    key("calendar", "last-used", "''", &[],
        "The calendar that new events go to, which is the one that was chosen last."),
    key("commands", "shortcut", "'Meta+Shift+P'", &[],
        "The keys that open the command palette. There can be several, with spaces between them."),
    key("desktop", "wallpaper", "''", &[],
        "The path of the picture behind the windows."),
    key("desktop", "wallpaper-dark", "''", &[],
        "The path of another picture for when everything is dark."),
    key("desktop", "fit", "'cover'", &["cover", "contain", "center", "tile"],
        "How a picture with another shape than the screen is shown."),
    key("desktop", "color", "''", &[],
        "What is behind a picture that doesn’t cover everything, as #rrggbb."),
    key("desktop", "icons", "true", &[],
        "There are files on the desktop."),
    key("desktop", "stacks", "false", &[],
        "Files of the same kind are on top of each other."),
    key("desktop", "stack-by", "'kind'", &["kind", "opened", "added", "modified", "created", "size", "name", "tags", "app"],
        "What files in a stack have in common."),
    key("desktop", "folder", "''", &[],
        "The path of the folder that is on the desktop, if it isn’t the usual one."),
    key("dock", "position", "'bottom'", &["bottom", "left", "right"],
        "The side of the screen that the dock is at."),
    key("dock", "autohide", "false", &[],
        "The dock is only there while the pointer is at that side."),
    key("dock", "minimize-into-app", "false", &[],
        "Minimized windows are in the icon of their app, instead of being pictures in the dock."),
    key("files", "view", "'grid'", &["grid", "list", "tree", "columns"],
        "How new windows show files."),
    key("files", "sort", "'name'", &["name", "size", "modified", "kind"],
        "What files are sorted by."),
    key("files", "descending", "''", &["", "true"],
        "The other way around, if there is anything here."),
    key("files", "columns", "'size modified kind'", &[],
        "What lists have besides names, with spaces between them."),
    key("files", "widths", "''", &[],
        "How wide the columns of lists are, in pixels."),
    key("files", "icon-size", "'64'", &[],
        "The size of icons in a grid, in pixels."),
    key("files", "info", "''", &["", "true"],
        "There is a panel about the file that is selected, if there is anything here."),
    key("keys", "style", "'mac'", &["mac", "pc"],
        "With “mac”, Command does what Control does with “pc”."),
    key("keys", "text-editing", "'standard'", &["standard", "emacs", "vim"],
        "Which keys text fields have."),
    key("lock", "after", "10", &[],
        "After how many minutes without anyone the screen is locked. With 0, that never happens."),
    key("lock", "sleep", "true", &[],
        "The screen is locked before the computer sleeps."),
    key(crate::APP, "warned", "false", &[],
        "This app has said once that wrong values can break something."),
    key("panel", "logo", "''", &["", "color"],
        "With “color”, the logo at the start of the menu bar has its own colors."),
    key("panel", "hide", "'fullscreen'", &["fullscreen", "never", "always"],
        "When the menu bar is only there while the pointer is at the top of the screen."),
    key("passwords", "lock-after", "10", &[],
        "After how many minutes the file with the passwords is locked, if nobody uses it. With 0, that never happens."),
    key("search", "content", "true", &[],
        "Files are also found by what is in them, not only by name."),
    key("text", "spelling", "'auto'", &["auto", "off"],
        "The languages to check the spelling in, such as “en_US de_DE”. “auto” is those of the system."),
    key("text", "learned", "[]", &[],
        "Words that aren’t mistakes."),
    key("toolbars", "*", "[]", &[],
        "What is in this toolbar, in this order. What has a - before it was taken out. Without the key, it is as the app made it."),
    key("windows", "buttons", "'left'", &["left", "right"],
        "The side that the buttons of windows are at."),
    key("windows", "handle", "'auto'", &["auto", "always", "never"],
        "When windows have a bar at the bottom to move them with a finger. With “auto”, that is once someone has used touch."),
    key("windows", "corner-top-left", "'none'", &["none", "windows", "app-windows", "desktop"],
        "What the pointer does in the top left corner of the screen: show all windows, those of the app, or the desktop."),
    key("windows", "corner-top-right", "'none'", &["none", "windows", "app-windows", "desktop"],
        "What the pointer does in the top right corner of the screen: show all windows, those of the app, or the desktop."),
    key("windows", "corner-bottom-left", "'none'", &["none", "windows", "app-windows", "desktop"],
        "What the pointer does in the bottom left corner of the screen: show all windows, those of the app, or the desktop."),
    key("windows", "corner-bottom-right", "'none'", &["none", "windows", "app-windows", "desktop"],
        "What the pointer does in the bottom right corner of the screen: show all windows, those of the app, or the desktop."),
    key("wine", "prefixes", "['~/.wine']", &[],
        "The folders with programs for Windows that should look like all others."),
    key("wine", "icons", "true", &[],
        "Programs for Windows have the same icons for folders, drives and so on, if these are installed."),
    key("global", "*", "''", &[],
        "This counts in every domain that doesn’t say anything else, not even in the files of the system."),
];

impl Known {
    pub fn default(&self) -> Value {
        self.default.parse().unwrap_or_else(|_| Value::from(""))
    }
}

/// Those that a domain can have
pub fn all(domain: &str) -> impl Iterator<Item = &'static Known> {
    let keys = KEYS.iter().filter(|k| k.key != "*");
    keys.filter(move |k| k.domain == domain)
}

pub fn find(domain: &str, key: &str) -> Option<&'static Known> {
    let of = |name: &str| KEYS.iter().find(|k| k.domain == domain && k.key == name);
    of(key).or_else(|| of("*"))
}

pub fn about(domain: &str) -> Option<&'static str> {
    let mut domains = DOMAINS.iter();
    domains.find(|(d, _)| *d == domain).map(|(_, about)| *about)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_make_sense() {
        for known in &KEYS {
            assert!(about(known.domain).is_some(), "{}", known.domain);
            let default = known.default.parse::<Value>();
            assert!(default.is_ok(), "{} {}", known.domain, known.key);
            if let Some(text) = default.unwrap().as_str() {
                let options = known.options;
                let is_one = options.is_empty() || options.contains(&text);
                assert!(is_one, "{} {}", known.domain, known.key);
            }
            assert!(known.about.ends_with('.'), "{}", known.key);
        }
        assert!(find("toolbars", "org.byo.Agenda").is_some());
        assert!(find("lock", "nothing").is_none());
        assert_eq!(all("toolbars").count(), 0);
    }
}
