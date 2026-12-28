//! What the window looks like.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::{form, split};

use super::{APP, App, Computer, Entry, Running};

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            ("add", "Add Computer…", "Ctrl+N"),
            ("run", "Run Command…", "Ctrl+Shift+R"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    ("Edit", &[("remove", "Remove Computer…", "Ctrl+Backspace")]),
    (
        "Computer",
        &[
            ("connect", "Connect", "Ctrl+K"),
            ("disconnect", "Disconnect", "Ctrl+Shift+K"),
            LINE,
            ("files", "Show in Files", "Ctrl+Shift+F"),
            ("refresh", "Refresh Apps", "Ctrl+R"),
            LINE,
            ("install", "Install Helper…", ""),
        ],
    ),
    (
        "View",
        &[
            ("toolbar", "Customize Toolbar…", ""),
            ("full", "Full Screen", "Ctrl+Alt+F"),
        ],
    ),
];

const ADD: &str = "sf:plus fd:list-add";
const RUN: &str = "sf:terminal fd:system-run";
const FILES: &str = "sf:folder fd:folder-remote";
const COMPUTER: &str = "sf:network fd:network-server";
const LOST: &str = "sf:exclamationmark.triangle fd:dialog-warning";
const UNKNOWN: &str = "sf:app fd:application-x-executable";

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    props: HashMap<&'static str, Vec<Prop>>,
    bar: Parts,
    sides: Parts,
    page: Parts,
    titles: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Remote Apps"),
        val("app-id", APP),
        val("width", "820"),
        val("height", "600"),
        val("min-width", "340"),
        val("min-height", "320"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let class = "w-full h-full flex-col skin-window-content rounded-concentric overflow-clip";
    let body = [
        val("class", class),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    let rest = [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        // The toolbar is below the buttons of the window already.
        val("safe-area", "0 inherit inherit"),
        val("safe-corners", "0 0 inherit inherit"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class =
                "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.put_with("navigation-view", "nav", &navigation(None), |page| {
                    page.slot("sidebar", |page| {
                        let class = "w-full h-full flex-col bg-raised rounded-bl-concentric";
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

fn navigation(app: Option<&App>) -> [Prop; 8] {
    let is_choosing = app.is_none_or(|a| a.is_choosing);
    let computer = app.and_then(App::computer);
    [
        val("toolbar", "bar-top"),
        val("title", computer.map_or("Remote Apps", |c| &*c.name)),
        val("sidebar-title", "Remote Apps"),
        val("class", "w-full h-full"),
        val("showing", if is_choosing { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "220"),
        flag("collapsible"),
    ]
}

impl Drawn {
    pub fn update(&mut self, app: &App, page: &mut Page) {
        self.patch("navigation-view", "nav", &navigation(Some(app)), page);
        self.bar.update_in("toolbar", "bar-top", toolbar(app), page);
        let list = [
            val("count", app.computers.len().to_string()),
            val(
                "selected",
                app.at().map_or(String::new(), |i| i.to_string()),
            ),
        ];
        self.patch("source-list", "computers", &list, page);
        let sides = app.computers.iter().enumerate();
        let sides = sides.map(|(i, computer)| side(i, computer)).collect();
        self.sides
            .update_in("source-list", "computers", sides, page);
        self.page.update("all", content(app), page);
        self.titles.update_in("menu", "bar", titles(app), page);
    }

    fn patch(&mut self, kind: &str, id: &'static str, props: &[Prop], page: &mut Page) {
        if self.props.get(id).is_none_or(|old| old != props) {
            page.patch(kind, id, props);
            self.props.insert(id, props.to_vec());
        }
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
        button("add", ADD, "Add Computer"),
        Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }),
        button("run", RUN, "Run Command"),
        button("files", FILES, "Show in Files"),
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
        "connected" => "Connected",
        "connecting" => "Connecting…",
        "lost" if computer.is_trying => "Reconnecting…",
        "lost" => "Connection lost",
        "failed" => "Can’t connect",
        _ => "Not connected",
    }
}

// -- The page ---------------------------------------------------------------------------------

fn content(app: &App) -> Vec<Part> {
    if !app.is_there {
        return vec![nothing("The remote apps service isn’t running", "", None)];
    }
    let Some(computer) = app.computer() else {
        let more = "Add a computer to use its apps and files over SSH.";
        return vec![nothing(
            "No Computers",
            more,
            Some(("do-add", "Add Computer…")),
        )];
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
        all.push(nothing(
            "No Apps",
            "Only apps that work with BYO/OS are shown.",
            None,
        ));
    }
    all
}

/// Something in the middle, with a button if there is something to do
fn nothing(text: &str, more: &str, action: Option<(&str, &str)>) -> Part {
    Part::new("view", "nothing", |id, page| {
        let class = "w-full flex-1 flex-col items-center justify-center gap-3 p-6";
        page.view(id, class, |page| {
            let props = [
                val("name", COMPUTER),
                val("size", "56"),
                val("class", "opacity-50"),
            ];
            page.put("icon", "nothing-icon", &props);
            page.text("nothing-text", text, "text-sm text-fg text-center");
            if !more.is_empty() {
                let class = "text-xs text-fg-muted text-center max-w-sm";
                page.text("nothing-more", more, class);
            }
            if let Some((id, label)) = action {
                button(id, label, "", "", page);
            }
        });
    })
}

fn head(computer: &Computer) -> Part {
    let mut state = state_of(computer).to_owned();
    if let Some(latency) = computer.latency {
        state.push_str(&format!(", {latency} ms"));
    }
    Part::new("form-group", "head", |id, page| {
        form::card(id, "", page, |page| {
            form::row_with_icon(
                "head-name",
                COMPUTER,
                &computer.name,
                &computer.address,
                page,
                |page| {
                    page.text("head-state", &state, "text-sm text-fg-muted shrink-0");
                    if is_connected(computer) || is_busy(computer) {
                        button("do-disconnect", "Disconnect", "", "sm", page);
                    }
                    if !is_connected(computer) && computer.state != "connecting" {
                        let label = if computer.state == "lost" {
                            "Reconnect"
                        } else {
                            "Connect"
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
        _ if !computer.installing.is_empty() => ("Installing the helper…", "stop-install", "Stop"),
        // The service hasn't said yet that it has begun.
        _ if is_installing(app, computer) => ("Installing the helper…", "", ""),
        "missing" => (
            "The helper isn’t installed on this computer",
            "install",
            "Install…",
        ),
        "old" => (
            "The helper on this computer is a different version",
            "install",
            "Update…",
        ),
        _ => return None,
    };
    let note = match &*computer.installing {
        "" => "It lists the apps there, and keeps them running while the connection is lost.",
        step => step,
    };
    Some(Part::new("form-group", "helper", |id, page| {
        form::card(id, "Helper", page, |page| {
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
        form::card(id, "Open apps", page, |page| {
            for (i, (name, running)) in rows.iter().enumerate() {
                let note = match (&*running.state, running.can_wait) {
                    ("waiting", _) => "Opening…",
                    ("lost", true) => {
                        "Connection lost. The app is still running on the other computer."
                    }
                    ("lost", false) => "Connection lost",
                    ("gone", _) => "No longer running",
                    _ => "",
                };
                form::row(&format!("running-{i}"), name, note, page, |page| {
                    if running.state == "gone" {
                        button(&format!("again-{i}"), "Open Again", "", "sm", page);
                    }
                    button(&format!("quit-{i}"), "Quit", "", "sm", page);
                });
            }
        });
    })
}

fn apps(computer: &Computer, entries: &[Entry]) -> Part {
    let note = match computer.others {
        0 => String::new(),
        1 => "1 other app doesn’t work with BYO/OS.".to_owned(),
        count => format!("{count} other apps don’t work with BYO/OS."),
    };
    Part::new("form-group", "apps", |id, page| {
        form::card_with_note(id, "Apps", &note, page, |page| {
            for (i, entry) in entries.iter().enumerate() {
                // Those with a path only exist on the other computer.
                let icon = match entry.icon.is_empty() || entry.icon.contains('/') {
                    true => UNKNOWN,
                    false => &entry.icon,
                };
                let row = format!("app-{i}");
                form::row_with_icon(&row, icon, &entry.name, &entry.comment, page, |page| {
                    let keep = if entry.is_kept {
                        "Remove from Launcher"
                    } else {
                        "Add to Launcher"
                    };
                    button(&format!("keep-{i}"), keep, "ghost", "sm", page);
                    button(&format!("open-{i}"), "Open", "", "sm", page);
                });
            }
        });
    })
}

// -- Adding a computer ---------------------------------------------------------------------------

pub fn adding(page: &mut Page) {
    let window = [
        val("title", "Add Computer"),
        val("app-id", APP),
        val("parent", "w"),
        val("width", "440"),
        val("height", "308"),
        flag("fixed"),
        flag("sheet"),
        flag("modal"),
    ];
    let class = byo_kit::page::SHEET;
    let body = [
        val("class", class),
        val("events", "keydown"),
        flag("focusable"),
    ];
    page.put_with("app-window", "add", &window, |page| {
        page.put_with("view", "add-body", &body, |page| {
            page.text("add-title", "Add Computer", byo_kit::page::SHEET_TITLE);
            page.put_with("form-group", "add-form", &[], |page| {
                field("address", "Address", "ana@office.example.com", page);
                field("name", "Name", "Optional", page);
                field("port", "Port", "Default", page);
            });
            page.view("add-notes", "w-full flex-1 min-h-0 flex-col", |_| ());
            page.view(
                "add-row",
                "w-full shrink-0 flex-row items-center justify-end gap-buttons",
                |page| {
                    page.put("button", "add-no", &[val("label", "Cancel")]);
                    let props = [val("label", "Add"), val("variant", "primary")];
                    page.put("button", "add-yes", &props);
                },
            );
        });
    });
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
    page.patch_with("view", "add-notes", |page| {
        page.text("add-note", note, "text-sm text-danger w-full");
    });
}

// -- More about an installation --------------------------------------------------------------------

pub fn log(details: &str, page: &mut Page) {
    let window = [
        val("title", "Installing the Helper"),
        val("app-id", APP),
        val("parent", "w"),
        val("width", "560"),
        val("height", "400"),
        flag("sheet"),
        flag("modal"),
    ];
    let body = [
        val("class", byo_kit::page::SHEET),
        val("events", "keydown"),
        flag("focusable"),
    ];
    page.put_with("app-window", "log", &window, |page| {
        page.put_with("view", "log-body", &body, |page| {
            let class = byo_kit::page::SHEET_TITLE;
            page.text("log-title", "Installing the Helper", class);
            let outside = "w-full flex-1 min-h-0 bg-raised rounded border border-line-faint";
            page.scroll("log-lines", outside, "flex-col p-2", |page| {
                // It has several lines, so it can't be a `text` of the page, which has none.
                let text = [
                    val("content", details),
                    val("class", "text-xs font-mono text-fg break-words w-full"),
                ];
                page.put("text", "log-text", &text);
            });
            let class = "w-full shrink-0 flex-row items-center justify-end gap-buttons";
            page.view("log-row", class, |page| {
                let props = [val("label", "Done"), val("variant", "primary")];
                page.put("button", "log-done", &props);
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
        "connect" => is(&|c| !is_connected(c) && c.state != "connecting"),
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
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                for (i, (name, label, keys)) in all.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    props.extend(byo_kit::bar::standard(title, name));
                    flag_if(&mut props, "disabled", !can(app, name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}
