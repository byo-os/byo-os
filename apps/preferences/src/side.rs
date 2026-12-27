//! The sidebar: all pages, or what was found.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};

use crate::pages::{Found, Info, find};

/// The field to search in. It stays, while what is below it changes.
pub fn draw_field(page: &mut Page) {
    let props = [
        val("class", "w-full shrink-0 p-2"),
        // The arrows lead to what was found.
        val("events", "keydown capture"),
    ];
    page.put_with("view", "find-box", &props, |page| {
        let props = [
            val("placeholder", "Search"),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-full"),
        ];
        page.put("text-field", "find", &props);
    });
}

/// A line that can be pressed. While there is only the sidebar, nothing is shown next to it, so none is marked.
fn entry(id: &str, icon: &str, is_chosen: bool, page: &mut Page, text: impl FnOnce(&mut Page)) {
    let back = if is_chosen {
        "@2xl:skin-side-item-selected"
    } else {
        ""
    };
    let class = format!(
        "w-full shrink-0 flex flex-row items-center gap-2.5 px-2 py-1 min-h-10 @2xl:min-h-8 \
         skin-side-item {back}"
    );
    page.press(id, &class, |page| {
        let props = [
            val("name", icon),
            val("size", "20"),
            val("class", "flex-none"),
        ];
        page.put("icon", &format!("{id}-i"), &props);
        page.view(&format!("{id}-w"), "flex-1 min-w-0 flex flex-col", text);
    });
}

pub fn pages(all: &[&Info], shown: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut group = "";
    for info in all {
        if info.group != group {
            group = info.group;
            parts.push(Part::new("view", format!("group-{group}"), |id, page| {
                page.view(id, "w-full shrink-0 px-2 pt-3 pb-1", |page| {
                    let class = "text-xs font-semibold text-fg-muted";
                    page.text(&format!("{id}-t"), group, class);
                });
            }));
        }
        parts.push(Part::new(
            "view",
            format!("go-{}", info.name),
            |id, page| {
                entry(id, info.icon, info.name == shown, page, |page| {
                    page.text(&format!("{id}-t"), info.title, "text-sm text-fg");
                });
            },
        ));
    }
    parts
}

pub fn found(all: &[Found], current: usize) -> Vec<Part> {
    if all.is_empty() {
        let nothing = Part::new("view", "found-none", |id, page| {
            page.view(id, "w-full shrink-0 px-2 py-1", |page| {
                page.text("found-none-t", "Nothing found", "text-sm text-fg-muted");
            });
        });
        return vec![nothing];
    }
    let parts = all.iter().enumerate().filter_map(|(i, found)| {
        let info = find(found.page)?;
        Some(Part::new("view", format!("found-{i}"), |id, page| {
            // The one that Enter leads to is marked in a narrow window as well.
            let class = if i == current {
                "skin-side-item-selected"
            } else {
                ""
            };
            page.view(
                id,
                &format!("w-full shrink-0 skin-side-item {class}"),
                |page| {
                    entry(&format!("open-{i}"), info.icon, false, page, |page| {
                        page.text(&format!("{id}-t"), found.label, "text-sm text-fg");
                        if found.row.is_some() {
                            page.text(&format!("{id}-p"), info.title, "text-xs text-fg-muted");
                        }
                    });
                },
            );
        }))
    });
    parts.collect()
}

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const VIEW: [Item; 4] = [
    ("find", "Search", "Ctrl+F"),
    ("-", "", ""),
    ("previous", "Previous page", "Up"),
    ("next", "Next page", "Down"),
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
            let mut props = vec![val("label", info.title), val("type", "radio")];
            props.extend((info.name == shown).then(|| flag("checked")));
            page.put("menu-item", id, &props);
        })
    });
    items.collect()
}
