//! What it looks like.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut};
use byo_kit::tr;

use crate::{Commands, Entry, ROWS};

pub fn frame(page: &mut Page) {
    let props = [
        // In front of panels, but not of menus and input methods
        val("order", "800000"),
        // From top to bottom, it is at the left, with one row next to the other.
        val(
            "class",
            "flow-auto absolute inset-0 flex-col items-center pt-24",
        ),
        val("events", "pointerdown, keydown"),
        // What had the focus has it again afterwards.
        flag("focus-over"),
    ];
    page.put_with("view", "screen", &props, |page| {
        let class = "w-[600px] max-w-[94%] flex-col p-menu gap-1 rounded-2xl bg-raised/90 \
                     dark:bg-raised/97 contrast-more:bg-raised backdrop-blur-[8px] bubble \
                     dark:bubble-200 mirror-150 dark:mirror-200 film-60 dark:film-40 ripple shadow-xl";
        let props = [val("class", class), val("events", "pointerdown, scroll")];
        page.put_with("layer", "box", &props, |page| {
            let props = [
                val("placeholder", tr!("Search commands")),
                val("purpose", "search"),
                val("spelling", "off"),
                val("events", "input"),
                val("class", "w-full"),
            ];
            page.put("text-field", "query", &props);
            page.view("rows", "w-full flex-col", |_| ());
        });
    });
}

pub fn rows(commands: &Commands, found: &[Entry]) -> Vec<Part> {
    if found.is_empty() {
        return vec![Part::new("view", "none", |id, page| {
            page.view(id, "px-item py-2", |page| {
                page.text("none-text", tr!("No results"), "text-sm text-fg-faint");
            });
        })];
    }
    let shown = found.iter().enumerate().skip(commands.first).take(ROWS);
    let parts = shown.map(|(i, entry)| {
        Part::new("view", format!("row{i}"), |id, page| {
            let back = match i == commands.current {
                true => "bg-highlight bubble dark:bubble-250 film-80",
                false => "",
            };
            let class = format!(
                "w-full h-8 flex-row items-center gap-2 px-item rounded-concentric-item shrink-0 {back}"
            );
            let props = [val("class", class), val("events", "click")];
            page.put_with("view", id, &props, |page| {
                let part = |name: &str| format!("{id}-{name}");
                if !entry.icon.is_empty() {
                    // An image, or the names of an icon
                    match entry.icon.starts_with('$') {
                        true => page.put(
                            "view",
                            &part("i"),
                            &[
                                val("class", "w-4 h-4 shrink-0"),
                                val("background-image", entry.icon.as_str()),
                            ],
                        ),
                        false => page.put(
                            "icon",
                            &part("i"),
                            &[val("name", entry.icon.as_str()), val("size", "16")],
                        ),
                    }
                }
                let label = match entry.is_checked {
                    true => format!("✓ {}", entry.label),
                    false => entry.label.clone(),
                };
                let class = "text-sm text-fg whitespace-nowrap shrink-0";
                page.text(&part("l"), &cut(&label, 48), class);
                let class = "text-xs text-fg-muted whitespace-nowrap";
                page.view(&part("w"), "flex-1 min-w-0 overflow-clip", |page| {
                    page.text(&part("p"), &cut(&entry.path, 44), class);
                });
                let keys = commands.keys.show(&entry.shortcut);
                page.text(&part("k"), &keys, "text-sm text-fg-muted whitespace-nowrap");
            });
        })
    });
    parts.collect()
}
