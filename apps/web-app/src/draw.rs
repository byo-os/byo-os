//! What the windows look like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_webview::address;

use crate::app::{MAIN, Removal, WebApp, Window};
use crate::manifest::Display;

/// How high the bar at the top is
const BAR: &str = "44";

/// A name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("browser", "Open in the browser", "Ctrl+Shift+O"),
            LINE,
            ("remove", "Remove this app…", ""),
            LINE,
            ("close", "Close window", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("undo", "Undo", "Ctrl+Z"),
            ("redo", "Redo", "Ctrl+Shift+Z"),
            LINE,
            ("cut", "Cut", "Ctrl+X"),
            ("copy", "Copy", "Ctrl+C"),
            ("paste", "Paste", "Ctrl+V"),
            ("paste-plain", "Paste without styles", "Ctrl+Shift+V"),
            ("select-all", "Select all", "Ctrl+A"),
            LINE,
            ("find", "Find…", "Ctrl+F"),
            ("find-next", "Find next", "Ctrl+G"),
            ("find-previous", "Find previous", "Ctrl+Shift+G"),
        ],
    ),
    (
        "View",
        &[
            ("start", "Start page", "Alt+Home"),
            ("back", "Back", "Alt+Left"),
            ("forward", "Forward", "Alt+Right"),
            ("reload", "Load again", "Ctrl+R"),
            LINE,
            ("zoom-in", "Larger", "Ctrl++"),
            ("zoom-out", "Smaller", "Ctrl+-"),
            ("zoom-none", "Actual size", "Ctrl+0"),
            LINE,
            ("follow", "Open other websites here", ""),
            ("mute", "Sound", ""),
            ("full", "Full screen", "F11"),
        ],
    ),
];

/// What there is in a window, to send only what changes
#[derive(Default)]
pub struct Shown {
    body: Parts,
    menus: Parts,
    title: String,
}

fn hex(color: u32) -> String {
    format!("#{color:06x}")
}

/// Whether black can be read better on it than white
fn is_light(color: u32) -> bool {
    let part = |shift: u32| (color >> shift & 0xff) as f32;
    part(16) * 0.299 + part(8) * 0.587 + part(0) * 0.114 > 150.0
}

/// The window without anything in it
pub fn window(n: u64, app: &WebApp, size: (f64, f64), page: &mut Page) {
    let mut window = vec![
        val("title", &*app.app.name),
        val("app-id", app.app.app_id()),
        val("width", size.0.to_string()),
        val("height", size.1.to_string()),
        val("min-width", "320"),
        val("min-height", "220"),
        val("decorations", "overlay"),
        val("bar-height", BAR),
    ];
    // What belongs to the main one is above it.
    window.extend((n != MAIN).then(|| val("parent", format!("w-{MAIN}"))));
    let class = "relative w-full h-full flex-col bg-surface rounded-concentric overflow-clip";
    let body = [val("class", class), val("events", "keydown")];
    page.put_with("app-window", &format!("w-{n}"), &window, |page| {
        page.put("view", &format!("body-{n}"), &body);
    });
    let menu = [val("window", format!("w-{n}"))];
    page.put("menu", &format!("menu-{n}"), &menu);
}

pub fn all(app: &WebApp, n: u64, window: &Window, shown: &mut Shown, page: &mut Page) {
    let title = title(app, n, window);
    if title != shown.title {
        let props = [val("title", &*title)];
        page.patch("app-window", &format!("w-{n}"), &props);
    }
    let mut parts = Vec::new();
    if !window.is_full {
        parts.push(bar(app, n, window, &title));
    }
    if let Some(text) = &window.finding {
        parts.push(find(n, window, text));
    }
    if let Some((url, is_opened)) = &window.outside {
        parts.push(outside(n, app, url, *is_opened));
    }
    parts.push(view(app, n, window));
    shown.title = title;
    shown.body.update(&format!("body-{n}"), parts, page);
    let menus = menus(app, n, window);
    shown
        .menus
        .update_in("menu", &format!("menu-{n}"), menus, page);
}

fn title(app: &WebApp, n: u64, window: &Window) -> String {
    let (name, title) = (&app.app.name, window.title.trim());
    match (n, title) {
        // It isn't said by the page who it belongs to.
        (MAIN, "") => name.clone(),
        (MAIN, title) if title.contains(name.as_str()) => title.to_owned(),
        (MAIN, title) => format!("{title} — {name}"),
        (_, "") => address::site(&window.url).to_owned(),
        (_, title) => format!("{} — {title}", address::site(&window.url)),
    }
}

/// The top, in the color of the app
fn bar(app: &WebApp, n: u64, window: &Window, title: &str) -> Part {
    Part::new("view", format!("bar-{n}"), |id, page| {
        let class = "relative w-full h-safe-top-or-11 px-safe-top-or-3 shrink-0 flex-row items-center gap-1";
        let mut props = vec![val("class", class)];
        let color = app.app.theme;
        props.extend(color.map(|c| val("background-color", hex(c))));
        let text = match color.map(is_light) {
            Some(true) => "text-black",
            Some(false) => "text-white",
            None => "text-fg",
        };
        page.put_with("view", id, &props, |page| {
            if app.app.display == Display::MinimalUi || window.is_elsewhere {
                let mut button = |name: &str, label: &str, icon: &str, is_on: bool| {
                    let mut props = vec![
                        val("label", label),
                        val("icon", icon),
                        val("variant", "bubble"),
                    ];
                    flag_if(&mut props, "disabled", !is_on);
                    page.put("button", &format!("do-{name}-{n}"), &props);
                };
                button(
                    "back",
                    "Back",
                    "sf:chevron.left fd:go-previous",
                    window.can_back,
                );
                let icon = "sf:arrow.clockwise fd:view-refresh";
                button("reload", "Load again", icon, true);
            }
            let class = format!("flex-1 min-w-0 truncate text-center text-sm font-semibold {text}");
            page.text(&format!("name-{n}"), title, &class);
            if window.is_elsewhere {
                // Whoever types a password should know where.
                let class = format!("max-w-[50%] truncate text-xs {text}");
                let site = address::show(&window.url);
                page.text(&format!("site-{n}"), &shorten(&site, 60), &class);
            }
        });
    })
}

fn find(n: u64, window: &Window, text: &str) -> Part {
    Part::new("view", format!("find-bar-{n}"), |id, page| {
        let class =
            "w-full h-10 shrink-0 flex-row items-center gap-2 px-3 border-b border-line-faint";
        page.view(id, class, |page| {
            let props = [
                val("placeholder", "Find in this page"),
                val("default-value", text),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("text-field", &format!("find-{n}"), &props);
            let count = match window.matches {
                Some((_, 0)) => "Not found".to_owned(),
                Some((at, total)) => format!("{} of {total}", at + 1),
                None => String::new(),
            };
            page.text(&format!("found-{n}"), &count, "text-xs text-fg-muted");
            for (name, label) in [("find-previous", "Previous"), ("find-next", "Next")] {
                page.put("button", &format!("do-{name}-{n}"), &[val("label", label)]);
            }
            let props = [val("label", "Done"), val("variant", "ghost")];
            page.put("button", &format!("do-find-end-{n}"), &props);
        });
    })
}

/// A link has led somewhere else.
fn outside(n: u64, app: &WebApp, url: &str, is_opened: bool) -> Part {
    Part::new("view", format!("outside-{n}"), |id, page| {
        let class = "w-full shrink-0 flex-row flex-wrap items-center gap-2 px-3 py-2 border-b border-line-faint";
        page.view(id, class, |page| {
            let site = shorten(address::site(url), 40);
            let name = &app.app.name;
            let text = match is_opened {
                true => format!("{site} isn’t a part of {name}, so it opened in the browser."),
                false => format!("{name} goes on at {site}, maybe to log in."),
            };
            let class = "flex-1 min-w-[160px] text-sm text-fg-muted";
            page.text(&format!("outside-text-{n}"), &text, class);
            let props = [val("label", "Open it here")];
            page.put("button", &format!("do-here-{n}"), &props);
            let props = [val("label", "Close"), val("variant", "ghost")];
            page.put("button", &format!("do-fine-{n}"), &props);
        });
    })
}

fn view(app: &WebApp, n: u64, window: &Window) -> Part {
    Part::new("web-view", format!("page-{n}"), |id, page| {
        let mut props: Vec<Prop> = vec![
            val("class", "w-full flex-1 min-h-0 rounded-b-concentric"),
            val("window", format!("w-{n}")),
            val("app-name", &*app.app.name),
            val("app-id", app.app.app_id()),
            val("own-keys", "Ctrl+W F11"),
            val(
                "events",
                "state,link,window,found,fullscreen,close,key,raise",
            ),
        ];
        match window.page {
            Some(page) => props.push(val("page", page.to_string())),
            None => props.push(val("url", &*window.start)),
        }
        if window.page.is_none() && !app.follows {
            props.push(val("scope", app.app.scope.to_string()));
        }
        flag_if(&mut props, "fullscreen", window.is_full);
        flag_if(&mut props, "hidden", window.is_small);
        page.put_with("web-view", id, &props, |page| {
            let color = app.app.background.map(|c| val("background-color", hex(c)));
            let class = "absolute inset-0 rounded-b-concentric";
            let mut props = vec![val("class", class)];
            props.extend(color);
            page.put("view", &format!("still-{n}"), &props);
        });
    })
}

fn menus(app: &WebApp, n: u64, window: &Window) -> Vec<Part> {
    let is_possible = |name: &str| match name {
        "back" => window.can_back,
        "forward" => window.can_forward,
        "browser" => !address::is_blank(&window.url),
        "start" | "remove" | "follow" => n == MAIN,
        _ => true,
    };
    let all = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}-{n}"), |id, page| {
            page.put_with("menu-item", id, &[val("label", *title)], |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}-{n}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    let is_on = match *name {
                        "follow" => Some(app.follows),
                        "mute" => Some(!window.is_muted),
                        "full" => Some(window.is_full),
                        _ => None,
                    };
                    if let Some(is_on) = is_on {
                        props.push(val("type", "checkbox"));
                        flag_if(&mut props, "checked", is_on);
                    }
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    flag_if(&mut props, "disabled", !is_possible(name));
                    page.put("menu-item", &format!("menu-{name}-{n}"), &props);
                }
            });
        })
    });
    all.collect()
}

/// The question whether it should be removed
pub fn removal(app: &WebApp, removal: &Removal, page: &mut Page) {
    let window = [
        val("title", "Remove this app?"),
        val("parent", format!("w-{MAIN}")),
        flag("sheet"),
        flag("modal"),
        val("width", "380"),
        val(
            "height",
            if removal.error.is_some() {
                "220"
            } else {
                "180"
            },
        ),
    ];
    page.put_with("app-window", "removal", &window, |page| {
        let class = "w-full h-full flex-col gap-3 p-4 bg-surface rounded-concentric overflow-clip";
        let body = [val("class", class), val("events", "keydown"), flag("focusable")];
        page.put_with("view", "removal-body", &body, |page| {
            let title = format!("Remove “{}”?", app.app.name);
            page.text("removal-title", &title, "text-sm font-semibold text-fg");
            let text = "The website itself stays as it is. You can make an app from it again in the browser.";
            page.text("removal-text", text, "text-sm text-fg-muted");
            let label = "Also delete what it has stored here, such as that you are logged in";
            let mut props = vec![val("label", label)];
            flag_if(&mut props, "checked", removal.with_data);
            page.put("checkbox", "with-data", &props);
            // It is always there, as this replaces what was there before.
            let (error, class) = match &removal.error {
                Some(error) => (error.as_str(), "text-sm text-danger"),
                None => ("", "hidden"),
            };
            page.text("removal-error", error, class);
            let class = "w-full mt-auto flex-row justify-end gap-2";
            page.view("removal-buttons", class, |page| {
                page.put("button", "keep", &[val("label", "Cancel")]);
                let mut props = vec![val("label", "Remove"), val("variant", "danger")];
                flag_if(&mut props, "disabled", removal.is_waiting);
                page.put("button", "remove", &props);
            });
        });
    });
}
