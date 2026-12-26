//! What the window looks like.

use byo::Prop;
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
            ("info", "Information", "Ctrl+I"),
            LINE,
            ("end", "End…", "Ctrl+Backspace"),
            ("force", "Force to end…", "Ctrl+Shift+Backspace"),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    ("Edit", &[("find", "Find", "Ctrl+F")]),
    (
        "View",
        &[
            ("apps", "Apps", "Ctrl+1"),
            ("processes", "Processes", "Ctrl+2"),
            ("performance", "Performance", "Ctrl+3"),
            ("energy", "Energy", "Ctrl+4"),
            ("tasks", "Tasks", "Ctrl+5"),
            LINE,
            ("list", "As a list", "Ctrl+Shift+L"),
            ("tree", "As a tree", "Ctrl+Shift+T"),
            ("cores", "A graph for each core", "Ctrl+Shift+C"),
            LINE,
            ("clear", "Clear earlier tasks", ""),
            LINE,
            ("toolbar", "Customize toolbar…", ""),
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
    Column(Sort::Pid, "ID", 80, true),
    Column(Sort::User, "User", 110, false),
];

/// If energy is measured
const MEASURED: [Column; 5] = [
    Column(Sort::Name, "Name", REST, false),
    Column(Sort::Energy, "Power", 100, true),
    Column(Sort::Average, "Average", 100, true),
    Column(Sort::Wakes, "Wake-ups/s", 100, true),
    Column(Sort::Pid, "ID", 80, false),
];

const GUESSED: [Column; 5] = [
    Column(Sort::Name, "Name", REST, false),
    Column(Sort::Energy, "Energy impact", 120, true),
    Column(Sort::Average, "Average", 100, true),
    Column(Sort::Wakes, "Wake-ups/s", 100, true),
    Column(Sort::Pid, "ID", 80, false),
];

fn columns_of(manager: &Manager) -> &'static [Column] {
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
        val("bar-height", "52"),
        val("min-width", "520"),
        val("min-height", "320"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        let body = [
            val(
                "class",
                "w-full h-full flex-col bg-surface rounded-concentric overflow-clip",
            ),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("view", "body", &body, |page| {
            let class =
                "w-full h-safe-top-or-13 px-safe-top-or-3 shrink-0 border-b border-line-faint";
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
    let is_table = manager.tab.is_table();
    let find = Part::new("toolbar-item", "search", |id, page| {
        let props = [val("label", "Search"), flag("field"), val("priority", "1")];
        page.put_with("toolbar-item", id, &props, |page| {
            let mut props = vec![
                val("placeholder", "Search"),
                val("spelling", "off"),
                val("events", "input"),
                val("variant", "bubble"),
                val("class", "w-36 shrink-0"),
            ];
            flag_if(&mut props, "disabled", !is_table);
            page.put("text-field", "find", &props);
        });
    });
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
                ("list", "sf:list.bullet fd:view-list", "As a list"),
                (
                    "tree",
                    "sf:list.bullet.indent fd:view-list-tree",
                    "As a tree",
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
            "Information",
            None,
        ),
        button("end", "sf:xmark.octagon fd:process-stop", "End…", None),
        // For those who want it
        button("force", force, "Force to end…", Some(flag("hidden"))),
    ]
}

/// The columns, with the widths that someone has given them
fn columns(manager: &Manager) -> String {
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
            val("item-height", "28"),
            val("selection", "multiple"),
            val("columns", columns(manager)),
            val("class", "w-full flex-1 min-h-0"),
        ];
        page.put("list-view", list, &props);
    });
    let class = "w-full shrink-0 border-t border-line-faint px-4 py-1.5 pb-safe-or-1.5";
    page.view(&format!("{list}-foot"), class, |page| {
        let class = "text-xs text-fg-muted truncate";
        page.text(&format!("{list}-status"), "", class);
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
        Sort::Cpu => (format!("{:.1} %", used.cpu), "text-fg"),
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
            chevron(&format!("{list}-t{index}"), row.is_open, page);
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
            page.text(&format!("{id}-h"), "not responding", class);
        }
    });
}

/// Two edges of a box that is turned, which no font has to have
fn chevron(id: &str, is_open: Option<bool>, page: &mut Page) {
    let class = "w-4 h-5 shrink-0 flex-row items-center justify-center";
    let Some(is_open) = is_open else {
        return page.view(id, class, |_| ());
    };
    page.press(id, class, |page| {
        let turn = if is_open { "rotate-45" } else { "-rotate-45" };
        let class =
            format!("w-[6px] h-[6px] border-r-[1.5px] border-b-[1.5px] border-fg-muted {turn}");
        page.view(&format!("{id}-c"), &class, |_| ());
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
        parts.push(format!("{chosen} chosen"));
    }
    parts.push(count(manager.processes.len(), "process", "processes"));
    if let Some(sample) = manager.performance.sample() {
        parts.push(format!("CPU {:.0} %", sample.cpu));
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
        let class = "w-full h-full flex-col gap-3 p-5 bg-surface rounded-concentric overflow-clip";
        let body = [
            val("class", class),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("view", "sheet-body", &body, inside);
    });
}

fn buttons(all: &[(&str, &str, &str)], page: &mut Page) {
    let class = "w-full shrink-0 flex-row justify-end gap-2";
    page.view("sheet-buttons", class, |page| {
        for (name, label, variant) in all {
            let props = [val("label", *label), val("variant", *variant)];
            page.put("button", &format!("sheet-{name}"), &props);
        }
    });
}

/// Ask before something ends.
pub fn ask(names: &[String], force: bool, has_system: bool, page: &mut Page) {
    let what = match names {
        [name] => format!("“{}”", byo_kit::page::shorten(name, 40)),
        names => format!("{} programs", names.len()),
    };
    let (title, note, button) = match (force, has_system) {
        (false, _) => (
            format!("End {what}?"),
            "It is asked to end, so it can still save something, or ask you what to do.",
            ("yes", "End", "primary"),
        ),
        (true, false) => (
            format!("Force {what} to end?"),
            "It ends at once. What isn’t saved is lost.",
            ("yes", "Force to end", "danger"),
        ),
        (true, true) => (
            format!("Force {what} to end?"),
            "It is a part of BYO/OS. Most of them start again by themselves, but without some of \
             them, such as the compositor, all apps end and what isn’t saved is lost.",
            ("yes", "Force to end", "danger"),
        ),
    };
    let height = if has_system { 196 } else { 160 };
    sheet(&title, (420, height), page, |page| {
        let class = "text-base font-semibold text-fg break-words w-full";
        page.text("sheet-title", &title, class);
        let class = "text-sm text-fg-muted break-words w-full flex-1";
        page.text("sheet-note", note, class);
        buttons(&[("no", "Cancel", "default"), button], page);
    });
}

fn describe_moment(seconds: u64) -> String {
    let time = i64::try_from(seconds).ok().filter(|s| *s > 0);
    let time = time.and_then(|s| jiff::Timestamp::from_second(s).ok());
    time.map_or(String::new(), |time| {
        let time = time.to_zoned(jiff::tz::TimeZone::system());
        time.strftime("%-d %B %Y at %H:%M").to_string()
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
        ("ID", details.pid.to_string()),
        ("User", details.user.clone()),
        ("Started by", parent),
        ("Started on", describe_moment(details.started)),
        ("Runs for", runs.map_or(String::new(), describe_duration)),
        ("Memory", size(details.memory)),
        ("Read from disks", size(details.read)),
        ("Written to disks", size(details.written)),
        ("Program", details.program.clone()),
        ("Command", describe_command(&details.command)),
        ("Folder", details.folder.clone()),
    ];
    sheet(&details.name, (520, 440), page, |page| {
        let class = "text-base font-semibold text-fg truncate w-full shrink-0";
        page.text("sheet-title", &details.name, class);
        let class = "w-full flex-1 min-h-0 flex-col gap-2 overflow-y-scroll";
        page.view("sheet-rows", class, |page| {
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
        buttons(&[("no", "Done", "primary")], page);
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
