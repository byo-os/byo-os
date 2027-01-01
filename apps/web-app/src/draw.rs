//! What the windows look like.

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::{device, share};
use byo_kit::{tr, tr_later, trc_later};
use byo_webview::address;

use crate::app::{MAIN, WebApp, Window};
use crate::open::Launch;
use crate::store::Wish;

/// How high the top of a window is, where our buttons are: with only a title, with others next to it, and on top of a page
const TITLE: &str = "28";
const BAR: &str = "toolbar-sm";
const OVERLAY: f64 = 36.0;

/// A name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("browser", tr_later!("Open in Browser"), "Ctrl+Shift+O"),
            ("share", tr_later!("Share…"), ""),
            LINE,
            ("remove", tr_later!("Remove App…"), ""),
            LINE,
            ("close", tr_later!("Close Window"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            // What can be done with the text of a page is what `web-view` says, see `DESKTOP.md`.
            ("find", tr_later!("Find…"), "Ctrl+F"),
            ("find-next", tr_later!("Find Next"), "Ctrl+G"),
            ("find-previous", tr_later!("Find Previous"), "Ctrl+Shift+G"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            // Translators: The page that an app starts with
            ("start", trc_later!("page", "Home"), "Alt+Home"),
            ("back", tr_later!("Back"), "Alt+Left"),
            ("forward", tr_later!("Forward"), "Alt+Right"),
            ("reload", tr_later!("Reload Page"), "Ctrl+R"),
            LINE,
            ("zoom-in", tr_later!("Zoom In"), "Ctrl++"),
            ("zoom-out", tr_later!("Zoom Out"), "Ctrl+-"),
            ("zoom-none", tr_later!("Actual Size"), "Ctrl+0"),
            LINE,
            ("navigation", tr_later!("Show Navigation Buttons"), ""),
            ("hide-title", tr_later!("Hide Title Bar"), ""),
            LINE,
            ("follow", tr_later!("Open Other Websites Here"), ""),
            ("mute", tr_later!("Mute"), ""),
            ("full", tr_later!("Full Screen"), "F11"),
        ],
    ),
];

/// What there is in a window, to send only what changes
#[derive(Default)]
pub struct Shown {
    body: Parts,
    menus: Parts,
    title: String,
    height: Option<String>,
}

fn hex(color: u32) -> String {
    format!("#{color:06x}")
}

/// Whether black can be read better on it than white
fn is_light(color: u32) -> bool {
    let part = |shift: u32| (color >> shift & 0xff) as f32;
    part(16) * 0.299 + part(8) * 0.587 + part(0) * 0.114 > 150.0
}

/// Whether there are buttons to go back and so on. Who is at a page of others can't rely on what is in it.
fn has_buttons(app: &WebApp, n: u64, window: &Window) -> bool {
    window.is_elsewhere || (app.wants_navigation() && !app.has_no_title(n, window))
}

fn height(app: &WebApp, n: u64, window: &Window) -> String {
    match has_buttons(app, n, window) {
        _ if app.has_no_title(n, window) => OVERLAY.to_string(),
        true => BAR.to_owned(),
        false => TITLE.to_owned(),
    }
}

/// The window without anything in it
pub fn window(n: u64, app: &WebApp, new: &Window, size: (f64, f64), page: &mut Page) {
    let mut window = vec![
        val("title", &*app.app.name),
        val("app-id", app.app.app_id()),
        val("zoom", "fill"),
        val("width", size.0.to_string()),
        val("height", size.1.to_string()),
        Prop::flag("keep-size"),
        val("min-width", "320"),
        val("min-height", "220"),
        val("decorations", "overlay"),
        val("bar-height", height(app, n, new)),
    ];
    // What belongs to the main one is above it.
    window.extend((n != MAIN).then(|| val("parent", format!("w-{MAIN}"))));
    let class = "relative w-full h-full flex-col skin-window-content dir-auto rounded-concentric overflow-clip";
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
    let height = height(app, n, window);
    let old = shown.height.replace(height.clone());
    if old.is_some_and(|old| old != height) {
        let props = [val("bar-height", height)];
        page.patch("app-window", &format!("w-{n}"), &props);
    }
    let has_no_title = app.has_no_title(n, window);
    let mut parts = Vec::new();
    if !window.is_full && !has_no_title {
        parts.push(bar(app, n, window, &title));
    }
    if let Some(text) = &window.finding {
        parts.push(find(n, window, text));
    }
    if let Some((url, is_opened)) = &window.outside {
        parts.push(outside(n, app, url, *is_opened));
    }
    parts.push(view(app, n, window));
    if device::is_phone(&format!("w-{n}")) && !window.is_full {
        parts.push(foot(n, window));
    }
    if has_no_title {
        let (left, right) = corners(window);
        parts.extend(behind(format!("left-{n}"), "left-[2px]", left));
        parts.extend(behind(format!("right-{n}"), "right-[2px]", right));
    }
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

/// How wide the corners with our buttons are on top of a page
fn corners(window: &Window) -> (f64, f64) {
    let Some(covered) = window.covered else {
        return (0.0, 0.0);
    };
    // If they were in a lower bar when we have heard that, there is more around them now.
    let more = (OVERLAY - covered.top).max(0.0);
    let wide = |side: f64| {
        if side > 0.0 {
            (side + more).ceil()
        } else {
            0.0
        }
    };
    (wide(covered.left), wide(covered.right))
}

/// What is behind our buttons in a corner, as the page there can have any color, also that of the buttons
fn behind(id: String, side: &str, width: f64) -> Option<Part> {
    let (width, height) = (width - 4.0, OVERLAY - 4.0);
    let class = format!(
        "absolute top-[2px] {side} w-[{width}px] h-[{height}px] rounded-full bg-surface/90 border border-line-faint \
         pointer-events-none"
    );
    let part = |id: &str, page: &mut Page| page.view(id, &class, |_| ());
    (width > 0.0).then(|| Part::new("view", id, part))
}

/// The color of the top, if the website has one for now. Next to everything else that is dark, a light one would be
/// too bright, unless it was made for that.
fn bar_color(app: &WebApp) -> Option<u32> {
    let usual = app.app.theme;
    match app.is_dark {
        true => (app.app.theme_dark).or(usual.filter(|color| !is_light(*color))),
        false => usual,
    }
}

/// The top, in the color of the app
fn bar(app: &WebApp, n: u64, window: &Window, title: &str) -> Part {
    Part::new("view", format!("bar-{n}"), |id, page| {
        // On a phone, they are at the bottom, but one still has to see whose page it is.
        let is_phone = device::is_phone(&format!("w-{n}"));
        let has_row = match is_phone {
            true => window.is_elsewhere,
            false => has_buttons(app, n, window),
        };
        // With only the title, it isn't there if the window has a title bar, which says the same.
        let height = match has_row {
            true => "h-safe-top-or-toolbar-sm",
            false => "h-safe-top overflow-clip",
        };
        // What is around it only cuts off a rectangle, and its color would be in the corners of the window.
        let class = format!(
            "relative w-full {height} px-safe-top-or-toolbar shrink-0 flex-row items-center gap-1 \
             rounded-t-concentric"
        );
        let mut props = vec![val("class", class)];
        let color = bar_color(app);
        props.extend(color.map(|c| val("background-color", hex(c))));
        let text = match color.map(is_light) {
            Some(true) => "text-black",
            Some(false) => "text-white",
            None => "text-fg",
        };
        page.put_with("view", id, &props, |page| {
            if has_row && !is_phone {
                let (back, forward) = (window.can_back, window.can_forward);
                let steps = [
                    ("back", tr!("Back"), "sf:chevron.left fd:go-previous", back),
                    (
                        "forward",
                        tr!("Forward"),
                        "sf:chevron.right fd:go-next",
                        forward,
                    ),
                ];
                // Icons can't be seen on every color.
                let is_solid = color.is_some();
                let mut props = vec![val("label", tr!("Back and Forward")), flag("separators")];
                flag_if(&mut props, "solid", is_solid);
                page.put_with("button-group", &format!("steps-{n}"), &props, |page| {
                    for (name, label, icon, is_on) in steps {
                        let mut props = vec![val("label", label), val("icon", icon)];
                        flag_if(&mut props, "disabled", !is_on);
                        page.put("button", &format!("do-{name}-{n}"), &props);
                    }
                });
                let mut props = vec![
                    val("label", tr!("Reload")),
                    val("icon", "sf:arrow.clockwise fd:view-refresh"),
                    val("variant", "bubble"),
                ];
                flag_if(&mut props, "solid", is_solid);
                page.put("button", &format!("do-reload-{n}"), &props);
                let mut props = share::props(!address::is_blank(&window.url));
                props.push(val("variant", "bubble"));
                flag_if(&mut props, "solid", is_solid);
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

/// On a phone, the buttons are where the thumb is, with the menus of the app, which are nowhere else.
fn foot(n: u64, window: &Window) -> Part {
    Part::new("view", format!("foot-{n}"), |id, page| {
        let props = [
            val(
                "class",
                "w-full shrink-0 flex-col pb-safe border-t border-line-faint bg-surface",
            ),
            val("safe-area", "0 inherit inherit"),
            val("safe-corners", "0"),
        ];
        page.put_with("view", id, &props, |page| {
            // Menus go into toolbars that are at the top of a window, which are those with `safe-top`.
            let bar = [
                val("class", "w-full h-toolbar-sm px-safe-top-or-3"),
                val("window", format!("w-{n}")),
            ];
            page.put_with("toolbar", &format!("foot-bar-{n}"), &bar, |page| {
                let button = |name: &str, props: &[Prop], page: &mut Page| {
                    page.put("button", &format!("do-{name}-{n}"), props);
                    let space = format!("foot-space-{name}-{n}");
                    page.put("toolbar-space", &space, &[flag("flexible")]);
                };
                let reload = "sf:arrow.clockwise fd:view-refresh";
                for (name, label, icon, is_on) in [
                    (
                        "back",
                        tr!("Back"),
                        "sf:chevron.left fd:go-previous",
                        window.can_back,
                    ),
                    (
                        "forward",
                        tr!("Forward"),
                        "sf:chevron.right fd:go-next",
                        window.can_forward,
                    ),
                    ("reload", tr!("Reload"), reload, true),
                ] {
                    let mut props = vec![val("label", label), val("icon", icon), flag("always")];
                    flag_if(&mut props, "disabled", !is_on);
                    button(name, &props, page);
                }
                let share = share::props(!address::is_blank(&window.url));
                button("share", &share, page);
            });
        });
    })
}

fn find(n: u64, window: &Window, text: &str) -> Part {
    Part::new("view", format!("find-bar-{n}"), |id, page| {
        let class =
            "w-full h-10 shrink-0 flex-row items-center gap-2 px-3 border-b border-line-faint";
        page.view(id, class, |page| {
            let props = [
                val("placeholder", tr!("Find in page")),
                val("default-value", text),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("text-field", &format!("find-{n}"), &props);
            let count = match window.matches {
                Some((_, 0)) => tr!("Not found").to_owned(),
                Some((at, total)) => tr!("{number} of {total}", number = at + 1, total),
                None => String::new(),
            };
            page.text(&format!("found-{n}"), &count, "text-xs text-fg-muted");
            for (name, label) in [
                ("find-previous", tr!("Previous")),
                ("find-next", tr!("Next")),
            ] {
                page.put("button", &format!("do-{name}-{n}"), &[val("label", label)]);
            }
            let props = [val("label", tr!("Done")), val("variant", "ghost")];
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
                true => tr!(
                    "{site} isn’t part of {name}, so it was opened in the browser.",
                    site,
                    name
                ),
                false => tr!(
                    "{name} continues at {site}, possibly to sign in.",
                    name,
                    site
                ),
            };
            let class = "flex-1 min-w-[160px] text-sm text-fg-muted";
            page.text(&format!("outside-text-{n}"), &text, class);
            let props = [val("label", tr!("Open Here"))];
            page.put("button", &format!("do-here-{n}"), &props);
            let props = [val("label", tr!("Close")), val("variant", "ghost")];
            page.put("button", &format!("do-fine-{n}"), &props);
        });
    })
}

fn view(app: &WebApp, n: u64, window: &Window) -> Part {
    Part::new("web-view", format!("page-{n}"), |id, page| {
        let has_no_title = app.has_no_title(n, window);
        let corners_of_it = match has_no_title {
            true => "rounded-concentric",
            false => "rounded-b-concentric",
        };
        let class = format!("w-full flex-1 min-h-0 {corners_of_it}");
        let mut props: Vec<Prop> = vec![
            val("class", class),
            val("window", format!("w-{n}")),
            val("app-name", &*app.app.name),
            val("app-id", app.app.app_id()),
            val("app-scope", app.app.scope.to_string()),
            val("display", app.app.display.name()),
            val("own-keys", "Ctrl+W F11"),
            val(
                "events",
                "state,link,window,found,fullscreen,close,asks,key,raise,badge",
            ),
        ];
        match window.page {
            Some(page) => props.push(val("page", page.to_string())),
            None => props.push(val("url", &*window.start)),
        }
        if window.page.is_none() && !app.follows {
            props.push(val("scope", app.app.scope.to_string()));
        }
        if has_no_title && window.covered.is_some() {
            // The page and what is dragged there have to know.
            let (left, right) = corners(window);
            props.push(val("title-bar", format!("{OVERLAY} {left} {right}")));
        }
        flag_if(&mut props, "fullscreen", window.is_full);
        flag_if(&mut props, "hidden", window.is_small);
        page.put_with("web-view", id, &props, |page| {
            let color = app.app.background.map(|c| val("background-color", hex(c)));
            let class = format!("absolute inset-0 {corners_of_it}");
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
        // If it has a title bar anyway, that can't be hidden here.
        "hide-title" => n == MAIN && window.covered.is_none_or(|c| c.top > 0.0),
        _ => true,
    };
    let all = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}-{n}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    for (i, (name, label, keys)) in items.iter().enumerate() {
                        if *name == "-" {
                            let line = [val("type", "separator")];
                            page.put("menu-item", &format!("line-{title}-{i}-{n}"), &line);
                            continue;
                        }
                        let mut props = vec![val("label", *label)];
                        let is_on = match *name {
                            "navigation" => Some(app.wants_navigation()),
                            "hide-title" => Some(app.wants_no_title()),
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
                },
            );
        })
    });
    all.collect()
}

/// Whether the website gets what is in files
pub fn opening(app: &WebApp, launch: &Launch, page: &mut Page) {
    let name = &app.app.name;
    let text = tr!(
        "{site} gets a copy of what you open with this app.",
        site = app.app.start.host()
    );
    Alert::new(&launch.question(name))
        .text(&text)
        .check(tr!("Don’t ask again"))
        .button("open", tr!("Open"))
        .cancel()
        .parent(&format!("w-{MAIN}"))
        .put("opening", page);
}

/// Whether the app is called something else now
pub fn update(app: &WebApp, wish: &Wish, page: &mut Page) {
    let (name, host) = (&app.app.name, app.app.start.host());
    let title = match &wish.name {
        Some(new) => tr!("Rename “{name}” to “{new}”?", name, new),
        None => tr!("Change the icon of “{name}”?", name),
    };
    let text = match (&wish.name, &wish.icon) {
        (Some(_), Some(_)) => tr!(
            "{host} wants to change the name and icon of this app.",
            host
        ),
        (Some(_), None) => tr!("{host} wants to change the name of this app.", host),
        _ => tr!("{host} has a new icon for this app.", host),
    };
    Alert::new(&title)
        .text(&text)
        // Translators: The verb, on a button
        .button("update", tr!("Change"))
        // Enter shouldn't agree to it by accident.
        .button("keep", tr!("Don’t Change"))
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
    let text = error.unwrap_or(tr!(
        "The website isn’t affected, and you can install the app again from the browser. Its data \
         includes, for example, that you are signed in."
    ));
    Alert::new(&tr!("Remove “{name}”?", name = app.app.name))
        .text(text)
        .check(tr!("Also delete the app’s data"))
        .danger("remove", tr!("Remove"))
        .cancel()
        .parent(&format!("w-{MAIN}"))
        .put("removal", page);
}
