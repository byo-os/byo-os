//! What the window looks like.

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::share;
use byo_kit::split::{self, Panes};
use byo_kit::titles;

use super::{APP, App, Engine, Sheet, Tab};
use crate::model::{Details, Filter, Torrent, percent, size, speed};
use crate::names::shown;
use crate::source::Source;

/// Narrower windows have either the list or one torrent.
pub const NARROW: f64 = 700.0;

const ROW: u32 = 64;
const FILE: u32 = 34;
const PEER: u32 = 28;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub static MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            ("add", "Open Torrent…", "Ctrl+O"),
            ("add-link", "Add Link…", "Ctrl+U"),
            LINE,
            ("share", share::LABEL, ""),
            LINE,
            ("pause-all", "Pause All", "Ctrl+Shift+P"),
            ("resume-all", "Resume All", "Ctrl+Shift+G"),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Torrent",
        &[
            ("toggle", "Pause", "Ctrl+P"),
            ("start-now", "Start Now", ""),
            LINE,
            ("open", "Open", "Ctrl+Shift+O"),
            ("show", "Show in Files", "Ctrl+R"),
            ("copy-link", "Copy Link", "Ctrl+Shift+C"),
            LINE,
            ("check", "Verify Files", ""),
            ("announce", "Ask Trackers for More Peers", ""),
            LINE,
            ("remove", "Remove…", "Ctrl+Backspace"),
        ],
    ),
    (
        "Queue",
        &[
            ("first", "Move to Top", ""),
            ("up", "Move Up", ""),
            ("down", "Move Down", ""),
            ("last", "Move to Bottom", ""),
        ],
    ),
    (
        "View",
        &[
            ("find", "Find…", "Ctrl+F"),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
        ],
    ),
];

const TABS: [(Tab, &str, &str); 4] = [
    (Tab::General, "general", "General"),
    (Tab::Files, "files", "Files"),
    (Tab::Peers, "peers", "Peers"),
    (Tab::Trackers, "trackers", "Trackers"),
];

pub fn tab_of(name: &str) -> Tab {
    let found = TABS.iter().find(|(_, n, _)| *n == name);
    found.map_or(Tab::General, |(tab, ..)| *tab)
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Torrents"),
        val("app-id", APP),
        val("width", "960"),
        val("height", "600"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "400"),
    ];
    let class =
        "relative w-full h-full flex-row skin-window-content rounded-concentric overflow-clip";
    let body = [
        val("class", class),
        val("events", "keydown,resize,dragover,dragleave,drop"),
        flag("focusable"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", "Torrents");
                page.view("side-top", split::ABOVE_LIST, |_| ());
                let list = [
                    val("count", "0"),
                    val("item-height", ROW.to_string()),
                    val("class", "w-full flex-1 min-h-0 px-sidebar"),
                ];
                let around = [
                    val("class", "w-full flex-1 min-h-0 flex-col"),
                    val("events", "pointerdown"),
                ];
                page.put_with("view", "list-box", &around, |page| {
                    page.put("list-view", "list", &list);
                });
            };
            split::split(page, APP, 360, side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    let class = "w-full flex-1 min-h-0 flex-col gap-3 px-6 pt-1 pb-safe-or-4";
                    page.view("stage", class, |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// Only if they are others now, as this is drawn again every second.
fn patch(app: &mut App, kind: &str, id: &'static str, props: Vec<Prop>, page: &mut Page) {
    if app.drawn.fixed.get(id) != Some(&props) {
        page.patch(kind, id, &props);
        app.drawn.fixed.insert(id, props);
    }
}

pub fn all(app: &mut App, page: &mut Page) {
    let has_one = app.torrent().is_some();
    let is_narrow = app.is_narrow();
    let panes = Panes::of(!is_narrow || !has_one, !is_narrow || has_one);
    split::show(page, panes);
    let path = app.torrent().and_then(App::path_of);
    let path = titles::path(path.as_deref());
    patch(app, "app-window", "w", vec![path], page);
    let parts = side(app);
    app.drawn.side.update("side-top", parts, page);
    list(app, page);
    // While it slides away, it stays as it was.
    if panes != Panes::Sidebar {
        let parts = split::with_toggle(bar(app), panes);
        app.drawn.bar.update_in("toolbar", "bar-top", parts, page);
        let parts = stage(app);
        app.drawn.stage.update("stage", parts, page);
        rows(app, page);
    }
    if app.sheet == Some(Sheet::Ask) {
        let parts = ask(app);
        app.drawn.sheet.update("sheet-body", parts, page);
        ask_rows(app, page);
    }
    let parts = menus(app);
    app.drawn.menus.update_in("menu", "bar", parts, page);
}

fn text(id: &str, text: &str, class: &str) -> Part {
    Part::new("text", id, |id, page| page.text(id, text, class))
}

fn bar(app: &App) -> Vec<Part> {
    let button = |name: &str, icon: &str, label: &str, is_disabled: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", is_disabled);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let mut all = Vec::new();
    let one = app.torrent();
    if app.is_narrow() && one.is_some() {
        all.push(button(
            "back",
            "sf:chevron.left fd:go-previous",
            "Back",
            false,
        ));
    }
    let path = one.and_then(App::path_of);
    let name = one.map_or(String::new(), |t| cut(&shown(&t.name), 200));
    all.push(titles::item("w", path.as_deref(), &name, ""));
    let runs = app.engine == Engine::Runs;
    all.push(button("add", "sf:plus fd:list-add", "Open Torrent", !runs));
    all.push(button(
        "add-link",
        "sf:link fd:insert-link",
        "Add Link",
        !runs,
    ));
    all.push(match one.is_some_and(Torrent::is_active) {
        true => button(
            "toggle",
            "sf:pause.fill fd:media-playback-pause",
            "Pause",
            false,
        ),
        false => button(
            "toggle",
            "sf:play.fill fd:media-playback-start",
            "Resume",
            one.is_none(),
        ),
    });
    all.push(button(
        "show",
        "sf:folder fd:folder-open",
        "Show in Files",
        one.is_none(),
    ));
    all.push(button(
        "remove",
        "sf:trash fd:edit-delete",
        "Remove",
        one.is_none(),
    ));
    all.push(share::button("do-share", one.is_some()));
    all.push(button(
        "settings",
        "sf:gearshape fd:preferences-system",
        "Settings",
        false,
    ));
    all
}

fn side(app: &App) -> Vec<Part> {
    let find = Part::new("view", "side-find", |id, page| {
        page.view(id, "w-full flex-row items-center gap-2", |page| {
            let props = [
                val("placeholder", "Search"),
                val("purpose", "search"),
                val("spelling", "off"),
                val("events", "input"),
                val("variant", "bubble"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("text-field", "find", &props);
            let options = Filter::ALL.map(|(_, name, label)| format!("{name}={label}"));
            let props = [
                val("options", options.join("\n")),
                val("value", app.filter.name()),
                val("class", "w-32 shrink-0"),
            ];
            page.put("select", "filter", &props);
        });
    });
    let (down, up) = app
        .torrents
        .iter()
        .fold((0, 0), |(down, up), t| (down + t.down, up + t.up));
    let speeds = format!("Down {} · Up {}", speed(down), speed(up));
    let mut all = vec![
        split::search_row(find),
        text("side-speed", &speeds, "text-xs text-fg-muted w-full px-1"),
    ];
    // Narrow windows don't show what is next to the list, where this is said otherwise.
    if app.is_narrow() && app.engine != Engine::Runs {
        all.push(trouble(app));
    } else if app.is_narrow() && app.is_known && app.torrents.is_empty() {
        all.push(text("side-empty", EMPTY, "text-sm text-fg-muted p-2"));
    }
    if app.is_narrow() {
        all.extend(problem(app));
        // The toolbar isn't there then. It has these, too, so they need other names.
        if app.engine == Engine::Runs {
            all.push(Part::new("view", "side-buttons", |id, page| {
                page.view(id, "w-full shrink-0 flex-row gap-2", |page| {
                    for (name, label) in [("add", "Open Torrent…"), ("add-link", "Add Link…")] {
                        let props = [val("label", label), val("class", "flex-1 min-w-0")];
                        page.put("button", &format!("side-{name}"), &props);
                    }
                });
            }));
        }
    }
    all
}

/// What went wrong last, until someone has read it
fn problem(app: &App) -> Option<Part> {
    (!app.problem.is_empty()).then(|| {
        Part::new("view", "problem", |id, page| {
            let class = "w-full shrink-0 flex-row items-center gap-2 px-3 py-2 rounded-card bg-raised border border-line";
            page.view(id, class, |page| {
                let icon = [
                    val("name", "sf:exclamationmark.triangle fd:dialog-warning"),
                    val("size", "18"),
                    val("class", "shrink-0"),
                ];
                page.put("icon", "problem-icon", &icon);
                let what = cut(&shown(&app.problem), 400);
                page.text("problem-text", &what, "flex-1 min-w-0 text-sm text-fg");
                let props = [val("label", "OK"), val("size", "sm")];
                page.put("button", "do-hide-problem", &props);
            });
        })
    })
}

fn list(app: &mut App, page: &mut Page) {
    let all = app.shown();
    let count = all.len();
    let at = all
        .iter()
        .position(|t| Some(&t.hash) == app.chosen.as_ref());
    let props = vec![
        val("count", count.to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    let items = app.range("list", count).map(|i| item(i, all[i]));
    let items = items.collect();
    patch(app, "list-view", "list", props, page);
    app.drawn.items.update_in("list-view", "list", items, page);
}

fn progress(id: &str, torrent: &Torrent, page: &mut Page) {
    let mut props = vec![
        val("value", format!("{:.3}", torrent.progress())),
        val("class", "w-full"),
    ];
    if !torrent.error.is_empty() {
        props.push(val("state", "error"));
    } else if !torrent.is_active() {
        props.push(val("state", "paused"));
    }
    page.put("progress-bar", id, &props);
}

fn status(id: &str, torrent: &Torrent, page: &mut Page) {
    let color = match torrent.error.is_empty() {
        true => "text-fg-muted",
        false => "text-danger",
    };
    let class = format!("text-xs {color} truncate w-full");
    page.text(id, &shown(&torrent.status()), &class);
}

fn item(index: usize, torrent: &Torrent) -> Part {
    let id = format!("item-{}", torrent.hash);
    Part::new("list-item", id, |id, page| {
        let class = "w-full h-full flex-col justify-center gap-1 px-2";
        let props = [val("index", index.to_string()), val("class", class)];
        page.put_with("list-item", id, &props, |page| {
            let class = "text-sm text-fg truncate w-full";
            page.text(&format!("{id}-name"), &shown(&torrent.name), class);
            progress(&format!("{id}-bar"), torrent, page);
            status(&format!("{id}-status"), torrent, page);
        });
    })
}

const EMPTY: &str = "Open a torrent file or link, or drop files here.";

/// Transmission isn't there, or doesn't work.
fn trouble(app: &App) -> Part {
    let (title, note) = match &app.engine {
        Engine::Failed(why) => ("Transmission isn’t running", shown(&cut(why, 400))),
        _ => ("", "Starting Transmission…".to_owned()),
    };
    Part::new("view", "trouble", |id, page| {
        let class = "w-full flex-1 flex-col items-center justify-center gap-3 p-4";
        page.view(id, class, |page| {
            if app.engine == Engine::Missing {
                return app.installer.shown().draw("", page);
            }
            if !title.is_empty() {
                let class = "text-lg font-semibold text-fg text-center";
                page.text("trouble-title", title, class);
            }
            let class = "text-sm text-fg-muted text-center max-w-md";
            page.text("trouble-note", &note, class);
            if !title.is_empty() {
                let props = [val("label", "Try Again"), val("variant", "primary")];
                page.put("button", "do-again", &props);
            }
        });
    })
}

fn stage(app: &App) -> Vec<Part> {
    let mut all: Vec<_> = problem(app)
        .filter(|_| !app.is_narrow())
        .into_iter()
        .collect();
    if app.engine != Engine::Runs {
        all.push(trouble(app));
        return all;
    }
    let Some(torrent) = app.torrent() else {
        let note = match app.torrents.is_empty() {
            true => EMPTY,
            false => "No Torrent Selected",
        };
        all.push(Part::new("view", "empty", |id, page| {
            let class = "w-full flex-1 flex-col items-center justify-center gap-3 p-6";
            page.view(id, class, |page| {
                if app.torrents.is_empty() {
                    let icon = [
                        val("name", "sf:arrow.down.circle fd:folder-download"),
                        val("size", "56"),
                        val("class", "opacity-60"),
                    ];
                    page.put("icon", "empty-icon", &icon);
                }
                let class = "text-sm text-fg-muted text-center";
                page.text("empty-note", note, class);
            });
        }));
        return all;
    };
    all.push(Part::new("view", "head", |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-1.5", |page| {
            let class = "text-lg font-semibold text-fg w-full";
            page.text("head-name", &cut(&shown(&torrent.name), 200), class);
            progress("head-bar", torrent, page);
            status("head-status", torrent, page);
        });
    }));
    let options = TABS.map(|(_, name, label)| format!("{name}={label}"));
    let tab = TABS.iter().find(|(tab, ..)| *tab == app.tab);
    let props = [
        val("options", options.join("\n")),
        val("value", tab.map_or("general", |(_, name, _)| name)),
        val("class", "w-full max-w-md shrink-0"),
    ];
    all.push(Part::new("segmented", "tab", |id, page| {
        page.put("segmented", id, &props);
    }));
    let none = Details::default();
    let details = app.details.as_ref().unwrap_or(&none);
    match app.tab {
        Tab::General => all.push(general(torrent, details)),
        Tab::Files if !torrent.has_files() => {
            let note = "The file list will appear once a peer has sent it.";
            all.push(text("files-note", note, "text-sm text-fg-muted w-full"));
        }
        Tab::Files => {
            all.push(choice(
                "files-choice",
                "do-want-all",
                "do-want-none",
                &wanted(details),
            ));
            all.push(list_of("files", details.files.len(), FILE));
        }
        Tab::Peers => all.push(peers(details)),
        Tab::Trackers => all.push(trackers(details)),
    }
    all
}

fn wanted(details: &Details) -> String {
    let files = details.files.iter().filter(|f| f.is_wanted);
    let (count, bytes) = files.fold((0, 0_u64), |(n, b), f| (n + 1, b.saturating_add(f.size)));
    count_of(count, details.files.len(), bytes)
}

fn count_of(count: usize, all: usize, bytes: u64) -> String {
    format!("{count} of {all} files, {}", size(bytes))
}

/// How much is chosen, and buttons for all and none
fn choice(id: &str, all: &str, none: &str, what: &str) -> Part {
    Part::new("view", id, |id, page| {
        let class = "w-full shrink-0 flex-row items-center gap-2";
        page.view(id, class, |page| {
            let class = "flex-1 min-w-0 text-sm text-fg-muted";
            page.text(&format!("{id}-count"), what, class);
            for (id, label) in [(all, "All"), (none, "None")] {
                let props = [val("label", label), val("size", "sm")];
                page.put("button", id, &props);
            }
        });
    })
}

fn list_of(id: &str, count: usize, height: u32) -> Part {
    Part::new("list-view", id, |id, page| {
        let class = "w-full flex-1 min-h-0 rounded-card border border-line-faint";
        let props = [
            val("count", count.to_string()),
            val("item-height", height.to_string()),
            val("selection", "none"),
            val("class", class),
        ];
        page.put("list-view", id, &props);
    })
}

/// What scrolls goes over the paddings around it, so that its bar is at the edge.
const SCROLLED: &str = "flex-1 min-h-0 -mx-6 -mb-4";

fn general(torrent: &Torrent, details: &Details) -> Part {
    let limit = |text: &str| cut(&shown(text), 500);
    let mut facts = vec![
        ("size", "Size", size(torrent.size)),
        ("got", "Downloaded", size(torrent.downloaded)),
        (
            "sent",
            "Uploaded",
            format!("{}, ratio {:.2}", size(torrent.uploaded), torrent.ratio),
        ),
        (
            "speed",
            "Speed",
            format!("Down {}, up {}", speed(torrent.down), speed(torrent.up)),
        ),
        (
            "people",
            "Peers",
            format!(
                "{} connected, {} sending, {} receiving",
                torrent.peers, torrent.sending, torrent.getting
            ),
        ),
        ("folder", "Folder", limit(&torrent.folder)),
    ];
    if torrent.total != torrent.size {
        facts[0].2 = format!("{} of {}", size(torrent.size), size(torrent.total));
    }
    if details.is_private {
        let note = "Yes, peers are only found through its trackers";
        facts.push(("private", "Private", note.to_owned()));
    }
    if !details.comment.trim().is_empty() {
        facts.push(("comment", "Comment", limit(&details.comment)));
    }
    Part::new("scroll-view", "general-scroll", |_, page| {
        page.scroll("general", SCROLLED, "flex-col gap-3 px-6 pb-4", |page| {
            let class = "w-full shrink-0 flex-col rounded-card bg-raised border border-line-faint px-card py-1";
            page.view("facts", class, |page| {
                for (name, label, value) in &facts {
                    let class = "w-full shrink-0 flex-row gap-4 py-1.5";
                    page.view(&format!("fact-{name}"), class, |page| {
                        let class = "w-20 shrink-0 text-sm text-fg-muted";
                        page.text(&format!("fact-{name}-label"), label, class);
                        let class = "flex-1 min-w-0 text-sm text-fg";
                        page.text(&format!("fact-{name}-value"), value, class);
                    });
                }
            });
            if !details.pieces.is_empty() {
                pieces(details, page);
            }
        });
    })
}

/// Which parts of it are there
fn pieces(details: &Details, page: &mut Page) {
    let class = "w-full h-4 shrink-0 flex-row rounded-check bg-control overflow-clip";
    page.view("pieces", class, |page| {
        for (i, share) in details.pieces.iter().enumerate() {
            let class = match share {
                s if *s >= 1.0 => "flex-1 h-full bg-accent",
                s if *s >= 0.5 => "flex-1 h-full bg-accent/60",
                s if *s > 0.0 => "flex-1 h-full bg-accent/30",
                _ => "flex-1 h-full",
            };
            page.view(&format!("piece-{i}"), class, |_| ());
        }
    });
    let count = details.piece_count;
    let note = format!("{count} pieces of {}", size(details.piece_size));
    page.text("pieces-note", &note, "text-xs text-fg-muted w-full");
}

fn peers(details: &Details) -> Part {
    let columns = "address=Address 170\nprogram=Client 150\nhas=Done 60 right\ndown=Down 80 right\nup=Up 80 right";
    Part::new("list-view", "peers", |id, page| {
        let class = "w-full flex-1 min-h-0 rounded-card border border-line-faint";
        let props = [
            val("count", details.peers.len().to_string()),
            val("item-height", PEER.to_string()),
            val("selection", "none"),
            val("columns", columns),
            val("class", class),
        ];
        page.put("list-view", id, &props);
    })
}

fn trackers(details: &Details) -> Part {
    Part::new("scroll-view", "trackers-scroll", |_, page| {
        page.scroll("trackers", SCROLLED, "flex-col gap-2 px-6 pb-4", |page| {
            if details.trackers.is_empty() {
                let note = "This torrent has no trackers. Peers are found through other peers instead.";
                page.text("trackers-none", note, "text-sm text-fg-muted w-full");
            }
            for (i, tracker) in details.trackers.iter().take(100).enumerate() {
                let class = "w-full shrink-0 flex-col rounded-card bg-raised border border-line-faint px-card py-2";
                page.view(&format!("tracker-{i}"), class, |page| {
                    let address = cut(&shown(&tracker.address), 200);
                    let class = "text-sm text-fg truncate w-full";
                    page.text(&format!("tracker-{i}-address"), &address, class);
                    let (note, color) = match (tracker.is_right, tracker.seeds) {
                        (false, _) => (cut(&shown(&tracker.result), 200), "text-danger"),
                        (true, None) => ("No information yet".to_owned(), "text-fg-muted"),
                        (true, Some(seeds)) => {
                            let others = tracker.others.unwrap_or(0);
                            let note = format!("Complete: {seeds} · Downloading: {others}");
                            (note, "text-fg-muted")
                        }
                    };
                    let class = format!("text-xs {color} w-full");
                    page.text(&format!("tracker-{i}-note"), &note, &class);
                });
            }
        });
    })
}

/// What is in the list of files or people, if one is there
fn rows(app: &mut App, page: &mut Page) {
    let none = Details::default();
    let details = app.details.as_ref().unwrap_or(&none);
    let is_there = |list| app.drawn.stage.has(list);
    let (list, items): (_, Vec<_>) = if is_there("files") {
        let range = app.range("files", details.files.len());
        let row = |i: usize| {
            let file = &details.files[i];
            let note = match file.have {
                have if have >= file.size => size(file.size),
                have => format!(
                    "{} of {}",
                    percent(have as f64 / file.size as f64),
                    size(file.size)
                ),
            };
            file_row("want", i, &file.name, &note, file.is_wanted)
        };
        ("files", range.map(row).collect())
    } else if is_there("peers") {
        let range = app.range("peers", details.peers.len());
        ("peers", range.map(|i| peer_row(i, details)).collect())
    } else {
        // They went with their list.
        app.drawn.rows.clear();
        return;
    };
    if app.drawn.rows_of != list {
        app.drawn.rows.clear();
        app.drawn.rows_of = list;
    }
    app.drawn.rows.update_in("list-view", list, items, page);
}

fn file_row(start: &str, index: usize, name: &str, note: &str, is_wanted: bool) -> Part {
    Part::new("list-item", format!("{start}row-{index}"), |id, page| {
        let class = "w-full h-full flex-row items-center px-2 gap-2.5";
        let props = [val("index", index.to_string()), val("class", class)];
        page.put_with("list-item", id, &props, |page| {
            let on = val("checked", is_wanted.to_string());
            page.put("checkbox", &format!("{start}-{index}"), &[on]);
            // The end of a path says more than its start.
            let name = byo_kit::page::shorten(&shown(name), 120);
            let class = "flex-1 min-w-0 text-sm text-fg truncate";
            page.text(&format!("{id}-name"), &name, class);
            let class = "shrink-0 text-xs text-fg-muted";
            page.text(&format!("{id}-note"), note, class);
        });
    })
}

fn peer_row(index: usize, details: &Details) -> Part {
    let peer = &details.peers[index];
    Part::new("list-item", format!("peer-{index}"), |id, page| {
        page.put_with(
            "list-item",
            id,
            &[val("index", index.to_string())],
            |page| {
                let some = |bytes| match bytes {
                    0 => String::new(),
                    bytes => speed(bytes),
                };
                let cells = [
                    ("address", cut(&shown(&peer.address), 60)),
                    ("program", cut(&shown(&peer.program), 60)),
                    ("has", percent(peer.progress)),
                    ("down", some(peer.down)),
                    ("up", some(peer.up)),
                ];
                for (name, value) in cells {
                    page.slot(name, |page| {
                        let class = "text-xs text-fg truncate";
                        page.text(&format!("{id}-{name}"), &value, class);
                    });
                }
            },
        );
    })
}

// -- Sheets -------------------------------------------------------------------

/// The one that asks about something new
pub fn sheet(page: &mut Page) {
    let window = [
        val("title", "Add Torrent"),
        val("app-id", APP),
        val("parent", "w"),
        flag("sheet"),
        flag("modal"),
        val("width", "540"),
        val("height", "520"),
    ];
    let class = byo_kit::page::SHEET;
    let body = [
        val("class", class),
        val("events", "keydown"),
        flag("focusable"),
    ];
    page.put_with("app-window", "sheet", &window, |page| {
        page.put("view", "sheet-body", &body);
    });
}

const TITLE: &str = byo_kit::page::SHEET_TITLE;
const NOTE: &str = "text-sm text-fg-muted w-full shrink-0";

/// Names, labels and variants. One without a variant can't be pressed now.
fn buttons(all: &[(&str, &str, &str)]) -> Part {
    Part::new("view", "sheet-buttons", |id, page| {
        page.view(
            id,
            "w-full shrink-0 flex-row justify-end gap-buttons",
            |page| {
                for (name, label, variant) in all {
                    let look = if variant.is_empty() {
                        "primary"
                    } else {
                        variant
                    };
                    let mut props = vec![val("label", *label), val("variant", look)];
                    flag_if(&mut props, "disabled", variant.is_empty());
                    page.put("button", &format!("sheet-{name}"), &props);
                }
            },
        );
    })
}

/// A path that can be changed
fn place(id: &'static str, button: &str, path: &str) -> Part {
    Part::new("view", id, |id, page| {
        let class = "w-full shrink-0 flex-row items-center gap-3";
        page.view(id, class, |page| {
            let class = "shrink-0 text-sm text-fg-muted";
            page.text(&format!("{id}-label"), "Save to", class);
            let path = byo_kit::page::shorten(&shown(path), 60);
            let class = "flex-1 min-w-0 text-sm text-fg truncate";
            page.text(&format!("{id}-path"), &path, class);
            page.put("button", button, &[val("label", "Change…")]);
        });
    })
}

/// Who gets to know about it first
fn hosts(trackers: &[String]) -> String {
    let host = |url: &String| {
        let rest = url.split_once("://").map_or(&**url, |(_, rest)| rest);
        cut(&shown(rest.split(['/', ':']).next().unwrap_or(rest)), 40)
    };
    let mut all: Vec<_> = trackers.iter().map(host).collect();
    all.dedup();
    let count = all.len();
    all.truncate(3);
    let more = match count - all.len() {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    all.join(", ") + &more
}

fn ask(app: &App) -> Vec<Part> {
    let Some(ask) = app.asks.front() else {
        return Vec::new();
    };
    let new = &ask.new;
    let count = new.files.len();
    let mut all = vec![
        text("sheet-title", "Download this torrent?", TITLE),
        text(
            "ask-name",
            &cut(&shown(&new.name), 200),
            "text-sm text-fg w-full shrink-0",
        ),
        place("ask-place", "sheet-place", &ask.folder.to_string_lossy()),
    ];
    if !new.trackers.is_empty() {
        let note = format!("Trackers: {}", hosts(&new.trackers));
        let class = "text-xs text-fg-muted truncate w-full shrink-0";
        all.push(text("ask-trackers", &note, class));
    }
    if matches!(new.source, Source::Magnet(_)) {
        let note = "The size and file list are only available once other peers have sent them. \
                    You can then choose files. Others can see your IP address while you download or share.";
        all.push(text(
            "ask-note",
            note,
            "text-sm text-fg-muted w-full flex-1",
        ));
    } else {
        let files = new.files.iter().enumerate();
        let files = files.filter(|(i, _)| !ask.unwanted.contains(i));
        let bytes = files.fold(0_u64, |b, (_, (_, size))| b.saturating_add(*size));
        let what = count_of(count - ask.unwanted.len(), count, bytes);
        all.push(choice("ask-choice", "sheet-all", "sheet-none", &what));
        all.push(list_of("ask-files", count, FILE));
        let note = "Others can see your IP address while you download or share.";
        all.push(text(
            "ask-note",
            note,
            "text-xs text-fg-muted w-full shrink-0",
        ));
    }
    all.push(Part::new("checkbox", "option-starts", |id, page| {
        let props = [
            val("label", "Start immediately"),
            val("checked", ask.starts.to_string()),
        ];
        page.put("checkbox", id, &props);
    }));
    let is_none = count > 0 && ask.unwanted.len() == count;
    let runs = app.engine == Engine::Runs;
    // Those that are added before it runs wait for that.
    let label = if ask.starts { "Download" } else { "Add" };
    let variant = if is_none { "" } else { "primary" };
    if !runs {
        let note = "Transmission isn’t running yet. The torrent will be added once it starts.";
        all.push(text("ask-later", note, NOTE));
    }
    all.push(buttons(&[
        ("cancel", "Cancel", "default"),
        ("yes", label, variant),
    ]));
    all
}

fn ask_rows(app: &mut App, page: &mut Page) {
    let Some(ask) = app.asks.front() else {
        return;
    };
    if ask.new.files.is_empty() {
        return;
    }
    let row = |i: usize| {
        let (name, bytes) = &ask.new.files[i];
        file_row(
            "askwant",
            i,
            name,
            &size(*bytes),
            !ask.unwanted.contains(&i),
        )
    };
    let items = app
        .range("ask-files", ask.new.files.len())
        .map(row)
        .collect();
    app.drawn
        .ask_rows
        .update_in("list-view", "ask-files", items, page);
}

/// Ask for a link. If the one before wasn’t one of a torrent, it says so.
pub fn link(is_wrong: bool, page: &mut Page) {
    let note = match is_wrong {
        true => "This isn’t a magnet link. Magnet links start with “magnet:”.",
        false => {
            "Enter a link that starts with “magnet:”. To add a torrent file, download it first, then \
             open it here."
        }
    };
    Alert::new("Add Link")
        .text(note)
        .field("", "magnet:?xt=urn:btih:…")
        .button("add", "Add")
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("link", page);
}

pub fn remove(name: &str, page: &mut Page) {
    let title = format!("Remove “{}”?", cut(&shown(name), 120));
    Alert::new(&title)
        .text("The torrent will be removed from the list.")
        .check("Move downloaded files to the trash")
        .danger("remove", "Remove")
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("remove", page);
}

fn menus(app: &App) -> Vec<Part> {
    let one = app.torrent();
    let runs = app.engine == Engine::Runs;
    let is_possible = |name: &str| match name {
        "add" | "add-link" => runs,
        "pause-all" => app.torrents.iter().any(Torrent::is_active),
        "resume-all" => app.torrents.iter().any(|t| !t.is_active()),
        "open" => one.is_some_and(Torrent::is_done) && app.opener.is_some(),
        "copy-link" => app.details.as_ref().is_some_and(|d| !d.link.is_empty()),
        "toggle" | "start-now" | "show" | "check" | "announce" | "remove" | "share" | "first"
        | "up" | "down" | "last" => one.is_some(),
        _ => true,
    };
    let label = |name: &str, usual: &'static str| match name {
        "toggle" if one.is_some_and(|t| !t.is_active()) => "Resume",
        _ => usual,
    };
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &[val("label", *title)], |page| {
                for (i, (name, usual, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", label(name, usual))];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    flag_if(&mut props, "disabled", !is_possible(name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}
