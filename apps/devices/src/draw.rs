//! The window around the pages: the sidebar with devices, the toolbar and the menus.

use byo::Prop;
use byo_devices_pages::{ACTIONS, Pages, Place, name_of, words};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, Sent, flag_if};
use byo_kit::{menus, split};
use byo_kit::{tr, tr_later, trc_later};

use crate::{APP, App};

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("add-device", tr_later!("Add Device…"), "Ctrl+N"),
            ("add-person", tr_later!("Add Person…"), "Ctrl+Shift+N"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (trc_later!("menu", "Edit"), &[]),
    (
        trc_later!("menu", "Device"),
        &[
            // Translators: The verb: shows the files of another device
            ("files", tr_later!("Open Files"), "Ctrl+Shift+F"),
            ("terminal", tr_later!("Open Terminal"), ""),
            // Translators: The verb: shows the apps of another device
            ("apps", tr_later!("Open Apps"), ""),
            ("desktop", tr_later!("Show Screen"), ""),
            ("input", tr_later!("Use as Trackpad and Keyboard"), ""),
            ("send", tr_later!("Send…"), "Ctrl+Shift+S"),
            LINE,
            // Translators: Makes the other device play a sound so that it can be found
            ("ring", tr_later!("Ring"), ""),
            ("lost", tr_later!("Lost Device…"), ""),
            LINE,
            ("device-settings", tr_later!("Settings…"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Full Screen"), "Ctrl+Alt+F"),
        ],
    ),
];

const PLUS: &str = "sf:plus fd:list-add";
const DEVICES: &str = "sf:laptopcomputer.and.iphone fd:computer-laptop fd:computer";
const WARNING: &str = "sf:exclamationmark.triangle fd:dialog-warning";

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    sent: Sent,
    bar: Parts,
    places: Parts,
    below: Parts,
    page: Parts,
    titles: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Devices")),
        val("app-id", APP),
        val("width", "800"),
        val("height", "560"),
        val("min-width", "340"),
        val("min-height", "320"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [
        val("class", byo_kit::page::WINDOW),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    let rest = byo_kit::page::below_toolbar();
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class =
                "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.put_with("navigation-view", "nav", &navigation(None), |page| {
                    page.slot("sidebar", |page| {
                        let class = "w-full h-full flex-col skin-sidebar-back rounded-es-concentric";
                        page.view("side", class, |page| {
                            let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                            page.put("source-list", "places", &list);
                            let class = "w-full shrink-0 flex-row p-2 pb-safe-offset-2";
                            page.view("side-below", class, |_| ());
                        });
                    });
                    let class = "flex-col items-center px-5 pt-5 pb-safe-offset-5";
                    page.scroll("page", "w-full h-full", class, |page| {
                        // Other programs can't allow themselves anything by pressing what is in here.
                        let all = [
                            val("class", "w-full max-w-2xl flex-col gap-3 flex-1"),
                            flag("only-people"),
                        ];
                        page.put_with("view", "all", &all, |_| ());
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn navigation(app: Option<&App>) -> Vec<Prop> {
    let is_ready = app.is_some_and(|a| a.pages.model().is_ready());
    let is_choosing = is_ready && app.is_some_and(|a| a.is_choosing);
    let title = app.filter(|_| is_ready);
    let title = title.map(|a| a.pages.title(a.pages.place()));
    let mut props = vec![
        val("route", app.map_or_else(|| "/".into(), App::route)),
        val("toolbar", "bar-top"),
        val("title", title.unwrap_or_else(|| tr!("Devices").to_owned())),
        val("sidebar-title", tr!("Devices")),
        val("class", "w-full h-full"),
        val("showing", if is_choosing { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "220"),
        flag("collapsible"),
    ];
    // Without an account, there is nothing to choose from.
    props.extend(match is_ready {
        true => [Prop::remove("panes"), Prop::remove("can-go-back")],
        false => [val("panes", "content"), val("can-go-back", "false")],
    });
    props
}

impl Drawn {
    pub fn update(&mut self, app: &App, page: &mut Page) {
        let nav = navigation(Some(app));
        self.sent.patch("navigation-view", "nav", &nav, page);
        self.bar.update_in("toolbar", "bar-top", toolbar(app), page);
        let rows = rows(&app.pages);
        let at = rows
            .iter()
            .position(|r| r.place.as_ref() == Some(app.pages.place()));
        let list = [
            val("count", rows.len().to_string()),
            val("selected", at.map_or(String::new(), |i| i.to_string())),
        ];
        self.sent.patch("source-list", "places", &list, page);
        let items = rows.iter().enumerate().map(|(i, row)| side(i, row));
        self.places
            .update_in("source-list", "places", items.collect(), page);
        self.below.update("side-below", below(app), page);
        self.page.update("all", app.pages.parts(), page);
        self.titles.update_in("menu", "bar", titles(app), page);
    }
}

/// Something at the left
struct Row {
    /// Nothing for a heading
    place: Option<Place>,
    label: String,
    icon: &'static str,
    detail: String,
    badge: usize,
}

fn heading(label: &str) -> Row {
    Row {
        place: None,
        label: label.to_owned(),
        icon: "",
        detail: String::new(),
        badge: 0,
    }
}

fn entry(place: Place, label: &str, icon: &'static str) -> Row {
    Row {
        place: Some(place),
        icon,
        ..heading(label)
    }
}

fn rows(pages: &Pages) -> Vec<Row> {
    let model = pages.model();
    if !model.is_ready() {
        return Vec::new();
    }
    let this = words::icon(model.this().map_or("", |d| &*d.kind));
    let mut all = vec![entry(Place::This, tr!("This Device"), this)];

    let own = model.own_devices().into_iter().filter(|d| !d.is_this);
    let own = own.map(|d| {
        let mut row = entry(Place::Device(d.id.clone()), &d.name, words::icon(&d.kind));
        if d.is_unconfirmed {
            // Translators: The state of a device
            (row.icon, row.detail) = (WARNING, tr!("Not confirmed").to_owned());
        } else if !d.lost.is_empty() {
            // Translators: The state of a device that its owner can’t find
            row.detail = tr!("Lost").to_owned();
        }
        row
    });
    let theirs = model.devices.iter().filter(|d| {
        let is_of_other = !d.is_own || d.is_shared;
        d.is_guest || is_of_other && !d.is_this && ACTIONS.iter().any(|a| a.is_there(d))
    });
    let theirs = theirs.map(|d| {
        let mut row = entry(Place::Device(d.id.clone()), &d.name, words::icon(&d.kind));
        // Whose it is
        let person = model.person(&d.person);
        row.detail = person.map_or(String::new(), |p| p.name.clone());
        row
    });
    let waiting = pages.waiting(false).into_iter();
    let waiting = waiting.map(|i| entry(Place::Invite(i.id.clone()), name_of(i), DEVICES));

    let parts: [(&str, Vec<Row>); 3] = [
        (tr!("My Devices"), own.collect()),
        (tr!("Shared with Me"), theirs.collect()),
        (tr!("Nearby"), waiting.collect()),
    ];
    for (label, rows) in parts {
        if rows.is_empty() {
            continue;
        }
        all.push(Row {
            // Only these wait for someone.
            badge: if label == tr!("Nearby") {
                rows.len()
            } else {
                0
            },
            ..heading(label)
        });
        all.extend(rows);
    }
    all
}

/// What is chosen with a line of the sidebar
/// Whether it is in the list
pub fn has(pages: &Pages, place: &Place) -> bool {
    let rows = rows(pages);
    rows.iter().any(|row| row.place.as_ref() == Some(place))
}

pub fn place_at(pages: &Pages, at: usize) -> Option<Place> {
    rows(pages).into_iter().nth(at)?.place
}

fn side(i: usize, row: &Row) -> Part {
    Part::new("source-item", format!("place-{i}"), |id, page| {
        let mut props = vec![val("index", i.to_string()), val("label", &*row.label)];
        flag_if(&mut props, "heading", row.place.is_none());
        let more = [("icon", row.icon), ("detail", &*row.detail)];
        let more = more.into_iter().filter(|(_, value)| !value.is_empty());
        props.extend(more.map(|(name, value)| val(name, value)));
        props.extend((row.badge > 0).then(|| val("badge", row.badge.to_string())));
        page.put("source-item", id, &props);
    })
}

/// All about the account and people is in Settings.
fn below(app: &App) -> Vec<Part> {
    let is_ready = app.pages.model().is_ready();
    let button = is_ready.then(|| {
        Part::new("button", "go-account", |id, page| {
            let props = [
                val("label", tr!("Account…")),
                val("variant", "ghost"),
                val("size", "sm"),
            ];
            page.put("button", id, &props);
        })
    });
    button.into_iter().collect()
}

fn toolbar(app: &App) -> Vec<Part> {
    let is_ready = app.pages.model().is_ready();
    let toggle = (is_ready && !app.is_narrow()).then(|| split::toggle("nav"));
    let space = Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    });
    let add = Part::new("button", "do-add-device", |id, page| {
        let mut props = vec![
            val("name", "add-device"),
            val("label", tr!("Add Device")),
            val("icon", PLUS),
        ];
        flag_if(&mut props, "disabled", !app.pages.can("add-device"));
        page.put("button", id, &props);
    });
    toggle.into_iter().chain([space, add]).collect()
}

fn titles(app: &App) -> Vec<Part> {
    menus::draw(byo_kit::here!(), &MENUS, |item| {
        let is_ours = matches!(item.name, "close" | "toolbar" | "full");
        item.disable(!is_ours && !app.pages.can(item.name));
    })
}
