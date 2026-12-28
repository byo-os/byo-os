//! What the window looks like.

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::device;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};

use crate::perf::cores_item;
use crate::power::describe_watts;
use crate::sampler::Details;
use crate::table::{Key, Row, Sort};
use crate::words::{describe_command, describe_duration, describe_part, describe_size};
use crate::{APP, Manager, Tab};

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("info", "Show Info", "Ctrl+I"),
            LINE,
            ("end", "Quit…", "Ctrl+Backspace"),
            ("force", "Force Quit…", "Ctrl+Shift+Backspace"),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    ("Edit", &[("find", "Find…", "Ctrl+F")]),
    (
        "View",
        &[
            ("apps", "Apps", "Ctrl+1"),
            ("processes", "Processes", "Ctrl+2"),
            ("performance", "Performance", "Ctrl+3"),
            ("energy", "Energy", "Ctrl+4"),
            ("tasks", "Tasks", "Ctrl+5"),
            LINE,
            ("list", "As List", "Ctrl+Shift+L"),
            ("tree", "As Tree", "Ctrl+Shift+T"),
            ("cores", "Graph for Each Core", "Ctrl+Shift+C"),
            LINE,
            ("clear", "Clear Recent Tasks", ""),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
        ],
    ),
];

/// A column, how wide it is, and whether it has numbers
struct Column(Sort, &'static str, u32, bool);

/// Wider than any window. A list makes its first column narrower until there is space for the others, so
/// this one gets all that they leave.
const REST: u32 = 4000;

const COLUMNS: [Column; 5] = [
    Column(Sort::Name, "Name", REST, false),
    Column(Sort::Cpu, "CPU", 80, true),
    Column(Sort::Memory, "Memory", 100, true),
    Column(Sort::Pid, "PID", 80, true),
    Column(Sort::User, "User", 110, false),
];

/// If energy is measured
const MEASURED: [Column; 5] = [
    Column(Sort::Name, "Name", REST, false),
    Column(Sort::Energy, "Power", 100, true),
    Column(Sort::Average, "Average", 100, true),
    Column(Sort::Wakes, "Wake-ups/s", 100, true),
    Column(Sort::Pid, "PID", 80, false),
];

const GUESSED: [Column; 5] = [
    Column(Sort::Name, "Name", REST, false),
    Column(Sort::Energy, "Energy impact", 120, true),
    Column(Sort::Average, "Average", 100, true),
    Column(Sort::Wakes, "Wake-ups/s", 100, true),
    Column(Sort::Pid, "PID", 80, false),
];

/// Narrower windows have fewer columns, and a menu instead of buttons for the pages. Only phones have those.
pub const NARROW: f64 = 520.0;

/// So many columns have space then, and so wide are those with numbers.
const FEW: usize = 3;
const FEW_WIDTH: f64 = 72.0;
/// What the names have besides the text of a row: the edges of the list, and its scroll bar
const EDGES: f64 = 32.0;

fn columns_of(manager: &Manager) -> &'static [Column] {
    let all = all_columns(manager);
    match manager.is_narrow() {
        true => &all[..FEW],
        false => all,
    }
}

fn all_columns(manager: &Manager) -> &'static [Column] {
    match (manager.tab, manager.is_measured) {
        (Tab::Energy, true) => &MEASURED,
        (Tab::Energy, false) => &GUESSED,
        _ => &COLUMNS,
    }
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Task Manager"),
        val("app-id", APP),
        val("width", "920"),
        val("height", "640"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "520"),
        val("min-height", "320"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        let body = [
            val(
                "class",
                "w-full h-full flex-col skin-window-content rounded-concentric overflow-clip",
            ),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("view", "body", &body, |page| {
            let class =
                "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.view("stage", "w-full flex-1 min-h-0 flex-col", |_| ());
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// Whether something from the menu can be done now
fn is_possible(manager: &Manager, name: &str) -> bool {
    match name {
        "info" => manager.chosen_pid().is_some(),
        "end" => manager.can_end(false),
        "force" => manager.can_end(true),
        "find" => manager.tab.is_table(),
        "list" | "tree" => manager.tab == Tab::Processes,
        "cores" => manager.tab == Tab::Performance && manager.performance.shows_cpu(),
        "clear" => manager.tasks.has_past(),
        _ => true,
    }
}

/// Whether it is what there is now. `None` if it isn't about that.
fn is_checked(manager: &Manager, name: &str) -> Option<bool> {
    match name {
        "list" => Some(!manager.is_tree),
        "tree" => Some(manager.is_tree),
        name => Tab::parse(name).map(|tab| tab == manager.tab),
    }
}

pub fn menus(manager: &Manager) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    props.extend(byo_kit::bar::standard(title, name));
                    if *name == "cores" {
                        props.extend(cores_item(manager.performance.each_core));
                    } else if let Some(is_on) = is_checked(manager, name) {
                        props.push(val("type", "radio"));
                        flag_if(&mut props, "checked", is_on);
                    }
                    flag_if(&mut props, "disabled", !is_possible(manager, name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

pub fn bar(manager: &Manager) -> Vec<Part> {
    let button = |name: &str, icon: &str, label: &str, more: Option<Prop>| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !is_possible(manager, name));
        props.extend(more);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    if manager.is_narrow() {
        return narrow_bar(manager);
    }
    let tabs = Part::new("button-group", "tabs", |id, page| {
        let props = [
            val("name", "tabs"),
            val("label", "Pages"),
            val("priority", "2"),
            flag("always"),
        ];
        page.put_with("button-group", id, &props, |page| {
            for (tab, name, label) in Tab::ALL {
                let mut props = vec![val("label", label)];
                flag_if(&mut props, "selected", tab == manager.tab);
                page.put("button", &format!("do-{name}"), &props);
            }
        });
    });
    let space = Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    });
    let find = search(manager, "w-36 shrink-0", None);
    let modes = Part::new("button-group", "modes", |id, page| {
        let mut props = vec![
            val("name", "modes"),
            val("label", "View"),
            val("priority", "-1"),
        ];
        let can = is_possible(manager, "tree");
        flag_if(&mut props, "disabled", !can);
        page.put_with("button-group", id, &props, |page| {
            for (name, icon, label) in [
                ("list", "sf:list.bullet fd:view-list", "As List"),
                ("tree", "sf:list.bullet.indent fd:view-list-tree", "As Tree"),
            ] {
                let mut props = vec![val("label", label), val("icon", icon)];
                flag_if(&mut props, "disabled", !can);
                let is_on = can && is_checked(manager, name) == Some(true);
                flag_if(&mut props, "selected", is_on);
                page.put("button", &format!("do-{name}"), &props);
            }
        });
    });
    let force = "sf:xmark.octagon.fill fd:edit-bomb fd:process-stop";
    vec![
        tabs,
        space,
        find,
        modes,
        button(
            "info",
            "sf:info.circle fd:dialog-information",
            "Show Info",
            None,
        ),
        button("end", "sf:xmark.octagon fd:process-stop", "Quit…", None),
        // For those who want it
        button("force", force, "Force Quit…", Some(flag("hidden"))),
    ]
}

/// The field to search in
fn search(manager: &Manager, class: &str, more: Option<Prop>) -> Part {
    let is_table = manager.tab.is_table();
    Part::new("toolbar-item", "search", |id, page| {
        let mut props = vec![val("label", "Search"), flag("field"), val("priority", "1")];
        props.extend(more);
        page.put_with("toolbar-item", id, &props, |page| {
            let mut props = vec![
                val("placeholder", "Search"),
                val("purpose", "search"),
                val("spelling", "off"),
                val("events", "input"),
                val("variant", "bubble"),
                val("class", class),
            ];
            flag_if(&mut props, "disabled", !is_table);
            page.put("text-field", "find", &props);
        });
    })
}

/// A menu for the pages, and the search. All else is in the menus of the app.
fn narrow_bar(manager: &Manager) -> Vec<Part> {
    let pages = Part::new("toolbar-item", "pages", |id, page| {
        let props = [val("label", "Pages"), val("priority", "2"), flag("always")];
        page.put_with("toolbar-item", id, &props, |page| {
            let options = Tab::ALL.map(|(_, name, label)| format!("{name}={label}"));
            let props = [
                val("options", options.join("\n")),
                val("value", manager.tab.name()),
                val("variant", "bubble"),
                val("class", "w-36 shrink-0"),
            ];
            page.put("select", "page-menu", &props);
        });
    });
    vec![pages, search(manager, "w-full", Some(flag("flexible")))]
}

/// The columns, with the widths that someone has given them
fn columns(manager: &Manager) -> String {
    if manager.is_narrow() {
        let lines = columns_of(manager).iter().map(|Column(sort, label, ..)| {
            let others = (FEW - 1) as f64 * FEW_WIDTH;
            let (width, side) = match sort {
                Sort::Name => (manager.width - others - EDGES, ""),
                _ => (FEW_WIDTH, " right"),
            };
            // “Energy impact” would be cut off.
            let label = label.split(' ').next().unwrap_or_default();
            format!("{}={label} {width}{side}", sort.name())
        });
        return lines.collect::<Vec<_>>().join("\n");
    }
    let widths = &manager.layout().widths;
    let width_of = |name: &str| {
        let mut all = widths.split_whitespace().filter_map(|w| w.split_once('='));
        let found = all.find(|(n, _)| *n == name)?;
        found.1.parse::<f64>().ok().filter(|w| *w >= 40.0)
    };
    let lines = columns_of(manager).iter();
    let lines = lines.map(|Column(sort, label, width, is_right)| {
        let name = sort.name();
        let width = width_of(name).unwrap_or(f64::from(*width));
        let side = if *is_right { " right" } else { "" };
        format!("{name}={label} {width}{side}")
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// A new list, with a line below it
pub fn table(manager: &Manager, list: &str, page: &mut Page) {
    let around = [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        // The right button, for all that is chosen
        val("events", "pointerdown"),
    ];
    page.put_with("view", &format!("{list}-around"), &around, |page| {
        if manager.tab == Tab::Energy {
            let class = "w-full flex-col gap-2 px-4 py-3 shrink-0 border-b border-line-faint";
            page.view("energy-top", class, |_| ());
        }
        let props = [
            val("count", "0"),
            val(
                "item-height",
                if device::is_phone("w") { "44" } else { "28" },
            ),
            val("selection", "multiple"),
            val("columns", columns(manager)),
            val("class", "w-full flex-1 min-h-0"),
        ];
        page.put("list-view", list, &props);
    });
    let class = "w-full shrink-0 px-status py-1.5 pb-safe-or-1.5 skin-status-bar";
    page.view(&format!("{list}-foot"), class, |page| {
        let field = "w-full flex-row items-center skin-status-field";
        page.view(&format!("{list}-field"), field, |page| {
            let class = "flex-1 min-w-0 text-xs text-fg-muted truncate";
            page.text(&format!("{list}-status"), "", class);
        });
    });
}

pub fn sort_props(sort: Sort, is_down: bool) -> [Prop; 2] {
    let down = match is_down {
        true => flag("descending"),
        false => Prop::remove("descending"),
    };
    [val("sort", sort.name()), down]
}

/// What a row has in a column, and in which color
fn cell(sort: Sort, row: &Row, is_measured: bool) -> (String, &'static str) {
    let (node, used) = (&row.node, &row.used);
    let show = |value: Option<f64>| match value {
        None => "–".to_owned(),
        Some(value) if is_measured => describe_watts(value),
        Some(value) => format!("{value:.1}"),
    };
    match sort {
        Sort::Cpu => (format!("{:.1}%", used.cpu), "text-fg"),
        Sort::Memory => {
            let memory = Some(used.memory).filter(|m| *m > 0);
            let memory = memory.map(|m| describe_size(m as f64));
            (memory.unwrap_or_default(), "text-fg")
        }
        Sort::Energy => (show(used.energy), "text-fg"),
        Sort::Average => (show(used.average), "text-fg"),
        Sort::Wakes => {
            let wakes = used.wakes.map_or("–".to_owned(), |w| format!("{w:.0}"));
            (wakes, "text-fg-muted")
        }
        Sort::Pid => {
            let pid = node.pid.map(|pid| pid.to_string());
            (pid.unwrap_or_default(), "text-fg-muted")
        }
        Sort::User => (node.user.clone(), "text-fg-muted"),
        Sort::Name => (node.name.clone(), "text-fg"),
    }
}

/// One in the list. `can_open` is for lists where some have something below them.
pub fn row(manager: &Manager, list: &str, index: usize, can_open: bool) -> Option<Part> {
    let row = manager.rows.get(index)?;
    let columns = columns_of(manager).iter().skip(1);
    let place = [val("index", index.to_string())];
    Some(Part::new(
        "list-item",
        format!("{list}-r{index}"),
        |id, page| {
            page.put_with("list-item", id, &place, |page| {
                page.slot("name", |page| draw_name(list, index, row, can_open, page));
                for Column(sort, ..) in columns {
                    let (content, color) = cell(*sort, row, manager.is_measured);
                    // What a section uses isn't about any program.
                    let color = match row.node.key {
                        Key::Section(_) => "text-fg-muted",
                        _ => color,
                    };
                    let name = sort.name();
                    page.slot(name, |page| {
                        let class = format!("text-xs whitespace-nowrap {color}");
                        page.text(&format!("{id}-{name}"), &content, &class);
                    });
                }
            });
        },
    ))
}

/// How far a row is to the right. Those that are far down get less for each level, as their names need
/// space, too.
fn indent(depth: usize) -> usize {
    const WIDE: usize = 6;
    depth.min(WIDE) * 12 + depth.saturating_sub(WIDE) * 6
}

fn draw_name(list: &str, index: usize, row: &Row, can_open: bool, page: &mut Page) {
    let (node, id) = (&row.node, format!("{list}-r{index}"));
    let is_section = matches!(node.key, Key::Section(_));
    let class = "w-full min-w-0 flex-row items-center gap-1.5";
    page.view(&format!("{id}-m"), class, |page| {
        if can_open {
            let space = [
                val("class", "shrink-0"),
                val("width", indent(row.depth).to_string()),
            ];
            page.put("view", &format!("{id}-d"), &space);
            page.row_button(&format!("{list}-t{index}"), row.is_open);
        }
        if !is_section {
            let icon = [
                val("name", &*node.icon),
                val("size", "16"),
                val("class", "shrink-0"),
            ];
            page.put("icon", &format!("{id}-i"), &icon);
        }
        let class = match is_section {
            true => "text-sm font-semibold text-fg whitespace-nowrap",
            false => "text-sm text-fg truncate min-w-0",
        };
        page.text(&format!("{id}-n"), &node.name, class);
        if is_section || row.is_open == Some(false) {
            let count = format!("({})", row.count);
            let class = "text-xs text-fg-muted whitespace-nowrap";
            page.text(&format!("{id}-c"), &count, class);
        }
        if node.is_hanging {
            let class = "text-xs text-danger whitespace-nowrap";
            page.text(&format!("{id}-h"), "Not responding", class);
        }
    });
}

/// The line below the list
pub fn status(manager: &Manager) -> String {
    let count = |count: usize, one: &str, more: &str| match count {
        1 => format!("1 {one}"),
        count => format!("{count} {more}"),
    };
    let mut parts = Vec::new();
    let chosen = manager.chosen.len();
    if chosen > 1 {
        parts.push(format!("{chosen} selected"));
    }
    parts.push(count(manager.processes.len(), "process", "processes"));
    if let Some(sample) = manager.performance.sample() {
        parts.push(format!("CPU {:.0}%", sample.cpu));
        let (used, total) = sample.memory;
        parts.push(format!(
            "Memory {}",
            describe_part(used as f64, total as f64)
        ));
    }
    parts.join("  ·  ")
}

/// A dialog that hangs below the toolbar
fn sheet(title: &str, size: (u32, u32), page: &mut Page, inside: impl FnOnce(&mut Page)) {
    let window = [
        val("title", title),
        val("app-id", APP),
        val("parent", "w"),
        flag("sheet"),
        flag("modal"),
        val("width", size.0.to_string()),
        val("height", size.1.to_string()),
    ];
    page.put_with("app-window", "sheet", &window, |page| {
        let class = byo_kit::page::SHEET;
        let body = [
            val("class", class),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("view", "sheet-body", &body, inside);
    });
}

/// Ask before something ends.
pub fn ask(names: &[String], force: bool, has_system: bool, page: &mut Page) {
    let what = match names {
        [name] => format!("“{}”", byo_kit::page::shorten(name, 40)),
        names => format!("{} processes", names.len()),
    };
    let note = match (force, has_system) {
        (false, _) => "You may be asked to save your changes first.",
        (true, false) => "Unsaved changes will be lost.",
        (true, true) => {
            "This is part of BYO/OS. Most parts restart automatically, but quitting some of \
             them, such as the compositor, closes all apps. Unsaved changes will be lost."
        }
    };
    let alert = match force {
        true => Alert::new(&format!("Force Quit {what}?")).danger("yes", "Force Quit"),
        false => Alert::new(&format!("Quit {what}?")).button("yes", "Quit"),
    };
    let alert = alert.text(note).cancel().with("app-id", APP);
    alert.parent("w").put("ask", page);
}

fn describe_moment(seconds: u64) -> String {
    let time = i64::try_from(seconds).ok().filter(|s| *s > 0);
    let time = time.and_then(|s| jiff::Timestamp::from_second(s).ok());
    time.map_or(String::new(), |time| {
        let time = time.to_zoned(jiff::tz::TimeZone::system());
        time.strftime(&byo_kit::formats::shown("%-d %B %Y at %H:%M"))
            .to_string()
    })
}

/// Everything about a process. `parent` is what the one is called that has started it, and `now` in seconds
/// since 1970.
pub fn info(details: &Details, parent: Option<&str>, now: u64, page: &mut Page) {
    let parent = match (details.parent, parent) {
        (Some(pid), Some(name)) => format!("{name} ({pid})"),
        (Some(pid), None) if pid > 0 => pid.to_string(),
        _ => String::new(),
    };
    let size = |bytes: u64| match bytes {
        0 => String::new(),
        bytes => describe_size(bytes as f64),
    };
    let runs = now
        .checked_sub(details.started)
        .filter(|_| details.started > 0);
    let rows = [
        ("Process ID", details.pid.to_string()),
        ("User", details.user.clone()),
        ("Parent process", parent),
        ("Started", describe_moment(details.started)),
        ("Running for", runs.map_or(String::new(), describe_duration)),
        ("Memory", size(details.memory)),
        ("Read from disk", size(details.read)),
        ("Written to disk", size(details.written)),
        ("Executable", details.program.clone()),
        ("Command", describe_command(&details.command)),
        ("Working folder", details.folder.clone()),
    ];
    sheet(&details.name, (520, 440), page, |page| {
        let class = byo_kit::page::SHEET_TITLE;
        page.text("sheet-title", &details.name, class);
        // It goes over the padding of the sheet, so that its bar is at the edge.
        let class = "flex-1 min-h-0 -mx-dialog";
        page.scroll("sheet-rows", class, "flex-col gap-2 px-dialog", |page| {
            for (i, (label, value)) in rows.iter().filter(|(_, v)| !v.is_empty()).enumerate() {
                let id = format!("fact-{i}");
                page.view(&id, "w-full shrink-0 flex-row gap-3", |page| {
                    let class = "text-sm text-fg-muted w-32 shrink-0";
                    page.text(&format!("{id}-label"), label, class);
                    let class = "text-sm text-fg break-words flex-1 min-w-0";
                    page.text(&format!("{id}-value"), value, class);
                });
            }
        });
        let class = "w-full shrink-0 flex-row justify-end";
        page.view("sheet-buttons", class, |page| {
            let props = [val("label", "Done"), val("variant", "primary")];
            page.put("button", "sheet-done", &props);
        });
    });
}

/// What the right button shows
pub fn popup(manager: &Manager, at: &[Prop], page: &mut Page) {
    page.put_with("popup", "popup", at, |page| {
        for (name, label, keys) in MENUS[0].1.iter().take(4) {
            if *name == "-" {
                page.put("menu-item", "pop-line", &[val("type", "separator")]);
                continue;
            }
            let mut props = vec![val("label", *label), val("shortcut", *keys)];
            flag_if(&mut props, "disabled", !is_possible(manager, name));
            flag_if(&mut props, "danger", *name == "force");
            page.put("menu-item", &format!("pop-{name}"), &props);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::indent;

    #[test]
    fn levels() {
        assert_eq!([0, 1, 6, 7, 10].map(indent), [0, 12, 72, 78, 96]);
    }
}
