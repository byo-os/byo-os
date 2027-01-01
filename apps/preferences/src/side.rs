//! The sidebar: all pages, or what was found.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::split;
use byo_kit::{tr, tr_later, tr_now, trc, trc_later};

use crate::account;
use crate::pages::{Found, Info, all_inside};

/// The field to search in, below the buttons of the window. It stays, while what is below it changes.
pub fn draw_field(page: &mut Page) {
    // The arrows lead to what was found.
    let props = [val("class", "w-full"), val("events", "keydown capture")];
    let field = Part::new("view", "find-box", |id, page| {
        page.put_with("view", id, &props, |page| {
            let props = [
                val("placeholder", tr!("Search")),
                val("purpose", "search"),
                val("spelling", "off"),
                val("events", "input"),
                val("variant", "bubble"),
                val("class", "w-full"),
            ];
            page.put("text-field", "find", &props);
        });
    });
    page.view("side-top", split::ABOVE_LIST, |page| {
        split::search_row(field).draw(page);
    });
}

/// What [`draw_field`] says, in another language
pub fn speak(page: &mut Page) {
    page.patch("text-field", "find", &[val("placeholder", tr!("Search"))]);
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
    // The first ones have no heading.
    let mut group = all.first().map_or("", |info| info.group);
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

/// `account` draws the row for that one, which is about a person.
pub fn pages(all: &[&Info], account: impl Fn(usize, &str) -> Part) -> Vec<Part> {
    let rows = rows(all).into_iter().enumerate();
    let parts = rows.map(|(i, row)| match row {
        Err(group) => Part::new("source-item", format!("group-{group}"), |id, page| {
            heading(id, i, tr_now!(group), page);
        }),
        Ok(info) if info.name == account::NAME => account(i, &format!("go-{}", info.name)),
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
            heading(id, 0, tr!("No results"), page);
        })];
    }
    let parts = all.iter().enumerate().map(|(i, found)| {
        Part::new("source-item", format!("found-{i}"), |id, page| {
            let mut props = vec![
                val("index", i.to_string()),
                val("label", &*found.label),
                val("icon", found.place.icon()),
            ];
            // Where it is: the page of a row, or the one that leads to a page
            let around = match found.row {
                Some(_) => Some(found.place.info()),
                None => found.place.parent().map(|p| p.info()),
            };
            props.extend(around.map(|info| val("detail", info.shown_title())));
            page.put("source-item", id, &props);
        })
    });
    parts.collect()
}

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const VIEW: [Item; 4] = [
    ("find", tr_later!("Search"), "Ctrl+F"),
    ("-", "", ""),
    ("previous", tr_later!("Previous Page"), "Up"),
    ("next", tr_later!("Next Page"), "Down"),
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
            &[val("label", tr_now!(label)), val("shortcut", keys)],
        );
    };
    page.put_with("menu", "main-menu", &[val("window", "settings")], |page| {
        page.put_with(
            "menu-item",
            "title-file",
            &[val("label", trc!("menu", "File"))],
            |page| {
                item(page, ("close", tr_later!("Close"), "Ctrl+W"));
            },
        );
        // What is in it is in `changes.rs`.
        page.put(
            "menu-item",
            "title-edit",
            &byo_kit::bar::title(byo_kit::here!(), trc_later!("menu", "Edit")),
        );
        page.put_with(
            "menu-item",
            "title-view",
            &[val("label", trc!("menu", "View"))],
            |page| {
                VIEW.into_iter().for_each(|i| item(page, i));
            },
        );
        page.put("menu-item", "title-go", &[val("label", trc!("menu", "Go"))]);
    });
}

/// Whether one can go back, and forward again
#[derive(Clone, Copy)]
pub struct Ways {
    pub back: bool,
    pub forward: bool,
}

/// What is in the menu “Go”, as not every computer has all pages. Those with others inside are a menu of all of these.
pub fn menu(all: &[&Info], has: impl Fn(&Info) -> bool, shown: &str, ways: Ways) -> Vec<Part> {
    let draw = |info: &Info, page: &mut Page| {
        let mut props = vec![val("label", info.shown_title()), val("type", "radio")];
        flag_if(&mut props, "checked", info.name == shown);
        page.put("menu-item", &format!("to-{}", info.name), &props);
    };
    let way = |name: &str, label: &str, keys: &str, can: bool| {
        Part::new("menu-item", format!("do-{name}"), |id, page| {
            let mut props = vec![val("label", label), val("shortcut", keys)];
            flag_if(&mut props, "disabled", !can);
            page.put("menu-item", id, &props);
        })
    };
    let line = [val("type", "separator")];
    let mut parts = vec![
        way("back", tr!("Back"), "Ctrl+[", ways.back),
        way("forward", tr!("Forward"), "Ctrl+]", ways.forward),
        Part::new("menu-item", "go-line", |id, page| {
            page.put("menu-item", id, &line);
        }),
    ];
    parts.extend(all.iter().map(|info| {
        let mut inside = all_inside(info.name);
        inside.retain(|i| has(i));
        if inside.is_empty() {
            return Part::new("menu-item", format!("to-{}", info.name), |_, page| {
                draw(info, page);
            });
        }
        Part::new("menu-item", format!("in-{}", info.name), |id, page| {
            let props = [val("label", info.shown_title())];
            page.put_with("menu-item", id, &props, |page| {
                draw(info, page);
                page.put("menu-item", &format!("in-line-{}", info.name), &line);
                inside.iter().for_each(|i| draw(i, page));
            });
        })
    }));
    parts
}
