//! What the windows look like, besides the pages.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::activity::Activity;
use byo_kit::formats;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::share;
use byo_kit::text_tools;
use byo_kit::{tr, tr_later, trc_later, trn};

use crate::browser::{APP, Browser, Window};
use crate::tab::{Installing, Tab};
use crate::wire::Value;
use crate::{address, cards, phone};

/// How high the toolbar is
pub const BAR: f64 = 52.0;
/// How many websites are shown for new tabs
pub const OFTEN: usize = 8;
/// How many suggestions there is space for on a phone, above the keyboard
const PHONE_GUESSES: usize = 7;
/// How high something in the history is
const ROW: usize = 48;

/// A name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 6] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new-tab", tr_later!("New Tab"), "Ctrl+T"),
            ("new-window", tr_later!("New Window"), "Ctrl+N"),
            ("private", tr_later!("New Private Window"), "Ctrl+Shift+N"),
            LINE,
            ("address", tr_later!("Open Location…"), "Ctrl+L"),
            ("open-file", tr_later!("Open File…"), "Ctrl+O"),
            ("reopen", tr_later!("Reopen Closed Tab"), "Ctrl+Shift+T"),
            LINE,
            ("install", tr_later!("Install as App…"), ""),
            ("share", tr_later!("Share…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close-tab", tr_later!("Close Tab"), "Ctrl+W"),
            ("close", tr_later!("Close Window"), "Ctrl+Shift+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("undo", tr_later!("Undo"), "Ctrl+Z"),
            ("redo", tr_later!("Redo"), "Ctrl+Shift+Z"),
            LINE,
            ("cut", tr_later!("Cut"), "Ctrl+X"),
            ("copy", tr_later!("Copy"), "Ctrl+C"),
            ("paste", tr_later!("Paste"), "Ctrl+V"),
            (
                "paste-plain",
                tr_later!("Paste and Match Style"),
                "Ctrl+Shift+V",
            ),
            ("select-all", tr_later!("Select All"), "Ctrl+A"),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
            ("find-next", tr_later!("Find Next"), "Ctrl+G"),
            ("find-previous", tr_later!("Find Previous"), "Ctrl+Shift+G"),
            LINE,
            ("fill", tr_later!("Fill Password…"), "Ctrl+Shift+L"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("reload", tr_later!("Reload Page"), "Ctrl+R"),
            ("reload-all", tr_later!("Force Reload"), "Ctrl+Shift+R"),
            ("stop", tr_later!("Stop Loading"), "Ctrl+."),
            LINE,
            ("zoom-in", tr_later!("Zoom In"), "Ctrl++"),
            ("zoom-out", tr_later!("Zoom Out"), "Ctrl+-"),
            ("zoom-none", tr_later!("Actual Size"), "Ctrl+0"),
            LINE,
            ("full", tr_later!("Full Screen"), ""),
            ("sidebar", tr_later!("Show Tabs in Sidebar"), ""),
            LINE,
            ("mute", tr_later!("Mute Tab"), ""),
            ("source", tr_later!("Show Page Source"), "Ctrl+U"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
    (
        trc_later!("menu", "History"),
        &[
            ("back", tr_later!("Back"), "Alt+Left"),
            ("forward", tr_later!("Forward"), "Alt+Right"),
            LINE,
            ("history", tr_later!("Show All History"), "Ctrl+Shift+H"),
            ("restore", tr_later!("Reopen Tabs from Last Time"), ""),
            LINE,
            ("forget", tr_later!("Clear History"), ""),
        ],
    ),
    (
        trc_later!("menu", "Bookmarks"),
        &[("mark", tr_later!("Bookmark This Page"), "Ctrl+D")],
    ),
    (
        trc_later!("menu", "Window"),
        &[
            (
                "previous-tab",
                tr_later!("Show Previous Tab"),
                "Control+Shift+Tab",
            ),
            ("next-tab", tr_later!("Show Next Tab"), "Control+Tab"),
            ("all-tabs", tr_later!("Show All Tabs"), "Ctrl+Shift+\\"),
            ("pin", tr_later!("Pin Tab"), ""),
            LINE,
            ("downloads", tr_later!("Downloads"), "Ctrl+J"),
        ],
    ),
];

const COLORS: [&str; 8] = [
    "#3478f6", "#12a5b8", "#34a853", "#c08a1e", "#e8833a", "#e5484d", "#e0569b", "#a259d9",
];

/// What there is in a window, to send only what changes
#[derive(Default)]
pub struct Shown {
    pub bar: Parts,
    tabs: Parts,
    /// What the control for the tabs was told
    about_tabs: Vec<Prop>,
    /// The tab that has what there is only once in each window: the bar for finding something, what
    /// is there instead of a page, and what is in front of it
    place: Option<u64>,
    /// Which pages can be seen, if their tab can
    pages: HashMap<u64, bool>,
    find: Parts,
    screen: Parts,
    past: Parts,
    cards: Parts,
    over: Parts,
    menus: Parts,
    title: String,
    /// Nothing for private windows
    pub doing: Activity,
    is_full: Option<(bool, bool)>,
    /// What is at the bottom of a phone
    pub foot: Parts,
    buttons: Parts,
    small: Parts,
    is_phone: bool,
    /// Which of the bars there is there
    foot_look: Option<(bool, bool)>,
}

pub fn window(n: u64, size: (f64, f64), at: Option<(f64, f64)>, is_private: bool, page: &mut Page) {
    let mut window = vec![
        val("title", tr!("Browser")),
        val("app-id", APP),
        val("zoom", "fill"),
        val("width", size.0.to_string()),
        val("height", size.1.to_string()),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "380"),
        val("min-height", "260"),
    ];
    if let Some((x, y)) = at {
        window.extend([val("x", x.to_string()), val("y", y.to_string())]);
    }
    let color = if is_private {
        "bg-raised dir-auto"
    } else {
        "skin-window-content dir-auto"
    };
    let class = format!("relative w-full h-full flex-col {color} rounded-concentric overflow-clip");
    let body = [val("class", class), val("events", "keydown")];
    page.put_with("app-window", &format!("w-{n}"), &window, |page| {
        page.put_with("view", &format!("body-{n}"), &body, |page| {
            let bar = [
                val("name", APP),
                val("window", format!("w-{n}")),
                val("class", BAR_CLASS),
            ];
            // On a phone, the toolbar is at the bottom.
            let class = "hidden phone:flex w-full h-safe-top shrink-0";
            page.view(&format!("head-{n}"), class, |_| ());
            page.put("toolbar", &format!("bar-top-{n}"), &bar);
            // The buttons of the window are next to the toolbar, and not above the tabs.
            let below = [
                val("class", "w-full flex-1 min-h-0 flex-col"),
                val("safe-area", BELOW[0]),
                val("safe-corners", BELOW[1]),
            ];
            page.put_with("view", &format!("below-{n}"), &below, |page| {
                let look = [val("class", TABS_CLASS), val("variant", "bubble")];
                page.put("tab-view", &format!("tabs-{n}"), &look);
            });
            page.view(
                &format!("over-{n}"),
                "absolute left-0 top-0 w-full h-full pointer-events-none",
                |_| (),
            );
        });
    });
    page.put(
        "menu",
        &format!("bar-{n}"),
        &[val("window", format!("w-{n}"))],
    );
}

const BAR_CLASS: &str = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
const TABS_CLASS: &str = "w-full flex-1 min-h-0";
/// What is covered below the toolbar, and in the corners there
const BELOW: [&str; 2] = ["0 inherit inherit", "0 0 inherit inherit"];

/// The ID of a tab has the window in it, as it is another object in another window. What is in it
/// stays the same.
pub fn tab_id(n: u64, t: u64) -> String {
    format!("tab-{n}-{t}")
}

/// A tab with a place for its page, which stays as it is wherever the tab goes
pub fn new_tab(n: u64, t: u64, page: &mut Page) {
    page.patch_with("tab-view", &format!("tabs-{n}"), |page| {
        page.put_with("tab", &tab_id(n, t), &[], |page| {
            page.view(&format!("hold-{t}"), HOLD_CLASS, |page| {
                let stage = [val("class", STAGE_CLASS), val("events", "resize")];
                page.put_with("view", &format!("stage-{t}"), &stage, |page| {
                    self::page(t, page);
                });
            });
        });
    });
}

/// It comes from another window, with all that is in it.
pub fn moved_tab(n: u64, t: u64, tab: &Tab, page: &mut Page) {
    page.patch_with("tab-view", &format!("tabs-{n}"), |page| {
        self::tab(n, t, tab, true).draw(page);
    });
}

/// What is only there once in a window goes to where its other tabs are, or with it.
pub fn forget_window(n: u64, page: &mut Page) {
    for name in ["finding", "screen", "front"] {
        page.remove("view", &format!("{name}-{n}"));
    }
}

const HOLD_CLASS: &str = "w-full flex-1 min-h-0 flex-col";
const STAGE_CLASS: &str =
    "relative w-full flex-1 min-h-0 border-t border-line-faint rounded-b-concentric";
const FRONT_CLASS: &str =
    "absolute left-0 top-0 w-full h-full rounded-b-concentric pointer-events-none";

/// All about a tab but its page
fn tab(n: u64, t: u64, tab: &Tab, is_active: bool) -> Part {
    Part::new("tab", tab_id(n, t), |id, page| {
        let mut props = vec![
            val("label", tab.name()),
            match &tab.icon {
                Some(image) => image.prop("image"),
                None => val("icon", tab.symbol()),
            },
        ];
        flag_if(&mut props, "loading", tab.is_loading);
        flag_if(&mut props, "pinned", tab.is_pinned);
        if tab.is_audible {
            let sound = if tab.is_muted { "muted" } else { "playing" };
            props.push(val("sound", sound));
        }
        page.put_with("tab", id, &props, |page| {
            page.view(&format!("hold-{t}"), HOLD_CLASS, |page| {
                let stage = [val("class", STAGE_CLASS), val("events", "resize")];
                page.put_with("view", &format!("stage-{t}"), &stage, |page| {
                    blank(t, tab, is_active, page);
                });
            });
        });
    })
}

/// What there is to see of a tab in the overview if there is no picture of a page yet
fn blank(t: u64, tab: &Tab, is_active: bool, page: &mut Page) {
    let id = format!("blank-{t}");
    if is_active || !tab.is_ours() && tab.has_picture {
        return page.view(&id, "hidden", |_| ());
    }
    let class = "absolute left-0 top-0 w-full h-full flex-col items-center justify-center";
    page.view(&id, class, |page| {
        icon(
            &format!("blank-icon-{t}"),
            tab.symbol(),
            128,
            "opacity-50",
            page,
        );
    });
}

/// What the control for the tabs has to know about all of them
fn about_tabs(browser: &Browser, n: u64, window: &Window) -> Vec<Prop> {
    let order: Vec<String> = window.tabs.iter().map(|t| tab_id(n, *t)).collect();
    let is_vertical = browser.has_sidebar && !window.is_phone;
    let bar = match (window.is_full || window.is_phone, is_vertical) {
        (true, _) => "never",
        (_, true) => "always",
        _ => "auto",
    };
    vec![
        val("class", TABS_CLASS),
        val("variant", "bubble"),
        val("window", format!("w-{n}")),
        val("active", tab_id(n, window.active)),
        val("order", order.join(" ")),
        val("bar", bar),
        val(
            "orientation",
            if is_vertical {
                "vertical"
            } else {
                "horizontal"
            },
        ),
        val("sidebar-width", "220"),
        // Otherwise, there is one in the toolbar just above it.
        val("new", (is_vertical || window.is_phone).to_string()),
        val("group", if window.is_private { "private" } else { "" }),
        flag("overview"),
        flag("detachable"),
        flag("pinnable"),
    ]
}

fn page_class(is_seen: bool) -> Prop {
    let class = if is_seen {
        "absolute left-0 top-0 w-full h-full overflow-clip rounded-b-concentric bg-white"
    } else {
        "hidden"
    };
    val("class", class)
}

/// The place for the page of a tab
fn page(t: u64, page: &mut Page) {
    // `?page-contents` says what is on it.
    let mut props = vec![page_class(false), flag("focusable"), flag("page-contents")];
    props.extend(
        cards::input(false, "")
            .into_iter()
            .filter(|p| !matches!(p, Prop::Remove { .. })),
    );
    page.put("view", &format!("page-{t}"), &props);
}

pub fn all(browser: &Browser, n: u64, shown: &mut Shown, page: &mut Page) {
    let Some(window) = browser.at(n) else {
        return;
    };
    let Some(tab) = browser.tabs.get(&window.active) else {
        return;
    };
    if shown.place.replace(window.active) != Some(window.active) {
        // They have to leave the other tab before that may go.
        page.patch_with("view", &format!("hold-{}", window.active), |page| {
            page.view(&format!("finding-{n}"), "hidden", |_| ());
            page.patch_with("view", &format!("stage-{}", window.active), |page| {
                page.view(&format!("screen-{n}"), "hidden", |_| ());
                page.view(&format!("front-{n}"), FRONT_CLASS, |_| ());
            });
        });
    }
    let all = window.tabs.iter();
    let all: Vec<(u64, &Tab)> = all
        .filter_map(|t| Some((*t, browser.tabs.get(t)?)))
        .collect();
    let parts = all
        .iter()
        .map(|(t, tab)| self::tab(n, *t, tab, *t == window.active));
    let view = format!("tabs-{n}");
    shown
        .tabs
        .update_in("tab-view", &view, parts.collect(), page);
    let about = about_tabs(browser, n, window);
    if shown.about_tabs != about {
        page.patch("tab-view", &view, &about);
        shown.about_tabs = about;
    }
    shown.pages.retain(|t, _| window.tabs.contains(t));
    for (t, tab) in &all {
        let is_seen = !tab.is_ours() && browser.trouble.is_none();
        if shown.pages.insert(*t, is_seen) != Some(is_seen) {
            page.patch("view", &format!("page-{t}"), &[page_class(is_seen)]);
        }
    }
    let title = match window.is_private {
        true => format!("{} — Private", tab.name()),
        false => tab.name(),
    };
    if title != shown.title {
        page.patch(
            "app-window",
            &format!("w-{n}"),
            &[val("title", title.as_str())],
        );
        shown.title = title;
    }
    let is_web = tab.url.starts_with("https://") || tab.url.starts_with("http://");
    let doing = match is_web && !window.is_private && !tab.is_ours() {
        true => vec![val("url", tab.url.as_str()), val("title", tab.name())],
        false => Vec::new(),
    };
    shown.doing.show(&format!("w-{n}"), doing, page);
    let is_phone = window.is_phone;
    if shown.is_full.replace((window.is_full, is_phone)) != Some((window.is_full, is_phone)) {
        let is_hidden = window.is_full || is_phone;
        let class = if is_hidden { "hidden" } else { BAR_CLASS };
        page.patch("toolbar", &format!("bar-top-{n}"), &[val("class", class)]);
    }
    if shown.is_phone && !is_phone {
        // What is in it is in the toolbar at the top again.
        page.remove("view", &format!("foot-{n}"));
        let parts = [&mut shown.foot, &mut shown.buttons, &mut shown.small];
        parts.into_iter().for_each(Parts::clear);
        shown.over.clear();
        shown.foot_look = None;
    }
    let parts = match is_phone {
        true => Vec::new(),
        false => bar(browser, n, window, tab),
    };
    shown
        .bar
        .update_in("toolbar", &format!("bar-top-{n}"), parts, page);
    if is_phone != shown.is_phone {
        shown.is_phone = is_phone;
        let [area, corners] = if is_phone { ["0"; 2] } else { BELOW };
        let covered = [val("safe-area", area), val("safe-corners", corners)];
        page.patch("view", &format!("below-{n}"), &covered);
        if is_phone {
            shown.over.update(&format!("over-{n}"), Vec::new(), page);
            phone::foot(n, page);
        }
    }
    if is_phone {
        let look = (window.is_full, window.is_compact);
        if shown.foot_look.replace(look) != Some(look) {
            phone::look(n, window, page);
        }
        let parts = vec![address_field(n, window, tab), reload(n, tab)];
        shown.foot.update(&format!("foot-top-{n}"), parts, page);
        let buttons = phone::buttons(n, window, tab);
        shown
            .buttons
            .update_in("toolbar", &format!("foot-bar-{n}"), buttons, page);
        let small = phone::small(n, tab);
        shown.small.update(&format!("foot-small-{n}"), small, page);
    }

    let find_parts = window
        .finding
        .as_ref()
        .map(|text| find(n, text, tab))
        .unwrap_or_default();
    let class = if find_parts.is_empty() {
        "hidden"
    } else {
        "w-full h-10 phone:h-12 shrink-0 flex-row items-center gap-2 px-3 pb-1.5"
    };
    place(
        &mut shown.find,
        &format!("finding-{n}"),
        class,
        find_parts,
        page,
    );

    let (class, parts) = match (&browser.trouble, tab.is_history()) {
        (Some(trouble), _) => (
            "absolute left-0 top-0 w-full h-full flex-col items-center justify-center gap-3 p-6",
            no_engine(browser, n, trouble),
        ),
        (_, true) => (
            "absolute left-0 top-0 w-full h-full flex-col",
            history(browser, n),
        ),
        _ if tab.is_ours() => (
            "absolute left-0 top-0 w-full h-full",
            vec![start_page(browser, n, window)],
        ),
        _ => ("hidden", Vec::new()),
    };
    place(
        &mut shown.screen,
        &format!("screen-{n}"),
        class,
        parts,
        page,
    );
    if tab.is_history() && browser.trouble.is_none() {
        past(browser, n, window, &mut shown.past, page);
    } else {
        shown.past.clear();
    }

    let mut parts = Vec::new();
    if let Some(ask) = tab.asks.front() {
        parts.push(card(window.active, tab, ask));
    } else if let Some(installing) = &tab.installing {
        parts.push(install(window.active, tab, installing));
    } else if !tab.hint.is_empty() {
        parts.push(hint(n, &tab.hint));
    }
    if is_phone && !tab.is_ours() {
        parts.splice(0..0, phone::edges(n, tab));
    }
    shown.cards.update(&format!("front-{n}"), parts, page);
    let guesses = if window.guesses.is_empty() {
        Vec::new()
    } else {
        vec![guesses(n, window, browser.bar_height())]
    };
    let place = if is_phone { "foot-over" } else { "over" };
    shown.over.update(&format!("{place}-{n}"), guesses, page);
    shown.menus.update_in(
        "menu",
        &format!("bar-{n}"),
        menus(browser, n, window, tab),
        page,
    );
}

/// A view that is only there if there is something in it
fn place(parts: &mut Parts, id: &str, class: &str, new: Vec<Part>, page: &mut Page) {
    page.patch("view", id, &[val("class", class)]);
    parts.update(id, new, page);
}

fn icon(id: &str, name: &str, size: u32, class: &str, page: &mut Page) {
    let props = [
        val("name", name),
        val("size", size.to_string()),
        val("class", class),
    ];
    page.put("icon", id, &props);
}

fn bar(browser: &Browser, n: u64, window: &Window, tab: &Tab) -> Vec<Part> {
    let button = |name: &str, icon: &str, label: &str, is_disabled: bool, page: &mut Page| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", is_disabled);
        page.put("button", &format!("do-{name}-{n}"), &props);
    };
    let alone = |name: &'static str, icon: &'static str, label: &'static str, is_disabled: bool| {
        Part::new("button", format!("do-{name}-{n}"), |_, page| {
            button(name, icon, label, is_disabled, page)
        })
    };
    let past = Part::new("button-group", format!("steps-{n}"), |id, page| {
        page.put_with(
            "button-group",
            id,
            &[
                val("name", "past"),
                val("label", tr!("Back and Forward")),
                flag("separators"),
            ],
            |page| {
                button(
                    "back",
                    "sf:chevron.left fd:go-previous",
                    tr!("Back"),
                    !tab.can_back,
                    page,
                );
                button(
                    "forward",
                    "sf:chevron.right fd:go-next",
                    tr!("Forward"),
                    !tab.can_forward,
                    page,
                );
            },
        );
    });
    let field = Part::new("toolbar-item", format!("where-to-{n}"), |id, page| {
        let item = [
            val("name", "address"),
            val("label", tr!("Address")),
            flag("flexible"),
            flag("always"),
            flag("field"),
            val("min-width", "160"),
        ];
        page.put_with("toolbar-item", id, &item, |page| {
            address_field(n, window, tab).draw(page);
        });
    });
    let is_marked = browser.places.is_marked(&tab.url);
    let mark = match is_marked {
        true => alone(
            "mark",
            "sf:bookmark.fill fd:starred",
            tr!("Remove Bookmark"),
            false,
        ),
        false => alone(
            "mark",
            "sf:bookmark fd:non-starred",
            // Translators: The verb, on a button: bookmark this page
            tr!("Bookmark"),
            tab.is_ours() || address::is_blank(&tab.url),
        ),
    };
    let can_share = !tab.is_ours() && !address::is_blank(&tab.url);
    vec![
        past,
        reload(n, tab),
        field,
        mark,
        share::button(&format!("do-share-{n}"), can_share),
        alone("new-tab", "sf:plus fd:tab-new", tr!("New Tab"), false),
    ]
}

fn reload(n: u64, tab: &Tab) -> Part {
    let (name, icon, label, is_off) = match tab.is_loading {
        true => ("stop", "sf:xmark fd:process-stop", tr!("Stop"), false),
        false => (
            "reload",
            "sf:arrow.clockwise fd:view-refresh",
            tr!("Reload"),
            tab.is_ours(),
        ),
    };
    Part::new("button", format!("do-{name}-{n}"), |id, page| {
        let mut props = vec![
            val("name", name),
            val("label", label),
            val("icon", icon),
            val("variant", "bubble"),
            val("class", "shrink-0"),
        ];
        flag_if(&mut props, "disabled", is_off);
        page.put("button", id, &props);
    })
}

/// What is in the address field while nobody types there
pub fn shown_address(tab: &Tab) -> String {
    match tab.is_history() {
        true => String::new(),
        false => address::show(&tab.url),
    }
}

fn address_field(n: u64, window: &Window, tab: &Tab) -> Part {
    // What someone types stays while the page goes on.
    let value = match &window.typed {
        Some(_) => window.address.clone(),
        None => shown_address(tab),
    };
    Part::new("view", format!("address-box-{n}"), |id, page| {
        let around = [
            val("class", "w-full min-w-0 flex-row items-center"),
            val("events", "pointerup"),
        ];
        page.put_with("view", id, &around, |page| {
            let hint = match window.is_private {
                true => tr!("Private: search or enter address"),
                false => tr!("Search or enter address"),
            };
            let props = [
                val("value", &*value),
                val("placeholder", hint),
                val("purpose", "url"),
                val("events", "input,change"),
                val("variant", "bubble"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("text-field", &format!("address-{n}"), &props);
        });
    })
}

fn find(n: u64, text: &str, tab: &Tab) -> Vec<Part> {
    let field = Part::new("text-field", format!("find-{n}"), |id, page| {
        let props = [
            val("default-value", ""),
            val("placeholder", tr!("Find in page")),
            val("spelling", "off"),
            val("events", "input,change"),
            val("variant", "bubble"),
            val("class", "flex-1 min-w-0 max-w-[320px]"),
        ];
        page.put("text-field", id, &props);
    });
    let count = match tab.matches.filter(|_| !text.is_empty()) {
        Some((_, 0)) => tr!("Not found").to_owned(),
        Some((at, total)) => tr!("{number} of {total}", number = at + 1, total),
        None => String::new(),
    };
    let count = Part::new("text", format!("found-{n}"), |id, page| {
        page.text(id, &count, "text-xs text-fg-muted flex-1 min-w-0")
    });
    let button = |name: &'static str, icon: &'static str, label: &'static str| {
        Part::new("button", format!("do-{name}-{n}"), move |id, page| {
            page.put(
                "button",
                id,
                &[
                    val("label", label),
                    val("icon", icon),
                    val("variant", "bubble"),
                    val("size", "sm"),
                ],
            );
        })
    };
    vec![
        field,
        count,
        button("find-previous", "sf:chevron.up fd:go-up", tr!("Previous")),
        button("find-next", "sf:chevron.down fd:go-down", tr!("Next")),
        Part::new("button", format!("do-find-end-{n}"), |id, page| {
            let props = [
                val("label", tr!("Done")),
                val("sign", "close"),
                val("variant", "bubble"),
                val("size", "sm"),
            ];
            page.put("button", id, &props);
        }),
    ]
}

fn no_engine(browser: &Browser, n: u64, trouble: &str) -> Vec<Part> {
    let text = |id: &'static str, text: &str, class: &str| {
        Part::new("text", format!("{id}-{n}"), |id, page| {
            page.text(id, text, class)
        })
    };
    let button = |name: &'static str, label: &'static str, variant: &'static str| {
        Part::new("button", format!("do-{name}-{n}"), move |id, page| {
            page.put(
                "button",
                id,
                &[val("label", label), val("variant", variant)],
            )
        })
    };
    let small = "text-sm text-fg-muted text-center max-w-md";
    let big = "text-lg font-semibold text-fg text-center";
    let picture = Part::new("icon", format!("trouble-icon-{n}"), |id, page| {
        icon(id, "sf:globe fd:web-browser", 64, "opacity-60", page)
    });
    if browser.is_missing {
        let shown = browser.installer.shown();
        let class = "w-full flex-col items-center gap-3";
        let missing = Part::new("view", format!("component-{n}"), |id, page| {
            page.view(id, class, |page| shown.draw(&format!("-{n}"), page));
        });
        return vec![picture, missing];
    }
    vec![
        picture,
        text("trouble-title", tr!("Pages can’t be displayed"), big),
        text("trouble-note", trouble, small),
        button("again", tr!("Try Again"), "primary"),
    ]
}

/// Something to press, with a letter in a color that stays the same
fn tile(id: &str, title: &str, url: &str, page: &mut Page) {
    let site = address::site(url);
    let sum = site.bytes().fold(7u32, |sum, b| {
        sum.wrapping_mul(31).wrapping_add(u32::from(b))
    });
    let color = COLORS[(sum >> 3) as usize % COLORS.len()];
    let letter = site.chars().find(|c| c.is_alphanumeric());
    let letter: String = letter.map_or("•".into(), |c| c.to_uppercase().collect());
    page.press(
        id,
        "w-[104px] flex-col items-center gap-2 p-2 rounded-xl hover:bg-hover",
        |page| {
            let class = "w-14 h-14 rounded-2xl shrink-0 flex-row items-center justify-center";
            page.put_with(
                "view",
                &format!("{id}-badge"),
                &[val("class", class), val("background-color", color)],
                |page| {
                    page.text(
                        &format!("{id}-letter"),
                        &letter,
                        "text-2xl font-semibold text-white",
                    );
                },
            );
            page.view(&format!("{id}-name"), "w-full", |page| {
                page.text(
                    &format!("{id}-title"),
                    title,
                    "text-xs text-fg text-center truncate w-full",
                );
            });
        },
    );
}

/// All of the start page, which scrolls if there isn't enough space
fn start_page(browser: &Browser, n: u64, window: &Window) -> Part {
    let id = format!("start-{n}");
    Part::new("scroll-view", format!("{id}-scroll"), |_, page| {
        let class = "flex-col items-center px-6 py-8 gap-6";
        page.scroll(&id, "w-full h-full", class, |page| {
            let parts = start(browser, n, window).into_iter();
            parts.for_each(|part| part.draw(page));
        });
    })
}

/// What there is instead of a page in a new tab
fn start(browser: &Browser, n: u64, window: &Window) -> Vec<Part> {
    let wide = "w-full max-w-[720px] flex-col gap-2 shrink-0";
    if window.is_private {
        return vec![Part::new("view", format!("private-{n}"), |id, page| {
            page.view(
                id,
                "w-full max-w-md flex-col items-center gap-3 mt-20",
                |page| {
                    icon(
                        &format!("mask-{n}"),
                        "sf:eye.slash fd:view-private",
                        56,
                        "opacity-60",
                        page,
                    );
                    page.text(
                        &format!("mask-title-{n}"),
                        // Translators: The title of an empty tab in a private window
                        tr!("Private"),
                        "text-lg font-semibold text-fg",
                    );
                    let note = tr!("Your history and cookies aren’t kept. \
                            Websites, your employer and your internet provider can still see what you visit.");
                    page.text(
                        &format!("mask-note-{n}"),
                        note,
                        "text-sm text-fg-muted text-center",
                    );
                },
            );
        })];
    }
    let group = |id: &'static str, title: &'static str, tiles: Vec<(String, String, String)>| {
        Part::new("view", format!("{id}-{n}"), |id, page| {
            page.view(id, wide, |page| {
                page.text(
                    &format!("{id}-title"),
                    title,
                    "text-sm font-semibold text-fg-muted px-2",
                );
                page.view(
                    &format!("{id}-all"),
                    "w-full flex-row flex-wrap gap-1",
                    |page| {
                        for (id, title, url) in &tiles {
                            tile(id, title, url, page);
                        }
                    },
                );
            });
        })
    };
    let mut all = Vec::new();
    let marks = browser
        .places
        .marks
        .iter()
        .enumerate()
        .take(24)
        .map(|(i, m)| (format!("mark-{i}-{n}"), m.title.clone(), m.url.clone()));
    let marks: Vec<_> = marks.collect();
    let often = browser.places.often(OFTEN).into_iter().enumerate();
    let often: Vec<_> = often
        .map(|(i, p)| {
            (
                format!("often-{i}-{n}"),
                address::site(&p.url).to_owned(),
                p.url,
            )
        })
        .collect();
    if marks.is_empty() && often.is_empty() {
        all.push(Part::new("view", format!("welcome-{n}"), |id, page| {
            page.view(id, "flex-col items-center gap-3 mt-20", |page| {
                icon(
                    &format!("welcome-icon-{n}"),
                    "sf:globe fd:web-browser",
                    56,
                    "opacity-60",
                    page,
                );
                page.text(
                    &format!("welcome-text-{n}"),
                    tr!("Your bookmarks and frequently visited websites appear here"),
                    "text-sm text-fg-muted text-center",
                );
            });
        }));
    }
    if !marks.is_empty() {
        all.push(group("marks", tr!("Bookmarks"), marks));
    }
    if !often.is_empty() {
        all.push(group("oftens", tr!("Frequently Visited"), often));
    }
    if !browser.places.before.is_empty() {
        let count: usize = browser.places.before.iter().map(Vec::len).sum();
        let label = trn!(
            "Reopen Tab from Last Time",
            "Reopen {count} Tabs from Last Time",
            count
        );
        all.push(Part::new(
            "button",
            format!("do-restore-{n}"),
            |id, page| {
                page.put(
                    "button",
                    id,
                    &[val("label", label), val("variant", "ghost")],
                )
            },
        ));
    }
    all
}

fn history(browser: &Browser, n: u64) -> Vec<Part> {
    let count = browser.past(n).len();
    let top = Part::new("view", format!("past-top-{n}"), |id, page| {
        page.view(
            id,
            "w-full flex-row items-center gap-3 px-5 py-3 shrink-0",
            |page| {
                page.text(
                    &format!("past-title-{n}"),
                    tr!("History"),
                    "text-xl font-semibold text-fg flex-1 min-w-0",
                );
                let props = [
                    val("placeholder", tr!("Search")),
                    val("purpose", "search"),
                    val("spelling", "off"),
                    val("events", "input"),
                    val("class", "w-56 phone:w-0 phone:flex-1"),
                ];
                page.put("text-field", &format!("sought-{n}"), &props);
                page.put(
                    "button",
                    &format!("do-forget-{n}"),
                    &[val("label", tr!("Clear")), val("variant", "default")],
                );
            },
        );
    });
    let list = Part::new("list-view", format!("past-{n}"), |id, page| {
        let props = [
            val("count", "0"),
            val("item-height", ROW.to_string()),
            val("class", "w-full flex-1 min-h-0 px-2"),
        ];
        page.put("list-view", id, &props);
    });
    let mut all = vec![top];
    if count > 0 {
        all.push(list);
    } else {
        all.push(Part::new("text", format!("past-none-{n}"), |id, page| {
            page.text(id, tr!("No history found"), "text-sm text-fg-muted px-5")
        }));
    }
    all
}

fn past(browser: &Browser, n: u64, window: &Window, parts: &mut Parts, page: &mut Page) {
    let all = browser.past(n);
    if all.is_empty() {
        return parts.clear();
    }
    let id = format!("past-{n}");
    page.patch("list-view", &id, &[val("count", all.len().to_string())]);
    let range = window.range.0.min(all.len())..window.range.1.min(all.len());
    let now = (browser.now)();
    let items = range.map(|i| {
        let visited = all[i];
        Part::new("list-item", format!("was-{i}-{n}"), |id, page| {
            let props = [
                val("index", i.to_string()),
                val("class", "w-full h-full flex-row items-center px-3 gap-3"),
            ];
            page.put_with("list-item", id, &props, |page| {
                page.view(&format!("{id}-text"), "flex-1 min-w-0 flex-col", |page| {
                    let title = if visited.title.is_empty() {
                        address::site(&visited.url)
                    } else {
                        &visited.title
                    };
                    page.text(
                        &format!("{id}-title"),
                        title,
                        "text-sm text-fg truncate w-full",
                    );
                    page.text(
                        &format!("{id}-url"),
                        &address::show(&visited.url),
                        "text-xs text-fg-muted truncate w-full",
                    );
                });
                page.text(
                    &format!("{id}-when"),
                    &formats::capital(&formats::ago(now, visited.time)),
                    "text-xs text-fg-faint shrink-0",
                );
            });
        })
    });
    parts.update_in("list-view", &id, items.collect(), page);
}

/// What a page wants to know, in front of it
fn card(t: u64, tab: &Tab, ask: &crate::asks::Ask) -> Part {
    Part::new("view", format!("veil-{t}"), |id, page| {
        let class = "absolute left-0 top-0 w-full h-full flex-col items-center bg-black/25 rounded-b-concentric pointer-events-auto p-4 pt-10";
        page.put_with(
            "view",
            id,
            &[val("class", class), val("events", "pointerdown")],
            |page| {
                cards::card("", t, &tab.url, ask, page);
            },
        );
    })
}

/// Whether a website should be an app
fn install(t: u64, tab: &Tab, installing: &Installing) -> Part {
    Part::new("view", format!("veil-app-{t}"), |id, page| {
        let class = "absolute left-0 top-0 w-full h-full flex-col items-center bg-black/25 rounded-b-concentric pointer-events-auto p-4 pt-10";
        let props = [val("class", class), val("events", "pointerdown")];
        page.put_with("view", id, &props, |page| {
            let class = "w-[380px] max-w-full flex-col gap-3 p-card skin-prompt";
            let props = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put_with("view", &format!("install-{t}"), &props, |page| {
                let id = |name: &str| format!("app-{name}-{t}");
                let class = "text-sm font-semibold text-fg w-full";
                page.text(&id("title"), tr!("Install as App"), class);
                let site = address::site(&tab.url);
                let (note, can) = match &installing.found {
                    None => (tr!("Checking {site}…", site), false),
                    Some(Err(error)) => (error.clone(), false),
                    Some(Ok(found)) => {
                        let what = match (installing.is_there, found.is_app) {
                            (true, _) => tr!("This app is already installed. Its name, icon and other details will be updated."),
                            (_, true) => tr!("The app gets its own window and icon."),
                            (_, false) => tr!("This website isn’t designed as an app, but it can still get its own window and icon."),
                        };
                        let more = tr!("You may have to sign in again, as apps don’t share data with the browser.");
                        (format!("{what} {more}"), true)
                    }
                };
                if can {
                    page.view(&id("row"), "w-full flex-row items-center gap-3", |page| {
                        if let Some(icon) = &installing.icon {
                            let props = [
                                val("class", "w-12 h-12 shrink-0"),
                                icon.prop("background-image"),
                            ];
                            page.put("view", &id("icon"), &props);
                        }
                        let props = [
                            val("default-value", &*installing.name),
                            val("placeholder", tr!("Name")),
                            val("spelling", "off"),
                            val("events", "input,change"),
                            val("class", "flex-1 min-w-0"),
                        ];
                        page.put("text-field", &id("name"), &props);
                    });
                }
                let class = "text-sm text-fg-muted w-full break-words";
                page.text(&id("note"), &note, class);
                let class = "w-full flex-row justify-end gap-buttons pt-1";
                page.view(&id("buttons"), class, |page| {
                    page.put("button", &format!("no-app-{t}"), &[val("label", tr!("Cancel"))]);
                    if can {
                        let props = [val("label", tr!("Install")), val("variant", "primary")];
                        page.put("button", &format!("add-app-{t}"), &props);
                    }
                });
            });
        });
    })
}

/// Where a link goes
fn hint(n: u64, text: &str) -> Part {
    Part::new("view", format!("hint-{n}"), |id, page| {
        let class = "absolute left-0 bottom-0 max-w-[70%] px-2.5 py-1 rounded-tr-lg bg-raised border-t border-e border-line-faint";
        page.view(id, class, |page| {
            page.text(
                &format!("hint-text-{n}"),
                &byo_kit::page::shorten(text, 110),
                "text-xs text-fg-muted truncate w-full",
            )
        });
    })
}

fn guesses(n: u64, window: &Window, bar: f64) -> Part {
    Part::new("view", format!("guesses-{n}"), |id, page| {
        let (left, width) = window.field.unwrap_or_default();
        // On a phone, they grow upward from the field, so the best one is the closest to the thumb.
        let class =
            "w-full flex-col-reverse p-2 bg-surface border-t border-line-faint pointer-events-auto";
        let above = [val("class", class), val("events", "pointerdown")];
        let most = if window.is_phone {
            PHONE_GUESSES
        } else {
            usize::MAX
        };
        // Until it is known where the field is
        let (left, width) = if width > 0.0 {
            (left, width)
        } else {
            (window.size.0 * 0.2, window.size.0 * 0.6)
        };
        let props = [
            val(
                "class",
                "absolute flex-col p-1.5 skin-floating-list pointer-events-auto",
            ),
            val("left", format!("{left:.0}")),
            val("top", format!("{:.0}", bar - 6.0)),
            val("width", format!("{:.0}", width.max(280.0))),
            val("events", "pointerdown"),
        ];
        let props = if window.is_phone {
            &above[..]
        } else {
            &props[..]
        };
        page.put_with("view", id, props, |page| {
            for (i, guess) in window.guesses.iter().enumerate().take(most) {
                let is_it = i == window.guess;
                let look = if is_it { "bg-accent" } else { "hover:bg-hover" };
                let (color, faint) = if is_it {
                    ("text-on-accent", "text-on-accent opacity-80")
                } else {
                    ("text-fg", "text-fg-muted")
                };
                page.press(
                    &format!("guess-{i}-{n}"),
                    &format!("w-full h-8 phone:h-11 flex-row items-center gap-2.5 px-2.5 rounded-lg {look}"),
                    |page| {
                        icon(
                            &format!("guess-icon-{i}-{n}"),
                            guess.icon,
                            16,
                            "shrink-0 opacity-80",
                            page,
                        );
                        page.view(&format!("guess-label-{i}-{n}"), "min-w-0 shrink", |page| {
                            page.text(
                                &format!("guess-text-{i}-{n}"),
                                &byo_kit::page::cut(&guess.label, 90),
                                &format!("text-sm truncate {color}"),
                            );
                        });
                        if !guess.note.is_empty() {
                            page.view(&format!("guess-side-{i}-{n}"), "flex-1 min-w-0", |page| {
                                page.text(
                                    &format!("guess-note-{i}-{n}"),
                                    &guess.note,
                                    &format!("text-xs truncate w-full {faint}"),
                                );
                            });
                        }
                    },
                );
            }
        });
    })
}

/// The menu of the right button in a page. `words` is what comes first and last in it.
pub fn context(
    browser: &Browser,
    t: u64,
    request: &Value,
    [first, last]: &[Vec<text_tools::Item>; 2],
    page: &mut Page,
) {
    let Some(tab) = browser.tabs.get(&t) else {
        return;
    };
    let mut groups: Vec<Vec<(&str, String)>> = Vec::new();
    let own = |all: &[(&'static str, &str)]| {
        all.iter()
            .map(|(name, label)| (*name, (*label).to_owned()))
            .collect::<Vec<_>>()
    };
    let (link, thing) = (request.get("link_navigation"), request.get("navigation"));
    let selected = request.get("selected_text").text();
    let is_editable = request.get("is_editable").flag();
    if link.exists() {
        groups.push(own(&[
            ("link-tab", tr!("Open Link in New Tab")),
            ("link-window", tr!("Open Link in New Window")),
            ("link-private", tr!("Open Link in Private Window")),
        ]));
        groups.push(own(&[
            ("link-copy", tr!("Copy Link")),
            ("link-share", tr!("Share…")),
            ("link-save", tr!("Save Link As…")),
        ]));
    }
    if thing.exists() && request.get("kind").is("Image") {
        let mut all = own(&[
            ("thing-tab", tr!("Open Image in New Tab")),
            ("thing-save", tr!("Save Image As…")),
        ]);
        if request.get("image_can_be_copied").flag() {
            all.push(("image-copy", tr!("Copy Image").into()));
        }
        groups.push(all);
    }
    let media = request.get("media");
    if media.exists() {
        let is = |name: &str| media.get(name).flag();
        let mut all = own(&[
            (
                "media-play",
                if is("is_playing") {
                    tr!("Pause")
                } else {
                    tr!("Play")
                },
            ),
            (
                "media-mute",
                if is("is_muted") {
                    tr!("Unmute")
                } else {
                    tr!("Mute")
                },
            ),
            (
                "media-loop",
                if is("is_looping") {
                    tr!("Stop Repeating")
                } else {
                    tr!("Repeat")
                },
            ),
            (
                "media-controls",
                if is("has_user_agent_controls") {
                    tr!("Hide Controls")
                } else {
                    tr!("Show Controls")
                },
            ),
        ]);
        if is("is_video") {
            all.push(("media-full", tr!("Full Screen").into()));
        }
        groups.push(all);
        if thing.exists() {
            groups.push(own(&[
                ("thing-tab", tr!("Open in New Tab")),
                ("thing-save", tr!("Save As…")),
            ]));
        }
    }
    if is_editable {
        groups.push(own(&[("undo", tr!("Undo")), ("redo", tr!("Redo"))]));
        groups.push(own(&[
            ("cut", tr!("Cut")),
            ("copy", tr!("Copy")),
            ("paste", tr!("Paste")),
            ("select-all", tr!("Select All")),
        ]));
        groups.push(own(&[("fill", tr!("Fill Password…"))]));
    } else if !selected.trim().is_empty() {
        let words = byo_kit::page::cut(
            &selected.split_whitespace().collect::<Vec<_>>().join(" "),
            24,
        );
        groups.push(vec![
            ("copy", tr!("Copy").into()),
            ("search", tr!("Search the Web for “{words}”", words)),
        ]);
    }
    if tab.over.has_some()
        && let Some(edit) = (groups.iter_mut()).find(|g| g.iter().any(|(name, _)| *name == "copy"))
    {
        edit.push(("deselect", tr!("Deselect").into()));
    }
    if groups.is_empty() {
        groups.push(own(&[
            ("back", tr!("Back")),
            ("forward", tr!("Forward")),
            ("reload", tr!("Reload")),
        ]));
        groups.push(own(&[
            ("mark", tr!("Bookmark This Page")),
            ("select-all", tr!("Select All")),
            ("source", tr!("Show Page Source")),
        ]));
    }
    let id_of = |name: &str| format!("ctx-{name}-{t}");
    text_tools::draw(page, first, &id_of);
    for (i, group) in groups.iter().enumerate() {
        if i > 0 {
            page.put(
                "menu-item",
                &format!("ctx-line-{i}-{t}"),
                &[val("type", "separator")],
            );
        }
        for (name, label) in group {
            let mut props = vec![val("label", label.as_str())];
            let is_off = match *name {
                "back" => !tab.can_back,
                "forward" => !tab.can_forward,
                _ => false,
            };
            flag_if(&mut props, "disabled", is_off);
            page.put("menu-item", &format!("ctx-{name}-{t}"), &props);
        }
    }
    text_tools::draw(page, last, &id_of);
}

/// What can be done with the text of the page, at the end of the menu Edit
fn text_menu(browser: &Browser, n: u64, window: &Window, page: &mut Page) {
    let Some(here) = browser.here(window.active, "") else {
        return;
    };
    let tools = browser.words.tools();
    let id_of = |name: &str| format!("menu-{name}-{n}");
    let mut items = Vec::new();
    if tools.dictionary().is_some() {
        items.push(text_tools::Item::new("look-up", tr!("Look Up Selection")));
    }
    if browser.words.can_write(&here) {
        // The line is only for menus where it comes after something else.
        items.extend(tools.writing(here.can_change).into_iter().skip(1));
    }
    if !items.is_empty() {
        text_tools::draw(page, &[text_tools::Item::Line("text-line")], &id_of);
        text_tools::draw(page, &items, &id_of);
    }
    if window.is_addressing {
        // These are about the address then, and it says itself what is possible.
        return;
    }
    let [on, off] = browser.words.standards(&here);
    let labels = [
        ("speak", tr!("Start Speaking")),
        ("stop-speaking", tr!("Stop Speaking")),
        ("dictate", tr!("Start Dictation")),
    ];
    let all = labels.iter();
    let all: Vec<_> = all
        .filter(|(name, _)| on.contains(name) || off.contains(name))
        .collect();
    if !all.is_empty() {
        text_tools::draw(page, &[text_tools::Item::Line("speech-line")], &id_of);
    }
    for (name, label) in all {
        let mut props = vec![val("label", *label)];
        props.extend(byo_kit::bar::standard("Edit", name));
        flag_if(&mut props, "disabled", off.contains(name));
        page.put("menu-item", &id_of(name), &props);
    }
}

fn menus(browser: &Browser, n: u64, window: &Window, tab: &Tab) -> Vec<Part> {
    let has_page = !tab.is_ours();
    let is_possible = |name: &str| match name {
        "back" => tab.can_back,
        "forward" => tab.can_forward,
        "stop" => tab.is_loading,
        "reload" | "reload-all" | "zoom-in" | "zoom-out" | "zoom-none" | "source" | "mute"
        | "find" | "find-next" | "find-previous" | "fill" => has_page,
        "mark" | "share" => has_page && !address::is_blank(&tab.url),
        "install" => {
            // Others can be read and changed by anyone in the network.
            let url = byo_webview::url::Url::parse(&tab.url);
            has_page && !window.is_private && url.is_some_and(|url| url.is_safe())
        }
        "history" => !window.is_private,
        "previous-tab" | "next-tab" => window.tabs.len() > 1,
        "restore" => !browser.places.before.is_empty(),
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
                            page.put(
                                "menu-item",
                                &format!("line-{title}-{i}-{n}"),
                                &[val("type", "separator")],
                            );
                            continue;
                        }
                        let is_on = match *name {
                            "mute" => Some(tab.is_muted),
                            "mark" => Some(browser.places.is_marked(&tab.url)),
                            "sidebar" => Some(browser.has_sidebar),
                            "pin" => Some(tab.is_pinned),
                            _ => None,
                        };
                        let mut props = vec![val("label", *label)];
                        if let Some(is_on) = is_on {
                            props.push(val("type", "checkbox"));
                            flag_if(&mut props, "checked", is_on);
                        }
                        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                        props.extend(byo_kit::bar::standard(title, name));
                        flag_if(&mut props, "disabled", !is_possible(name));
                        page.put("menu-item", &format!("menu-{name}-{n}"), &props);
                    }
                    if *title == "Edit" {
                        text_menu(browser, n, window, page);
                    }
                    if *title == "Bookmarks" && !browser.places.marks.is_empty() {
                        page.put(
                            "menu-item",
                            &format!("line-marks-{n}"),
                            &[val("type", "separator")],
                        );
                        for (i, mark) in browser.places.marks.iter().enumerate().take(60) {
                            let label = byo_kit::page::shorten(&mark.title, 50);
                            page.put(
                                "menu-item",
                                &format!("menu-go-{i}-{n}"),
                                &[val("label", label)],
                            );
                        }
                    }
                },
            );
        })
    });
    all.collect()
}
