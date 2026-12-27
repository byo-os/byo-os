//! What the windows look like.

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::out::val;
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::share;
use byo_webview::address;

use crate::app::{MAIN, WebApp, Window};
use crate::manifest::Display;
use crate::open::Launch;
use crate::store::Wish;

/// How high the bar at the top is
const BAR: &str = "toolbar-sm";

/// A name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("browser", "Open in Browser", "Ctrl+Shift+O"),
            ("share", share::LABEL, ""),
            LINE,
            ("remove", "Remove App…", ""),
            LINE,
            ("close", "Close Window", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            // What can be done with the text of a page is what `web-view` says, see `DESKTOP.md`.
            ("find", "Find…", "Ctrl+F"),
            ("find-next", "Find Next", "Ctrl+G"),
            ("find-previous", "Find Previous", "Ctrl+Shift+G"),
        ],
    ),
    (
        "View",
        &[
            ("start", "Home", "Alt+Home"),
            ("back", "Back", "Alt+Left"),
            ("forward", "Forward", "Alt+Right"),
            ("reload", "Reload Page", "Ctrl+R"),
            LINE,
            ("zoom-in", "Zoom In", "Ctrl++"),
            ("zoom-out", "Zoom Out", "Ctrl+-"),
            ("zoom-none", "Actual Size", "Ctrl+0"),
            LINE,
            ("follow", "Open Other Websites Here", ""),
            ("mute", "Mute", ""),
            ("full", "Full Screen", "F11"),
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
        val("zoom", "fill"),
        val("width", size.0.to_string()),
        val("height", size.1.to_string()),
        val("min-width", "320"),
        val("min-height", "220"),
        val("decorations", "overlay"),
        val("bar-height", BAR),
    ];
    // What belongs to the main one is above it.
    window.extend((n != MAIN).then(|| val("parent", format!("w-{MAIN}"))));
    let class =
        "relative w-full h-full flex-col skin-window-content rounded-concentric overflow-clip";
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
        let has_buttons = app.app.display == Display::MinimalUi || window.is_elsewhere;
        // With only the title, it isn't there if the window has a title bar, which says the same.
        let height = match has_buttons {
            true => "h-safe-top-or-toolbar-sm",
            false => "h-safe-top overflow-clip",
        };
        let class = format!(
            "relative w-full {height} px-safe-top-or-toolbar shrink-0 flex-row items-center gap-1"
        );
        let mut props = vec![val("class", class)];
        let color = app.app.theme;
        props.extend(color.map(|c| val("background-color", hex(c))));
        let text = match color.map(is_light) {
            Some(true) => "text-black",
            Some(false) => "text-white",
            None => "text-fg",
        };
        page.put_with("view", id, &props, |page| {
            if has_buttons {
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
                button("reload", "Reload", icon, true);
                let mut props = share::props(!address::is_blank(&window.url));
                props.push(val("variant", "bubble"));
                page.put("button", &format!("do-share-{n}"), &props);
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
                val("placeholder", "Find in page"),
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
                true => format!("{site} isn’t part of {name}, so it was opened in the browser."),
                false => format!("{name} continues at {site}, possibly to sign in."),
            };
            let class = "flex-1 min-w-[160px] text-sm text-fg-muted";
            page.text(&format!("outside-text-{n}"), &text, class);
            let props = [val("label", "Open Here")];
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
            val("app-scope", app.app.scope.to_string()),
            val("display", app.app.display.name()),
            val("own-keys", "Ctrl+W F11"),
            val(
                "events",
                "state,link,window,found,fullscreen,close,key,raise,badge",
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
        "browser" | "share" => !address::is_blank(&window.url),
        "start" | "remove" | "follow" => n == MAIN,
        _ => true,
    };
    let all = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}-{n}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}-{n}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    let is_on = match *name {
                        "follow" => Some(app.follows),
                        "mute" => Some(window.is_muted),
                        "full" => Some(window.is_full),
                        _ => None,
                    };
                    if let Some(is_on) = is_on {
                        props.push(val("type", "checkbox"));
                        flag_if(&mut props, "checked", is_on);
                    }
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    props.extend(byo_kit::bar::standard(title, name));
                    flag_if(&mut props, "disabled", !is_possible(name));
                    page.put("menu-item", &format!("menu-{name}-{n}"), &props);
                }
            });
        })
    });
    all.collect()
}

/// Whether the website gets what is in files
pub fn opening(app: &WebApp, launch: &Launch, page: &mut Page) {
    let name = &app.app.name;
    let text = format!(
        "{} gets a copy of what you open with this app.",
        app.app.start.host()
    );
    Alert::new(&format!("Open {} in “{name}”?", launch.title()))
        .text(&text)
        .check("Don’t ask again")
        .button("open", "Open")
        .cancel()
        .parent(&format!("w-{MAIN}"))
        .put("opening", page);
}

/// Whether the app is called something else now
pub fn update(app: &WebApp, wish: &Wish, page: &mut Page) {
    let (name, host) = (&app.app.name, app.app.start.host());
    let title = match &wish.name {
        Some(new) => format!("Rename “{name}” to “{new}”?"),
        None => format!("Change the icon of “{name}”?"),
    };
    let text = match (&wish.name, &wish.icon) {
        (Some(_), Some(_)) => format!("{host} wants to change the name and icon of this app."),
        (Some(_), None) => format!("{host} wants to change the name of this app."),
        _ => format!("{host} has a new icon for this app."),
    };
    Alert::new(&title)
        .text(&text)
        .button("update", "Change")
        // Enter shouldn't agree to it by accident.
        .button("keep", "Don’t Change")
        .with("default", "keep")
        .with("cancel", "keep")
        .parent(&format!("w-{MAIN}"))
        .put("update", page);
}

pub fn failure(what: &str, why: &str, page: &mut Page) {
    Alert::new(what)
        .text(why)
        .parent(&format!("w-{MAIN}"))
        .put("failure", page);
}

/// The question whether it should be removed, and why that didn’t work before
pub fn removal(app: &WebApp, error: Option<&str>, page: &mut Page) {
    let text = error.unwrap_or(
        "The website isn’t affected, and you can install the app again from the browser. Its data \
         includes, for example, that you are signed in.",
    );
    Alert::new(&format!("Remove “{}”?", app.app.name))
        .text(text)
        .check("Also delete the app’s data")
        .danger("remove", "Remove")
        .cancel()
        .parent(&format!("w-{MAIN}"))
        .put("removal", page);
}
