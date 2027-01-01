//! What the window looks like.

use byo::Prop;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::empty::Empty;
use byo_kit::linked::Device;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, Sheet, flag_if};
use byo_kit::{form, split};
use byo_kit::{tr, tr_later, trc, trc_later, trn};

use super::{APP, App, Computer, Entry, Running};

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("add", tr_later!("Add Computer…"), "Ctrl+N"),
            ("run", tr_later!("Run Command…"), "Ctrl+Shift+R"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[("remove", tr_later!("Remove Computer…"), "Ctrl+Backspace")],
    ),
    (
        trc_later!("menu", "Computer"),
        &[
            ("connect", tr_later!("Connect"), "Ctrl+K"),
            ("disconnect", tr_later!("Disconnect"), "Ctrl+Shift+K"),
            LINE,
            ("files", tr_later!("Show in Files"), "Ctrl+Shift+F"),
            ("refresh", tr_later!("Refresh Apps"), "Ctrl+R"),
            LINE,
            ("install", tr_later!("Install Helper…"), ""),
            LINE,
            (
                "terminals",
                tr_later!("Use Linked Devices in Terminals"),
                "",
            ),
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

const ADD: &str = "sf:plus fd:list-add";
const RUN: &str = "sf:terminal fd:system-run";
const FILES: &str = "sf:folder fd:folder-remote";
const COMPUTER: &str = "sf:network fd:network-server";
const LOST: &str = "sf:exclamationmark.triangle fd:dialog-warning";
/// So many devices of others fit into the sheet.
const MOST_DEVICES: usize = 4;

const UNKNOWN: &str = "sf:app fd:application-x-executable";

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    sent: byo_kit::page::Sent,
    bar: Parts,
    sides: Parts,
    page: Parts,
    titles: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Remote Apps")),
        val("app-id", APP),
        val("width", "820"),
        val("height", "600"),
        val("min-width", "340"),
        val("min-height", "320"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let class = byo_kit::page::WINDOW;
    let body = [
        val("class", class),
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
                            page.put("source-list", "computers", &list);
                        });
                    });
                    let class = "flex-col items-center px-5 pt-5 pb-safe-offset-5";
                    page.scroll("sheet", "w-full h-full", class, |page| {
                        page.view("all", "w-full max-w-2xl flex-col gap-5 flex-1", |_| ());
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn navigation(app: Option<&App>) -> [Prop; 9] {
    let is_choosing = app.is_none_or(|a| a.is_choosing);
    let computer = app.and_then(App::computer);
    [
        val("route", app.map_or_else(|| "/".into(), App::route)),
        val("toolbar", "bar-top"),
        val("title", computer.map_or(tr!("Remote Apps"), |c| &*c.name)),
        val("sidebar-title", tr!("Remote Apps")),
        val("class", "w-full h-full"),
        val("showing", if is_choosing { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "220"),
        flag("collapsible"),
    ]
}

impl Drawn {
    pub fn update(&mut self, app: &App, page: &mut Page) {
        self.sent
            .patch("navigation-view", "nav", &navigation(Some(app)), page);
        self.bar.update_in("toolbar", "bar-top", toolbar(app), page);
        let list = [
            val("count", app.computers.len().to_string()),
            val(
                "selected",
                app.at().map_or(String::new(), |i| i.to_string()),
            ),
        ];
        self.sent.patch("source-list", "computers", &list, page);
        let sides = app.computers.iter().enumerate();
        let sides = sides.map(|(i, computer)| side(i, computer)).collect();
        self.sides
            .update_in("source-list", "computers", sides, page);
        self.page.update("all", content(app), page);
        self.titles.update_in("menu", "bar", titles(app), page);
    }
}

/// `variant` can be nothing.
fn button(id: &str, label: &str, variant: &str, size: &str, page: &mut Page) {
    let mut props = vec![val("label", label), val("class", "shrink-0")];
    props.extend((!variant.is_empty()).then(|| val("variant", variant)));
    props.extend((!size.is_empty()).then(|| val("size", size)));
    page.put("button", id, &props);
}

fn is_connected(computer: &Computer) -> bool {
    computer.state == "connected"
}

fn is_busy(computer: &Computer) -> bool {
    matches!(&*computer.state, "connecting" | "lost") || computer.is_trying
}

fn toolbar(app: &App) -> Vec<Part> {
    let button = |name: &'static str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !can(app, name));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let toggle = (!app.is_narrow()).then(|| split::toggle("nav"));
    let rest = [
        button("add", ADD, tr!("Add Computer")),
        Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }),
        button("run", RUN, tr!("Run Command")),
        button("files", FILES, tr!("Show in Files")),
    ];
    toggle.into_iter().chain(rest).collect()
}

fn side(i: usize, computer: &Computer) -> Part {
    Part::new("source-item", format!("computer-{i}"), |id, page| {
        let icon = if computer.state == "lost" {
            LOST
        } else {
            COMPUTER
        };
        let mut props = vec![
            val("index", i.to_string()),
            val("label", &*computer.name),
            val("icon", icon),
        ];
        let state = state_of(computer);
        if computer.state != "off" {
            props.push(val("detail", state));
        }
        page.put("source-item", id, &props);
    })
}

/// How it is with a computer, in a word or two
pub fn state_of(computer: &Computer) -> &'static str {
    match &*computer.state {
        "connected" if computer.is_silent => tr!("Not responding"),
        "connected" => tr!("Connected"),
        "connecting" => tr!("Connecting…"),
        "lost" if computer.is_trying => tr!("Reconnecting…"),
        "lost" => tr!("Connection lost"),
        "failed" => tr!("Can’t connect"),
        _ => tr!("Not connected"),
    }
}

// -- The page ---------------------------------------------------------------------------------

fn content(app: &App) -> Vec<Part> {
    if !app.is_there {
        return vec![nothing(tr!("The remote apps service isn’t running")).part("nothing")];
    }
    let Some(computer) = app.computer() else {
        let nothing = nothing(tr!("No Computers"))
            .note(tr!("Add a computer to use its apps and files over SSH."))
            .button("page-add", tr!("Add Computer…"), "primary");
        return vec![nothing.part("nothing")];
    };
    let mut all = vec![head(computer)];
    let running: Vec<&Running> = app.running_here().collect();
    if !running.is_empty() {
        all.push(open_apps(app, &running));
    }
    all.extend(helper(app, computer));
    let entries = app.entries();
    if !entries.is_empty() {
        all.push(apps(computer, entries));
    } else if is_connected(computer) && computer.helper == "installed" {
        let nothing =
            nothing(tr!("No Apps")).note(tr!("Only apps that work with BYO/OS are shown."));
        all.push(nothing.part("nothing"));
    }
    all
}

fn nothing(title: &str) -> Empty {
    Empty::new(title).icon(COMPUTER)
}

fn head(computer: &Computer) -> Part {
    let mut state = state_of(computer).to_owned();
    let address = match computer.device.is_empty() {
        true => &*computer.address,
        false => tr!("Linked device"),
    };
    if let Some(latency) = computer.latency.filter(|_| !computer.is_silent) {
        state = tr!("{state}, {number} ms", state, number = latency);
    }
    Part::new("form-group", "head", |id, page| {
        form::card(id, "", page, |page| {
            form::row_with_icon(
                "head-name",
                COMPUTER,
                &computer.name,
                address,
                page,
                |page| {
                    page.text("head-state", &state, "text-sm text-fg-muted shrink-0");
                    if is_connected(computer) || is_busy(computer) {
                        button("do-disconnect", tr!("Disconnect"), "", "sm", page);
                    }
                    if can_connect(computer) {
                        let label = if computer.state == "lost" || computer.is_silent {
                            tr!("Reconnect")
                        } else {
                            tr!("Connect")
                        };
                        button("do-connect", label, "primary", "sm", page);
                    }
                },
            );
            if !computer.note.is_empty() {
                form::plain_row("head-note", page, |page| {
                    let class = "text-sm text-fg flex-1 min-w-0";
                    page.text("head-note-text", &computer.note, class);
                });
            }
        });
    })
}

fn can_connect(computer: &Computer) -> bool {
    match &*computer.state {
        "connected" => computer.is_silent,
        state => state != "connecting",
    }
}

/// The helper is on its way there.
fn is_installing(app: &App, computer: &Computer) -> bool {
    !computer.installing.is_empty() || app.installing.contains(&computer.id)
}

/// What is missing for apps, if something is
fn helper(app: &App, computer: &Computer) -> Option<Part> {
    if !is_connected(computer) {
        return None;
    }
    let (label, name, action) = match &*computer.helper {
        _ if !computer.installing.is_empty() => {
            (tr!("Installing the helper…"), "stop-install", tr!("Stop"))
        }
        // The service hasn't said yet that it has begun.
        _ if is_installing(app, computer) => (tr!("Installing the helper…"), "", ""),
        "missing" => (
            tr!("The helper isn’t installed on this computer"),
            "install",
            tr!("Install…"),
        ),
        "old" => (
            tr!("The helper on this computer is a different version"),
            "install",
            tr!("Update…"),
        ),
        _ => return None,
    };
    let note = match &*computer.installing {
        "" => tr!("It lists the apps there, and keeps them running while the connection is lost."),
        step => step,
    };
    Some(Part::new("form-group", "helper", |id, page| {
        // Translators: A small program that runs on the other computer
        form::card(id, tr!("Helper"), page, |page| {
            form::row("helper-row", label, note, page, |page| {
                if !action.is_empty() {
                    button(&format!("do-{name}"), action, "", "sm", page);
                }
            });
        });
    }))
}

fn open_apps(app: &App, running: &[&Running]) -> Part {
    let name = |running: &Running| {
        let id = running
            .app
            .splitn(3, '.')
            .nth(2)
            .unwrap_or_default()
            .to_owned();
        let entry = app.entries().iter().find(|e| e.id == id);
        entry.map_or(id, |e| e.name.clone())
    };
    let rows: Vec<_> = running.iter().map(|r| (name(r), *r)).collect();
    Part::new("form-group", "running", |id, page| {
        form::card(id, tr!("Open apps"), page, |page| {
            for (i, (name, running)) in rows.iter().enumerate() {
                let note = match (&*running.state, running.can_wait) {
                    ("waiting", _) => tr!("Opening…"),
                    ("lost", true) => {
                        tr!("Connection lost. The app is still running on the other computer.")
                    }
                    ("lost", false) => tr!("Connection lost"),
                    ("gone", _) => tr!("No longer running"),
                    _ => "",
                };
                form::row(&format!("running-{i}"), name, note, page, |page| {
                    if running.state == "gone" {
                        button(&format!("again-{i}"), tr!("Open Again"), "", "sm", page);
                    }
                    button(&format!("quit-{i}"), tr!("Quit"), "", "sm", page);
                });
            }
        });
    })
}

fn apps(computer: &Computer, entries: &[Entry]) -> Part {
    let note = match computer.others {
        0 => String::new(),
        count => trn!(
            "{count} other app doesn’t work with BYO/OS.",
            "{count} other apps don’t work with BYO/OS.",
            count
        ),
    };
    Part::new("form-group", "apps", |id, page| {
        form::card_with_note(id, tr!("Apps"), &note, page, |page| {
            for (i, entry) in entries.iter().enumerate() {
                // Those with a path only exist on the other computer.
                let icon = match entry.icon.is_empty() || entry.icon.contains('/') {
                    true => UNKNOWN,
                    false => &entry.icon,
                };
                let row = format!("app-{i}");
                form::row_with_icon(&row, icon, &entry.name, &entry.comment, page, |page| {
                    let keep = if entry.is_kept {
                        tr!("Remove from Launcher")
                    } else {
                        tr!("Add to Launcher")
                    };
                    button(&format!("keep-{i}"), keep, "ghost", "sm", page);
                    button(&format!("open-{i}"), tr!("Open"), "", "sm", page);
                });
            }
        });
    })
}

// -- Adding a computer ---------------------------------------------------------------------------

/// `devices` are those of others that would let us in.
pub fn adding(devices: &[Device], page: &mut Page) {
    let sheet = Sheet {
        id: "add",
        is_fixed: true,
        ..Sheet::new(APP, tr!("Add Computer"), 440)
    };
    let content = |page: &mut Page| {
        page.put_with("form-group", "add-form", &[], |page| {
            field("address", tr!("Address"), "ana@office.example.com", page);
            field("name", tr!("Name"), tr!("Optional"), page);
            field("port", trc!("network", "Port"), tr!("Default"), page);
        });
        if !devices.is_empty() {
            form::card(
                "add-devices",
                tr!("Devices of other people"),
                page,
                |page| {
                    for (i, device) in devices.iter().take(MOST_DEVICES).enumerate() {
                        let row = format!("add-device-row-{i}");
                        form::row(&row, &device.name, "", page, |page| {
                            button(&format!("add-device-{i}"), tr!("Add"), "", "sm", page);
                        });
                    }
                },
            );
        }
        // Nothing is in it until something went wrong, so it has no gap of its own.
        page.view("add-notes", "w-full shrink-0 flex-col -mt-3", |_| ());
    };
    let actions = Actions::new()
        .cancel("add-no", tr!("Cancel"))
        .confirm("add-yes", tr!("Add"));
    sheet.draw(page, content, actions);
}

fn field(name: &str, label: &str, placeholder: &str, page: &mut Page) {
    form::row(&format!("add-{name}-row"), label, "", page, |page| {
        let props = [
            val("placeholder", placeholder),
            val("aria-label", label),
            val("spelling", "off"),
            val("events", "input,change"),
            val("class", "w-60"),
        ];
        page.put("text-field", &format!("add-{name}"), &props);
    });
}

/// Why it couldn't be added
pub fn adding_note(app: &App, page: &mut Page) {
    let note = app.adding.as_deref().unwrap_or_default();
    let class = match note.is_empty() {
        true => "hidden",
        false => "text-sm text-danger w-full pt-3",
    };
    page.patch_with("view", "add-notes", |page| {
        page.text("add-note", note, class);
    });
}

// -- More about an installation --------------------------------------------------------------------

pub fn log(details: &str, page: &mut Page) {
    let window = [
        val("title", tr!("Installing the Helper")),
        val("app-id", APP),
        val("parent", "w"),
        val("width", "560"),
        flag("fit-height"),
        flag("sheet"),
        flag("modal"),
    ];
    let body = byo_kit::page::sheet("keydown");
    let actions = Actions::new().confirm("log-done", tr!("Done"));
    let dialog = Dialog::new("log-dialog", tr!("Installing the Helper"), actions).fills();
    page.put_with("app-window", "log", &window, |page| {
        page.put_with("view", "log-body", &body, |page| {
            dialog.draw(page, |page| {
                let outside =
                    "w-full flex-1 min-h-[120px] bg-raised rounded border border-line-faint";
                page.scroll_fit("log-lines", outside, "flex-col p-2", |page| {
                    // It has several lines, so it can't be a `text` of the page, which has none.
                    let text = [
                        val("content", details),
                        val("class", "text-xs font-mono text-fg break-words w-full"),
                    ];
                    page.put("text", "log-text", &text);
                });
            });
        });
    });
}

// -- Menus ------------------------------------------------------------------------------------------

/// Whether something can be done now
pub fn can(app: &App, name: &str) -> bool {
    let computer = app.computer();
    let is = |f: &dyn Fn(&Computer) -> bool| computer.is_some_and(f);
    match name {
        "add" => app.is_there,
        "remove" => is(&|c| c.is_added),
        "connect" => is(&can_connect),
        "terminals" => app.is_linked || app.has_terminals,
        "disconnect" => is(&|c| is_connected(c) || is_busy(c)),
        "run" => computer.is_some(),
        "refresh" => is(&is_connected),
        "files" => is(&|c| is_connected(c) && c.has_files) && app.opener.is_some(),
        "install" => is(&|c| {
            let is_missing = matches!(&*c.helper, "missing" | "old");
            is_connected(c) && is_missing && !is_installing(app, c)
        }),
        "stop-install" => is(&|c| !c.installing.is_empty()),
        _ => true,
    }
}

fn titles(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    for (i, (name, label, keys)) in all.iter().enumerate() {
                        if *name == "-" {
                            let line = [val("type", "separator")];
                            page.put("menu-item", &format!("line-{title}-{i}"), &line);
                            continue;
                        }
                        let mut props = vec![val("label", *label)];
                        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                        props.extend(byo_kit::bar::standard(title, name));
                        if *name == "terminals" {
                            props.push(val("type", "checkbox"));
                            flag_if(&mut props, "checked", app.has_terminals);
                        }
                        flag_if(&mut props, "disabled", !can(app, name));
                        page.put("menu-item", &format!("menu-{name}"), &props);
                    }
                },
            );
        })
    });
    menus.collect()
}
