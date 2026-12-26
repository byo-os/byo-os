//! What it looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};

use crate::{Does, Found, Item, Launcher, Object, is, local, text};

/// How much space the dock takes at the bottom of the screen.
pub const HEIGHT: u32 = 84;

const ICON: &str = "w-11 h-11 rounded-lg";

/// Everything that is always there. The dock is in front of windows, and what is above it is
/// for the names of apps.
pub fn frame(page: &mut Page) {
    let class = "absolute left-0 bottom-0 w-full h-[104px] flex-col items-center justify-end \
                 pb-2 pointer-events-none";
    let props = [val("order", "550000"), val("class", class)];
    page.put_with("view", "bar", &props, |page| {
        let class = "flex-row items-end gap-1 p-1.5 rounded-2xl bg-surface/85 dark:bg-surface/95 \
                     contrast-more:bg-surface backdrop-blur-[1px] bubble dark:bubble-200 mirror-200 \
                     film-60 dark:film-40 ripple shadow-lg pointer-events-auto";
        page.put_with("layer", "glass", &[val("class", class)], |page| {
            page.view("dock", "flex-row items-end gap-1", |_| ());
        });
    });
}

fn icon(id: &str, object: Option<&Object>, class: &str, page: &mut Page) {
    let mut props = vec![val("class", class)];
    match object.map(|o| text(o, "icon")).filter(|i| !i.is_empty()) {
        Some(icon) => props.push(val("background-image", icon)),
        None => props[0] = val("class", format!("{class} bg-control")),
    }
    page.put("view", id, &props);
}

pub fn dock(launcher: &mut Launcher, items: &[Item]) -> Vec<Part> {
    let mut parts = vec![Part::new("view", "all", |id, page| {
        let class = "flex-col items-center p-1 gap-1";
        let props = [val("class", class), val("events", "click")];
        page.put_with("view", id, &props, |page| {
            let class = format!(
                "{ICON} bg-control flex-row flex-wrap items-center \
                                 justify-center content-center gap-1 p-2"
            );
            page.view("all-icon", &class, |page| {
                for i in 0..9 {
                    page.view(
                        &format!("all-{i}"),
                        "w-1.5 h-1.5 rounded-full bg-fg-muted",
                        |_| (),
                    );
                }
            });
            page.view("all-dot", "w-1 h-1", |_| ());
        });
    })];
    let mut was_kept = true;
    for item in items {
        if was_kept && !item.is_kept {
            was_kept = false;
            parts.push(Part::new("view", "line", |id, page| {
                page.view(id, "w-px h-10 mx-1 mb-3 bg-line", |_| ());
            }));
        }
        let number = launcher.number(&item.app);
        let app = launcher.app(&item.app).filter(|_| item.is_known);
        let windows = item.windows.iter().filter_map(|w| launcher.tree.get(w));
        let windows: Vec<&Object> = windows.collect();
        let is_active = windows.iter().any(|w| is(w, "active"));
        // Some go on without windows.
        let runs = !windows.is_empty() || app.is_some_and(|a| is(a, "running"));
        let dot = match (runs, is_active) {
            (false, _) => "",
            (_, true) => "bg-accent",
            _ => "bg-fg-muted",
        };
        // Windows may have one if the app isn't known, as those of Wine do.
        let with_icon = |o: &&&Object| !text(o, "icon").is_empty();
        let pictured = app.iter().chain(&windows).find(with_icon).copied();
        let is_hovered = launcher.hovered == Some(number);
        let name = match (app, windows.first()) {
            (Some(app), _) => text(app, "name"),
            (None, Some(window)) if item.app.is_empty() => text(window, "title"),
            _ => &item.app,
        };
        let progress = launcher.progress(app, &item.app);
        let is_starting = app.is_some_and(|a| is(a, "starting"));
        parts.push(Part::new("view", format!("app-{number}"), |id, page| {
            let class = "relative flex-col items-center p-1 gap-1";
            let events = "click, auxclick, pointerdown, pointerenter, pointerleave";
            let props = [val("class", class), val("events", events)];
            page.put_with("view", id, &props, |page| {
                let look = if is_starting {
                    "opacity-40"
                } else {
                    "opacity-100"
                };
                let class = format!("{ICON} transition-opacity duration-500 {look}");
                icon(&format!("{id}-icon"), pictured, &class, page);
                let class = format!("w-1 h-1 rounded-full {dot}");
                page.view(&format!("{id}-dot"), &class, |_| ());
                if let Some(share) = progress {
                    let class = "absolute left-[8px] bottom-[14px] w-[36px] h-[6px] rounded-full \
                                 overflow-hidden bg-surface border border-line shadow";
                    page.view(&format!("{id}-far"), class, |page| {
                        let props = [
                            val("class", "h-full rounded-full bg-accent"),
                            val("width", format!("{:.0}%", share * 100.0)),
                        ];
                        page.put("view", &format!("{id}-done"), &props);
                    });
                }
                let shown = if is_hovered { "flex" } else { "hidden" };
                let class = format!(
                    "{shown} absolute bottom-[62px] left-[-100px] w-[252px] \
                                     flex-row justify-center pointer-events-none"
                );
                page.view(&format!("{id}-tip"), &class, |page| {
                    let class = "px-2.5 py-1 rounded-lg bg-raised border border-line shadow-lg";
                    page.view(&format!("{id}-tip-box"), class, |page| {
                        let class = "text-sm text-fg whitespace-nowrap";
                        page.text(&format!("{id}-name"), &cut(name, 34), class);
                    });
                });
            });
        }));
    }
    parts
}

/// Where all apps are, and one can search.
pub fn screen(count: usize, page: &mut Page) {
    let props = [
        // In front of windows, but not of the dock and other panels
        val("order", "545000"),
        val("class", "absolute left-0 top-0 w-full h-full"),
        val("events", "pointerdown, keydown"),
        // What had the focus has it again afterwards.
        flag("focus-over"),
    ];
    let class = "w-full h-full flex-col items-center pt-16 pb-24 gap-6 bg-backdrop/60 \
                 backdrop-blur-2xl";
    page.put_with("view", "screen", &props, |page| {
        page.put_with("layer", "screen-glass", &[val("class", class)], |page| {
            let props = [val("class", "w-96"), val("events", "pointerdown")];
            page.put_with("view", "box", &props, |page| {
                let props = [val("placeholder", "Search"), val("events", "input")];
                page.put("text-field", "query", &props);
            });
            page.view("results", "hidden", |_| ());
            page.put("grid-view", "grid", &grid_props(count, false));
        });
    });
}

fn grid_props(count: usize, is_hidden: bool) -> Vec<Prop> {
    let class = match is_hidden {
        true => "hidden",
        false => "w-[840px] max-w-full flex-1 min-h-0",
    };
    vec![
        val("count", count.to_string()),
        val("item-width", "136"),
        val("item-height", "128"),
        val("class", class),
    ]
}

/// Show the grid, or what was found.
pub fn choose(has_query: bool, is_empty: bool, count: usize, page: &mut Page) {
    let class = match has_query {
        true if is_empty => "w-[560px] h-16 rounded-2xl",
        true => "w-[560px] flex-col p-2 rounded-2xl bg-raised/80 border border-line/60",
        false => "hidden",
    };
    page.patch("view", "results", &[val("class", class)]);
    page.patch("grid-view", "grid", &grid_props(count, has_query));
}

/// Things to do, with whether they are checked. Those that do nothing are lines.
pub fn menu(
    at: &[Prop],
    seat: Option<&str>,
    all: &[(Option<Does>, String, bool)],
    page: &mut Page,
) {
    let mut props = at.to_vec();
    props.extend(seat.map(|s| val("seat", s)));
    page.put_with("popup", "menu", &props, |page| {
        let mut next = 0;
        for (i, (does, label, is_checked)) in all.iter().enumerate() {
            if does.is_none() {
                let props = [val("type", "separator")];
                page.put("menu-item", &format!("line-{i}"), &props);
                continue;
            }
            let mut props = vec![val("label", label.as_str())];
            flag_if(&mut props, "checked", *is_checked);
            page.put("menu-item", &format!("menu-{next}"), &props);
            next += 1;
        }
    });
}

pub fn grid(launcher: &Launcher) -> Vec<Part> {
    let (first, last) = launcher.range;
    let apps = launcher.apps();
    let shown = apps.iter().enumerate().take(last).skip(first);
    let parts = shown.map(|(i, app)| {
        // By the app, as another one would have a different icon
        let name = format!("cell-{}", local(&app.id));
        Part::new("list-item", name, |id, page| {
            let props = [val("index", i.to_string()), val("class", "px-1")];
            page.put_with("list-item", id, &props, |page| {
                let id = local(&app.id);
                let class = "w-full h-full flex-col items-center justify-center gap-2";
                // The list only cares about the first button.
                let props = [val("class", class), val("events", "pointerdown")];
                page.put_with("view", &format!("pick-{id}"), &props, |page| {
                    let icon_id = format!("cell-{id}-icon");
                    icon(&icon_id, Some(app), "w-16 h-16 shrink-0", page);
                    let class = "text-sm text-fg text-center whitespace-nowrap";
                    let name = cut(text(app, "name"), 17);
                    page.text(&format!("cell-{id}-name"), &name, class);
                });
            });
        })
    });
    parts.collect()
}

pub fn results(launcher: &Launcher, found: &[Found]) -> Vec<Part> {
    let parts = found.iter().enumerate().map(|(i, found)| {
        let (Found::App(id) | Found::Window(id)) = found;
        let object = launcher.tree.get(id);
        let get = |name| object.map(|o| text(o, name)).unwrap_or_default();
        let (app, name, more) = match found {
            Found::App(_) => {
                let more = [get("comment"), get("generic-name")];
                let more = more.into_iter().find(|t| !t.is_empty());
                (object, get("name"), more.unwrap_or_default().to_owned())
            }
            Found::Window(_) => {
                let app = object.and_then(|w| launcher.app_of(w));
                let of = app.map_or("", |a| text(a, "name"));
                (app, get("title"), format!("Open window  {of}"))
            }
        };
        Part::new("view", format!("result-{i}"), |id, page| {
            let look = if i == launcher.current {
                "bg-selected"
            } else {
                ""
            };
            let class = format!(
                "w-full flex-row items-center gap-3 px-3 py-2 rounded-concentric-item {look}"
            );
            let props = [
                val("class", class),
                val("events", "click, pointerdown"),
                val("cursor", "pointer"),
            ];
            page.put_with("view", id, &props, |page| {
                icon(&format!("{id}-icon"), app, "w-10 h-10 shrink-0", page);
                let class = "flex-col flex-1 min-w-0 overflow-clip";
                page.view(&format!("{id}-texts"), class, |page| {
                    let class = "text-base text-fg whitespace-nowrap";
                    page.text(&format!("{id}-name"), &cut(name, 50), class);
                    let class = "text-xs text-fg-muted whitespace-nowrap";
                    page.text(&format!("{id}-more"), &cut(&more, 70), class);
                });
            });
        })
    });
    parts.collect()
}
