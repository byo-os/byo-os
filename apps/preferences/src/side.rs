//! The sidebar: all pages, or what was found.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};

use crate::pages::{Found, Info, find};

/// The field to search in. It stays, while what is below it changes.
pub fn draw_field(page: &mut Page) {
    let props = [
        val("class", "w-full shrink-0 p-sidebar"),
        // The arrows lead to what was found.
        val("events", "keydown capture"),
    ];
    page.put_with("view", "find-box", &props, |page| {
        let props = [
            val("placeholder", "Search"),
            val("purpose", "search"),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-full"),
        ];
        page.put("text-field", "find", &props);
    });
}

/// The ID of the list, for all pages as well as for what was found
pub const LIST: &str = "side";

pub fn draw_list(page: &mut Page) {
    let props = [
        // The keyboard stays in the field, or on the page.
        val("focusable", "controls"),
        val("class", "w-full flex-1 min-h-0"),
    ];
    page.put("source-list", LIST, &props);
}

/// The pages in their groups, with what is above each of these
fn rows<'a>(all: &[&'a Info]) -> Vec<Result<&'a Info, &'static str>> {
    let mut rows = Vec::new();
    let mut group = "";
    for info in all {
        if info.group != group {
            group = info.group;
            rows.push(Err(group));
        }
        rows.push(Ok(*info));
    }
    rows
}

/// The page at a place in the list
pub fn page_at(all: &[&Info], index: usize) -> Option<&'static str> {
    rows(all).get(index)?.ok().map(|info| info.name)
}

pub fn place_of(all: &[&Info], name: &str) -> Option<usize> {
    let mut rows = rows(all).into_iter();
    rows.position(|row| row.is_ok_and(|info| info.name == name))
}

fn heading(id: &str, index: usize, label: &str, page: &mut Page) {
    let props = [
        val("index", index.to_string()),
        val("label", label),
        flag("heading"),
    ];
    page.put("source-item", id, &props);
}

pub fn pages(all: &[&Info]) -> Vec<Part> {
    let rows = rows(all).into_iter().enumerate();
    let parts = rows.map(|(i, row)| match row {
        Err(group) => Part::new("source-item", format!("group-{group}"), |id, page| {
            heading(id, i, group, page);
        }),
        Ok(info) => Part::new("source-item", format!("go-{}", info.name), |id, page| {
            let props = [
                val("index", i.to_string()),
                val("label", info.shown_title()),
                val("icon", info.icon),
            ];
            page.put("source-item", id, &props);
        }),
    });
    parts.collect()
}

pub fn found(all: &[Found]) -> Vec<Part> {
    if all.is_empty() {
        return vec![Part::new("source-item", "found-none", |id, page| {
            heading(id, 0, "No results", page);
        })];
    }
    let parts = all.iter().enumerate().filter_map(|(i, found)| {
        let info = find(found.page)?;
        Some(Part::new(
            "source-item",
            format!("found-{i}"),
            |id, page| {
                let mut props = vec![
                    val("index", i.to_string()),
                    val("label", found.label),
                    val("icon", info.icon),
                ];
                props.extend(found.row.map(|_| val("detail", info.shown_title())));
                page.put("source-item", id, &props);
            },
        ))
    });
    parts.collect()
}

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const VIEW: [Item; 4] = [
    ("find", "Search", "Ctrl+F"),
    ("-", "", ""),
    ("previous", "Previous Page", "Up"),
    ("next", "Next Page", "Down"),
];

pub fn draw_menus(page: &mut Page) {
    let item = |page: &mut Page, (name, label, keys): Item| {
        let id = format!("do-{name}");
        if name == "-" {
            return page.put("menu-item", "do-line", &[val("type", "separator")]);
        }
        page.put(
            "menu-item",
            &id,
            &[val("label", label), val("shortcut", keys)],
        );
    };
    page.put_with("menu", "main-menu", &[val("window", "settings")], |page| {
        page.put_with("menu-item", "title-file", &[val("label", "File")], |page| {
            item(page, ("close", "Close", "Ctrl+W"));
        });
        page.put_with("menu-item", "title-view", &[val("label", "View")], |page| {
            VIEW.into_iter().for_each(|i| item(page, i));
        });
        page.put("menu-item", "title-go", &[val("label", "Go")]);
    });
}

/// What is in the menu “Go”, as not every computer has all pages
pub fn menu(all: &[&Info], shown: &str) -> Vec<Part> {
    let items = all.iter().map(|info| {
        Part::new("menu-item", format!("to-{}", info.name), |id, page| {
            let mut props = vec![val("label", info.shown_title()), val("type", "radio")];
            props.extend((info.name == shown).then(|| flag("checked")));
            page.put("menu-item", id, &props);
        })
    });
    items.collect()
}
