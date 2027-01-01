//! What the window looks like.

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::device;
use byo_kit::dialog::Actions;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Sheet, flag_if};
use byo_kit::trc;
use byo_kit::{formats, tr, tr_later, tr_now, trc_later, trn};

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
        trc_later!("menu", "File"),
        &[
            ("info", tr_later!("Show Info"), "Ctrl+I"),
            LINE,
            ("end", tr_later!("Quit…"), "Ctrl+Backspace"),
            ("force", tr_later!("Force Quit…"), "Ctrl+Shift+Backspace"),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[("find", tr_later!("Find…"), "Ctrl+F")],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("apps", tr_later!("Apps"), "Ctrl+1"),
            ("processes", tr_later!("Processes"), "Ctrl+2"),
            ("performance", tr_later!("Performance"), "Ctrl+3"),
            ("energy", tr_later!("Energy"), "Ctrl+4"),
            // Translators: What takes the computer a while, such as copying files
            ("tasks", tr_later!("Tasks"), "Ctrl+5"),
            LINE,
            ("list", tr_later!("As List"), "Ctrl+Shift+L"),
            ("tree", tr_later!("As Tree"), "Ctrl+Shift+T"),
            ("cores", tr_later!("Graph for Each Core"), "Ctrl+Shift+C"),
            LINE,
            ("clear", tr_later!("Clear Recent Tasks"), ""),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
];

/// A column, how wide it is, and whether it has numbers
struct Column(Sort, &'static str, u32, bool);

/// Wider than any window. A list makes its first column narrower until there is space for the others, so
/// this one gets all that they leave.
const REST: u32 = 4000;

const COLUMNS: [Column; 5] = [
    Column(Sort::Name, tr_later!("Name"), REST, false),
    Column(Sort::Cpu, tr_later!("CPU"), 80, true),
    Column(Sort::Memory, tr_later!("Memory"), 100, true),
    Column(Sort::Pid, "PID", 80, true),
    Column(Sort::User, tr_later!("User"), 110, false),
];

/// If energy is measured
const MEASURED: [Column; 5] = [
    Column(Sort::Name, tr_later!("Name"), REST, false),
    // Translators: Electrical power, such as in watts
    Column(Sort::Energy, tr_later!("Power"), 100, true),
    // Translators: Column with the average energy use of a program
    Column(Sort::Average, tr_later!("Average"), 100, true),
    Column(Sort::Wakes, tr_later!("Wake-ups/s"), 100, true),
    Column(Sort::Pid, "PID", 80, false),
];

const GUESSED: [Column; 5] = [
    Column(Sort::Name, tr_later!("Name"), REST, false),
    Column(Sort::Energy, tr_later!("Energy impact"), 120, true),
    // Translators: Column with the average energy use of a program
    Column(Sort::Average, tr_later!("Average"), 100, true),
    Column(Sort::Wakes, tr_later!("Wake-ups/s"), 100, true),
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
        val("title", tr!("Task Manager")),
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
            val("class", byo_kit::page::WINDOW),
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
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        if name == "cores" {
            item.props.extend(cores_item(manager.performance.each_core));
        } else if let Some(is_on) = is_checked(manager, name) {
            item.choose(is_on);
        }
        item.disable(!is_possible(manager, name));
    })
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
            val("label", tr!("Pages")),
            val("priority", "2"),
            flag("always"),
        ];
        page.put_with("button-group", id, &props, |page| {
            for (tab, name, label) in Tab::ALL {
                let mut props = vec![val("label", tr_now!(label))];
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
            val("label", trc!("noun", "View")),
            val("priority", "-1"),
        ];
        let can = is_possible(manager, "tree");
        flag_if(&mut props, "disabled", !can);
        page.put_with("button-group", id, &props, |page| {
            for (name, icon, label) in [
                ("list", "sf:list.bullet fd:view-list", tr!("As List")),
                (
                    "tree",
                    "sf:list.bullet.indent fd:view-list-tree",
                    tr!("As Tree"),
                ),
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
            tr!("Show Info"),
            None,
        ),
        button(
            "end",
            "sf:xmark.octagon fd:process-stop",
            tr!("Quit…"),
            None,
        ),
        // For those who want it
        button("force", force, tr!("Force Quit…"), Some(flag("hidden"))),
    ]
}

/// The field to search in
fn search(manager: &Manager, class: &str, more: Option<Prop>) -> Part {
    let is_table = manager.tab.is_table();
    Part::new("toolbar-item", "search", |id, page| {
        let mut props = vec![
            val("label", tr!("Search")),
            flag("field"),
            val("priority", "1"),
        ];
        props.extend(more);
        page.put_with("toolbar-item", id, &props, |page| {
            let mut props = vec![
                val("placeholder", tr!("Search")),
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
        let props = [
            val("label", tr!("Pages")),
            val("priority", "2"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let options = Tab::ALL.map(|(_, name, label)| format!("{name}={}", tr_now!(label)));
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
            let label = tr_now!(label).split(' ').next().unwrap_or_default();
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
        format!("{name}={} {width}{side}", tr_now!(label))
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
        Sort::Cpu => (
            tr!("{number}%", number = formats::fixed(used.cpu, 1)),
            "text-fg",
        ),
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
            page.text(&format!("{id}-h"), tr!("Not responding"), class);
        }
    });
}

/// The line below the list
pub fn status(manager: &Manager) -> String {
    let mut parts = Vec::new();
    let chosen = manager.chosen.len();
    if chosen > 1 {
        // Translators: Processes
        parts.push(trn!("{count} selected", "{count} selected", chosen));
    }
    parts.push(trn!(
        "{count} process",
        "{count} processes",
        manager.processes.len()
    ));
    if let Some(sample) = manager.performance.sample() {
        parts.push(tr!(
            "CPU {percent}",
            percent = formats::percent(sample.cpu / 100.0)
        ));
        let (used, total) = sample.memory;
        parts.push(tr!(
            "Memory {part}",
            part = describe_part(used as f64, total as f64)
        ));
    }
    parts.join("  ·  ")
}

/// Ask before something ends.
pub fn ask(names: &[String], force: bool, has_system: bool, page: &mut Page) {
    let title = match (names, force) {
        ([name], true) => tr!(
            "Force Quit “{name}”?",
            name = byo_kit::page::shorten(name, 40)
        ),
        ([name], false) => tr!("Quit “{name}”?", name = byo_kit::page::shorten(name, 40)),
        (_, true) => trn!(
            "Force Quit {count} process?",
            "Force Quit {count} processes?",
            names.len()
        ),
        (_, false) => trn!(
            "Quit {count} process?",
            "Quit {count} processes?",
            names.len()
        ),
    };
    let note = match (force, has_system) {
        (false, _) => tr!("You may be asked to save your changes first."),
        (true, false) => tr!("Unsaved changes will be lost."),
        (true, true) => {
            tr!(
                "This is part of BYO/OS. Most parts restart automatically, but quitting some of \
             them, such as the compositor, closes all apps. Unsaved changes will be lost."
            )
        }
    };
    let alert = match force {
        true => Alert::new(&title).danger("yes", tr!("Force Quit")),
        false => Alert::new(&title).button("yes", tr!("Quit")),
    };
    let alert = alert.text(note).cancel().with("app-id", APP);
    alert.parent("w").put("ask", page);
}

fn describe_moment(seconds: u64) -> String {
    let time = i64::try_from(seconds).ok().filter(|s| *s > 0);
    let time = time.and_then(|s| jiff::Timestamp::from_second(s).ok());
    time.map_or(String::new(), |time| {
        let time = time.to_zoned(jiff::tz::TimeZone::system());
        formats::time(&time, "%-d %B %Y at %H:%M")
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
        (tr!("Process ID"), details.pid.to_string()),
        (tr!("User"), details.user.clone()),
        (tr!("Parent process"), parent),
        // Translators: A label for when the process was started
        (tr!("Started"), describe_moment(details.started)),
        (
            tr!("Running for"),
            runs.map_or(String::new(), describe_duration),
        ),
        (tr!("Memory"), size(details.memory)),
        (tr!("Read from disk"), size(details.read)),
        (tr!("Written to disk"), size(details.written)),
        // Translators: A noun: the file of the program
        (tr!("Executable"), details.program.clone()),
        (tr!("Command"), describe_command(&details.command)),
        (tr!("Working folder"), details.folder.clone()),
    ];
    let content = |page: &mut Page| {
        page.view("sheet-rows", "w-full shrink-0 flex-col gap-2", |page| {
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
    };
    let actions = Actions::new().confirm("sheet-done", tr!("Done"));
    Sheet::new(APP, &details.name, 520).draw(page, content, actions);
}

/// What the right button shows
pub fn popup(manager: &Manager, at: &[Prop], page: &mut Page) {
    page.put_with("popup", "popup", at, |page| {
        for (name, label, keys) in MENUS[0].1.iter().take(4) {
            if *name == "-" {
                page.put("menu-item", "pop-line", &[val("type", "separator")]);
                continue;
            }
            let mut props = vec![val("label", tr_now!(label)), val("shortcut", *keys)];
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
