//! What it looks like.

use byo::Prop;
use byo_kit::lists;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::{tr, tr_later, tr_now, trc};

use crate::place::{Cover, Side, Slot, Tiles};
use crate::reorder::Thing;
use crate::start::{Style, draw as start};
use crate::{Does, Found, Item, Launcher, Object, continuing, is, local, text};

const ICON: &str = "w-11 h-11 rounded-lg";

/// What the dock is in. It is as large as the screen, so its size is also that.
fn bar_class(side: Side, tiles: &Tiles) -> String {
    let margin = tiles.margin;
    let at = match side {
        Side::Bottom | Side::Top => format!("items-center justify-end pb-[{margin}px]"),
        Side::Left => format!("items-start justify-center pl-[{margin}px]"),
        Side::Right => format!("items-end justify-center pr-[{margin}px]"),
    };
    format!("absolute left-0 top-0 w-full h-full flex-col {at} pointer-events-none")
}

/// The space between things is a part of their slots, so there is some of it at both ends, too.
fn dock_class(side: Side, tiles: &Tiles) -> String {
    let (half, beside) = (tiles.gap / 2.0, tiles.beside());
    match side.is_level() {
        true => format!("dir-auto flex-row items-end -mx-[{half}px] px-[{beside}px]"),
        false => format!("dir-auto flex-col items-center -my-[{half}px] px-[{beside}px]"),
    }
}

/// How long the dock takes to get larger or smaller, in milliseconds
pub const GROWS: u32 = 300;

/// How something is in the dock
#[derive(Debug, Clone, Copy)]
pub struct How {
    side: Side,
    tiles: Tiles,
    /// The dock has just got somewhere else.
    is_resting: bool,
    /// How far something is from its place, while someone drags something
    shift: Option<f64>,
}

impl How {
    fn shifted(self, shift: Option<f64>) -> Self {
        Self { shift, ..self }
    }

    /// What an icon is in the middle of
    fn item(&self) -> String {
        let (width, height) = self.tiles.size;
        format!(
            "relative shrink-0 flex-col items-center justify-center w-[{width}px] h-[{height}px] \
             skin-dock-item"
        )
    }

    /// In the space below the icon, which doesn't move for it. The theme can make it wider, so it says nothing about
    /// the sides: it is in the middle.
    fn dot(&self) -> &'static str {
        match self.tiles.is_square {
            true => "absolute bottom-[4px] w-1 h-1",
            false => "absolute bottom-[1px] w-1 h-1",
        }
    }
}

/// A place in the dock, with the space around it. It opens and closes bit by bit, unless the dock is
/// resting: then it is somewhere else, and is there at once.
fn slot(id: &str, slot: Slot, how: How, f: impl FnOnce(&str, &mut Page)) -> Part {
    let side = how.side;
    Part::new("view", format!("slot-{id}"), |slot_id, page| {
        let length = slot.length(side, &how.tiles) + how.tiles.gap;
        let (width, height) = how.tiles.size;
        let (class, away) = match side.is_level() {
            true => (format!("w-[{length}px] h-[{height}px]"), "w-0"),
            false => (format!("w-[{width}px] h-[{length}px]"), "h-0"),
        };
        let class = format!("shrink-0 items-center justify-center {class}");
        let away = format!("{away} opacity-0 scale-50");
        let mut props = vec![val("class", class), val("exit", &*away)];
        if !how.is_resting {
            let moves = ["width", "height", "opacity", "scale"];
            let moves = moves.map(|name| format!("{name} {GROWS}ms ease-out"));
            let mut moves = moves.join(", ");
            if let Some(shift) = how.shift {
                let axis = if side.is_level() { "start" } else { "y" };
                props.push(val(&format!("translate-{axis}"), format!("{shift}")));
                moves += &format!(", translate-{axis} 150ms ease-out");
            }
            props.extend([val("enter", &*away), val("transition", moves)]);
        }
        page.put_with("view", slot_id, &props, |page| f(id, page));
    })
}

fn glass_class(side: Side, is_bare: bool) -> String {
    // As large as it is with a background, so that nothing moves
    let look = if is_bare { "p-1.5" } else { "skin-dock" };
    let way = if side.is_level() { "row" } else { "col" };
    format!("flex-{way} pointer-events-auto {look}")
}

/// Everything that is always there. The dock is in front of windows, and what is above it is
/// for the names of apps.
pub fn frame(page: &mut Page) {
    let side = Side::default();
    let props = [
        val("order", "550000"),
        val("class", bar_class(side, &Tiles::default())),
        val("events", "resize"),
    ];
    page.put_with("view", "bar", &props, |page| {
        let events = "dragover, pointerdown, pointerenter, pointerleave, resize";
        let glass = [
            val("class", glass_class(side, false)),
            val("events", events),
        ];
        page.put_with("layer", "glass", &glass, |page| {
            page.view("dock", &dock_class(side, &Tiles::default()), |_| ());
        });
    });
}

/// Put the dock at another side, or out of the way.
pub fn bar(side: Side, is_bare: bool, tiles: &Tiles, moved: &[Prop], page: &mut Page) {
    let mut props = vec![val("class", bar_class(side, tiles))];
    props.extend(moved.iter().cloned());
    page.patch("view", "bar", &props);
    page.patch(
        "layer",
        "glass",
        &[val("class", glass_class(side, is_bare))],
    );
    page.patch("view", "dock", &[val("class", dock_class(side, tiles))]);
}

/// What brings the dock back if the pointer goes there. It begins outside of the screen: the pointer can be
/// at exactly 0, and a view doesn't get what is right on its own edge.
pub fn edge(id: &str, side: Side, screen: Option<Prop>, page: &mut Page) {
    let at = match side {
        Side::Bottom => "left-0 bottom-[-2px] w-full h-[5px]",
        Side::Left => "left-[-2px] top-0 w-[5px] h-full",
        Side::Right => "right-[-2px] top-0 w-[5px] h-full",
        Side::Top => "left-0 top-[-2px] w-full h-[5px]",
    };
    let mut props = vec![
        val("order", "700000"),
        val("class", format!("absolute {at}")),
        val("events", "pointerenter, pointerleave, pointerdown"),
    ];
    props.extend(screen);
    page.put("view", id, &props);
}

/// The window daemon draws a minimized window in the dock, and this is what is over it, with the
/// icon of its app in a corner.
pub fn cover(number: usize, cover: &Cover, moved: &[Prop]) -> Part {
    let [x, y, width, height] = cover.area;
    let icon = Some(&*cover.icon);
    Part::new("view", format!("cover-{number}"), |id, page| {
        let mut props = vec![
            val("class", "absolute"),
            val("left", format!("{x}")),
            val("top", format!("{y}")),
            val("width", format!("{width}")),
            val("height", format!("{height}")),
            val("events", "click, pointerdown, pointerenter, pointerleave"),
            val("enter", "opacity-0"),
        ];
        props.extend(moved.iter().cloned());
        page.put_with("view", id, &props, |page| {
            if let Some(icon) = icon.filter(|icon| !icon.is_empty()) {
                let class = "absolute end-[-4px] bottom-[-4px] pointer-events-none";
                page.any_icon(&format!("{id}-icon"), icon, 20.0, class);
            }
        });
    })
}

/// Between two parts of the dock
///
/// If there is nothing behind the icons, a line would hang in the air, so there is only its space.
fn line(id: &str, how: How, is_bare: bool) -> Part {
    let class = match how.side.is_level() {
        _ if is_bare || !how.tiles.has_lines() => "",
        true => "w-px h-10 mx-1 shrink-0 skin-separator",
        false => "h-px w-10 my-1 shrink-0 skin-separator",
    };
    slot(id, Slot::Line, how, |id, page| page.view(id, class, |_| ()))
}

pub fn icon(id: &str, object: Option<&Object>, class: &str, page: &mut Page) {
    if let Some(icon) = object.map(|o| text(o, "icon")).filter(|i| !i.is_empty()) {
        return page.any_icon(id, icon, width(class), class);
    }
    // Something that isn't installed, such as a program that someone is working on
    page.view(id, class, |page| {
        let size = val("size", width(class).to_string());
        let name = val("name", "fd:application-x-executable sf:app.dashed");
        page.put("icon", &format!("{id}-any"), &[name, size]);
    });
}

/// What the `badge` of an app shows: a number, or nothing in it if the app only says that there is something
pub fn badge_of(app: Option<&Object>) -> Option<String> {
    let app = app.filter(|a| is(a, "badge"))?;
    match text(app, "badge").parse::<u64>() {
        Ok(0) => None,
        Ok(count @ 1..=99) => Some(count.to_string()),
        Ok(_) => Some("99+".to_owned()),
        Err(_) => Some(String::new()),
    }
}

/// `place` are classes for where it is.
pub fn badge(id: &str, app: Option<&Object>, place: &str, page: &mut Page) {
    let Some(count) = badge_of(app) else {
        return;
    };
    let look = "rounded-full rounded-always bg-accent pointer-events-none shadow-sm";
    if count.is_empty() {
        return page.view(id, &format!("{place} w-[10px] h-[10px] {look}"), |_| ());
    }
    let class = format!("{place} min-w-[16px] h-[16px] px-1 items-center justify-center {look}");
    page.view(id, &class, |page| {
        let class = "text-[10px] font-semibold text-on-accent whitespace-nowrap";
        page.text(&format!("{id}-text"), &count, class);
    });
}

/// How wide something with these classes is, in pixels
fn width(class: &str) -> f64 {
    let sizes = class
        .split_whitespace()
        .filter_map(|c| c.strip_prefix("w-"));
    let mut sizes = sizes.filter_map(|size| match size.strip_prefix('[') {
        Some(size) => size.strip_suffix("px]")?.parse().ok(),
        None => size.parse::<f64>().ok().map(|s| s * 4.0),
    });
    sizes.next().unwrap_or(16.0)
}

#[test]
fn how_wide_icons_are() {
    assert_eq!(width("shrink-0 w-12 h-12"), 48.0);
    assert_eq!(width("w-[18px] h-[18px]"), 18.0);
    assert_eq!(width("grow"), 16.0);
}

/// The icon of the button with all apps: that of the theme, or else a tile with small ones on it
///
/// The tile is as large as icons are without the space around them. All numbers are whole pixels.
fn all_icon(page: &mut Page) {
    const COLORS: [&str; 9] = [
        "red-400",
        "orange-400",
        "amber-400",
        "green-400",
        "teal-400",
        "sky-400",
        "blue-500",
        "violet-500",
        "pink-400",
    ];
    let props = [val("name", "fd:org.byo.Launcher"), val("size", "44")];
    page.put_with("icon", "all-icon", &props, |page| {
        page.view("all-space", "relative w-11 h-11 shrink-0", |page| {
            let class = "absolute left-[3px] top-[3px] w-[38px] h-[38px] rounded-[9px] rounded-always \
                         bg-zinc-100 bg-linear-to-b from-white to-zinc-200 dark:bg-zinc-700 \
                         dark:from-zinc-600 dark:to-zinc-800 relief-1";
            page.view("all-tile", class, |page| {
                for (i, color) in COLORS.iter().enumerate() {
                    let [left, top] = [i % 3, i / 3].map(|n| 5 + 10 * n);
                    let class = format!(
                        "absolute left-[{left}px] top-[{top}px] w-[8px] h-[8px] rounded-[2px] \
                         rounded-always bg-{color}"
                    );
                    page.view(&format!("all-{i}"), &class, |_| ());
                }
            });
        });
    });
}

pub fn dock(launcher: &mut Launcher, items: &[Item], minis: &[(usize, String)]) -> Vec<Part> {
    let side = launcher.place.side;
    let how = How {
        side,
        tiles: launcher.place.tiles,
        is_resting: launcher.place.is_resting(),
        shift: None,
    };
    let moves = launcher.moves(items, launcher.stacks.len());
    let shift = |row: &Option<Vec<f64>>, at: usize| row.as_ref().and_then(|r| r.get(at)).copied();
    // The name of something would be in the way of what follows the pointer.
    let is_carrying = launcher.is_carrying();
    let kept = items.iter().filter(|i| i.is_kept).count();
    let is_bare = launcher.place.is_bare;
    let mut parts = vec![slot("all", Slot::Other, how, |id, page| {
        let events = "click, pointerenter, pointerleave";
        let props = [val("class", how.item()), val("events", events)];
        page.put_with("view", id, &props, |page| {
            all_icon(page);
            let has_tip = launcher.is_all_hovered && !launcher.is_open && !is_carrying;
            tip(id, tr!("All Apps"), has_tip, how, page);
        });
    })];
    let mut was_kept = true;
    for (i, item) in items.iter().enumerate() {
        if was_kept && !item.is_kept {
            was_kept = false;
            parts.push(line("line", how.shifted(shift(&moves.apps, kept)), is_bare));
        }
        let number = launcher.number(&item.app);
        let app = launcher.app(&item.app).filter(|_| item.is_known);
        let windows = item.windows.iter().filter_map(|w| launcher.tree.get(w));
        let windows: Vec<&Object> = windows.collect();
        let is_active = windows.iter().any(|w| is(w, "active"));
        // Some go on without windows.
        let runs = |a: &Object| is(a, "running") && !launcher.is_elsewhere(a);
        let runs = !windows.is_empty() || app.is_some_and(runs);
        let dot = match (runs, is_active) {
            (false, _) => "",
            (_, true) => "bg-accent",
            // Nobody knows how bright the wallpaper is there.
            _ if is_bare => "bg-white",
            _ => "bg-fg-muted",
        };
        let edge = match (is_bare && runs, is_active) {
            (false, _) => None,
            (_, true) => Some("0 0 0 1px rgba(255,255,255,0.9), 0 1px 3px rgba(0,0,0,0.6)"),
            _ => Some("0 0 0 1px rgba(0,0,0,0.4), 0 1px 3px rgba(0,0,0,0.6)"),
        };
        // Windows may have one if the app isn't known, as those of Wine do.
        let with_icon = |o: &&&Object| !text(o, "icon").is_empty();
        let pictured = app.iter().chain(&windows).find(with_icon).copied();
        let is_hovered = launcher.hovered == Some(number) && !is_carrying;
        // There, its windows are named.
        let is_hovered = is_hovered && launcher.preview.open.is_none();
        let name = match (app, windows.first()) {
            (Some(app), _) => text(app, "name"),
            (None, Some(window)) if item.app.is_empty() => text(window, "title"),
            _ => &item.app,
        };
        let progress = launcher.progress(app, &item.app);
        let is_starting = app.is_some_and(|a| is(a, "starting"));
        let id = format!("app-{number}");
        let how = how.shifted(shift(&moves.apps, i + usize::from(i >= kept)));
        let faint = faint_if(moves.held.as_deref() == Some(&*id));
        parts.push(slot(&id, Slot::App(number), how, |id, page| {
            let class = format!("{}{faint}", how.item());
            let events = "click, auxclick, pointerdown, pointerenter, pointerleave, dragover";
            let props = [val("class", class), val("events", events)];
            page.put_with("view", id, &props, |page| {
                let look = if is_starting {
                    "opacity-40"
                } else {
                    "opacity-100"
                };
                let class = format!("{ICON} transition-opacity duration-500 {look}");
                icon(&format!("{id}-icon"), pictured, &class, page);
                let skin = match (runs && !is_bare, is_active) {
                    (false, _) => "",
                    (_, true) => "skin-dock-dot skin-dock-dot-active",
                    _ => "skin-dock-dot",
                };
                let class = format!("{} rounded-full rounded-always {dot} {skin}", how.dot());
                let mut props = vec![val("class", class)];
                props.extend(edge.map(|e| val("box-shadow", e)));
                page.put("view", &format!("{id}-dot"), &props);
                if let Some(share) = progress {
                    // Over the lower end of the icon
                    let (left, up) = ((how.tiles.size.0 - 36.0) / 2.0, how.tiles.above() + 2.0);
                    let class = format!(
                        "absolute left-[{left}px] bottom-[{up}px] w-[36px] h-[6px] rounded-full \
                         overflow-hidden bg-surface border border-line shadow"
                    );
                    page.view(&format!("{id}-far"), &class, |page| {
                        let props = [
                            val("class", "h-full rounded-full bg-accent"),
                            val("width", format!("{:.0}%", share * 100.0)),
                        ];
                        page.put("view", &format!("{id}-done"), &props);
                    });
                }
                let place = format!("absolute top-[{}px] end-0.5", how.tiles.above() - 2.0);
                badge(&format!("{id}-badge"), app, &place, page);
                tip(id, name, is_hovered, how, page);
            });
        }));
    }
    if let Some(name) = launcher.continuing_name() {
        parts.push(line("continuing-line", how, is_bare));
        parts.push(slot(continuing::VIEW, Slot::Other, how, |id, page| {
            let events = "click, pointerenter, pointerleave";
            let props = [val("class", how.item()), val("events", events)];
            page.put_with("view", id, &props, |page| {
                launcher.draw_continuing(id, 44.0, "rounded-lg", page);
                let has_tip = launcher.is_continuing_hovered && !is_carrying;
                tip(id, &name, has_tip, how, page);
            });
        }));
    }
    if !launcher.stacks.is_empty() || !minis.is_empty() {
        parts.push(line("stack-line", how, is_bare));
        for (number, window) in minis {
            let title = launcher.tree.get(window).map_or("", |w| text(w, "title"));
            let is_hovered = launcher.hovered_mini == Some(*number);
            let id = format!("mini-{number}");
            parts.push(slot(&id, Slot::Mini(*number), how, |id, page| {
                // Only the space for it
                let (width, height) = how.tiles.size;
                let width = match side.is_level() {
                    true => Slot::Mini(*number).length(side, &how.tiles),
                    false => width,
                };
                let look = if how.tiles.is_square {
                    "skin-dock-item"
                } else {
                    ""
                };
                let class = format!("relative shrink-0 w-[{width}px] h-[{height}px] {look}");
                page.view(id, &class, |page| {
                    tip(id, title, is_hovered, how, page);
                });
            }));
        }
        for (i, path) in launcher.stacks.iter().enumerate() {
            let is_hovered = launcher.hovered_stack == Some(i);
            let is_open = launcher.stack == Some(i);
            let has_tip = is_hovered && !is_open && !is_carrying;
            let is_held = moves.held.as_deref() == Some(&*format!("stack-{i}"));
            let how = how.shifted(shift(&moves.folders, i));
            parts.push(stack(i, path, has_tip, is_held, how));
        }
    }
    parts
}

/// What everything that opens above the dock looks like
pub const PANEL: &str = "overflow-clip skin-launcher";

/// How something that opens from the dock, which takes `space`, comes out of its place there, and goes back into it.
/// `at` is where that is along the dock, `middle` where the middle of the panel is, and `far` how far away
/// that is from the edge of the screen.
fn emerging(side: Side, space: f64, at: f64, middle: f64, far: f64) -> [Prop; 3] {
    let along = (at - middle).round();
    // To the middle of the icons
    let across = (far - space / 2.0).round();
    let (x, y) = match side {
        Side::Bottom => (along, across),
        Side::Left => (0.0 - across, along),
        Side::Right => (across, along),
        Side::Top => (along, 0.0 - across),
    };
    // Along the dock, all is measured from where that begins.
    let sideways = match side.is_level() {
        true => "translate-start",
        false => "translate-x",
    };
    let away = format!("{sideways}-[{x}px] translate-y-[{y}px] scale-[0.1] opacity-0");
    let moves = [sideways, "translate-y", "scale", "opacity"];
    let moves = moves.map(|name| format!("{name} 200ms ease-out"));
    [
        val("enter", &*away),
        val("exit", &*away),
        val("transition", moves.join(", ")),
    ]
}

/// The kinds of apps: a name, an icon, and the categories that they have in their files
pub const KINDS: [(&str, &str, &[&str]); 9] = [
    (tr_later!("All Apps"), "sf:square.grid.2x2.fill", &[]),
    (tr_later!("Internet"), "sf:globe", &["Network"]),
    // Translators: A category of apps, such as for documents and spreadsheets
    (tr_later!("Office"), "sf:doc.text.fill", &["Office"]),
    (
        tr_later!("apps", "Graphics"),
        "sf:paintbrush.fill",
        &["Graphics"],
    ),
    (
        tr_later!("Audio and Video"),
        "sf:music.note",
        &["AudioVideo", "Audio", "Video"],
    ),
    // Translators: Apps for software development
    (tr_later!("Development"), "sf:hammer.fill", &["Development"]),
    (tr_later!("Games"), "sf:gamecontroller.fill", &["Game"]),
    (
        tr_later!("Education"),
        "sf:book.fill",
        &["Education", "Science"],
    ),
    (
        // Translators: A group of apps, such as a calculator and a terminal
        tr_later!("Utilities"),
        "sf:gearshape.fill",
        &["Utility", "System", "Settings"],
    ),
];

/// The menu with all apps, where one can search. `at` is where its button is in the dock.
pub fn screen(launcher: &Launcher, at: f64, page: &mut Page) {
    if launcher.start.style == Style::FullScreen {
        return start::full_screen(launcher, start::around(launcher), page);
    }
    let size = start::size(launcher).0;
    let side = launcher.place.side;
    let space = launcher.place.space();
    // As the classes below have it
    let gap = if launcher.place.is_flush { 0.0 } else { 6.0 };
    let start = space + gap;
    let (middle, long) = match side.is_level() {
        true => (
            launcher.width / 2.0,
            size.1.min(launcher.height - start - 40.0),
        ),
        false => (
            launcher.height / 2.0,
            size.0.min(launcher.width - start - 8.0),
        ),
    };
    // That of a taskbar is in the corner where its button is.
    let is_corner = !launcher.place.is_dock();
    let top = launcher.place.below + gap;
    let middle = match side.is_level() {
        _ if !is_corner => middle,
        true => gap + size.0.min(launcher.width - 14.0) / 2.0,
        false => top + size.1.min(launcher.height - top - 40.0) / 2.0,
    };
    let place = match side {
        Side::Bottom if is_corner => {
            format!("dir-auto items-start justify-end ps-[{gap}px] pe-2 pt-10 pb-[{start}px]")
        }
        Side::Top => {
            format!("dir-auto items-start justify-start ps-[{gap}px] pe-2 pb-10 pt-[{start}px]")
        }
        Side::Left if is_corner => {
            format!("items-start justify-start pt-[{top}px] pb-10 pl-[{start}px] pr-2")
        }
        Side::Right if is_corner => {
            format!("items-end justify-start pt-[{top}px] pb-10 pr-[{start}px] pl-2")
        }
        Side::Bottom => format!("dir-auto items-center justify-end px-2 pt-10 pb-[{start}px]"),
        Side::Left => format!("items-start justify-center py-10 pl-[{start}px] pr-2"),
        Side::Right => format!("items-end justify-center py-10 pr-[{start}px] pl-2"),
    };
    let far = start + long.max(0.0) / 2.0;
    let emerging = emerging(side, space, at, middle, far);
    let mut props = start::around(launcher);
    props.push(val(
        "class",
        format!("absolute left-0 top-0 w-full h-full flex-col {place}"),
    ));
    page.put_with("view", "screen", &props, |page| {
        let class = start::panel_class(launcher);
        let mut menu = vec![val("class", class), val("events", "pointerdown")];
        menu.extend(emerging);
        page.put_with("view", "start", &menu, |page| start::inside(launcher, page));
    });
}

/// Kinds of apps, and folders
///
/// `chosen` is the one that the keyboard has got to. With two columns, there are only folders and the settings.
pub fn side(launcher: &Launcher, chosen: Option<&str>) -> Vec<Part> {
    let is_menu = launcher.start.style == Style::Menu;
    let has_query = !launcher.query.trim().is_empty();
    let look = |id: &str, is_shown: bool| Row {
        // What the keyboard has got to is the only one that is marked.
        is_chosen: chosen.map_or(is_shown && !has_query, |chosen| chosen == id),
        has_more: false,
        longest: 18,
    };
    let named = |id: String, name: &str, icon: &str, look: Row| {
        Part::new("view", id, |id, page| {
            let icon = |page: &mut Page| {
                let props = [val("name", icon), val("size", "20")];
                page.put("icon", &format!("{id}-icon"), &props);
            };
            row_in(id, name, look, BAND, icon, page);
        })
    };
    let mut parts = Vec::new();
    if is_menu {
        let look = look("kind-pinned", !launcher.start.is_all);
        parts.push(named(
            "kind-pinned".into(),
            trc!("apps", "Pinned"),
            "sf:pin.fill fd:view-pin",
            look,
        ));
    }
    for (i, (name, icon, _)) in KINDS.iter().enumerate() {
        if is_menu && i == 1 && has_kinds(launcher) {
            parts.push(Part::new("view", "side-kinds", |id, page| {
                let class = "hidden vertical-ui:flex w-full h-px shrink-0 bg-line-faint";
                page.view(id, class, |_| ());
            }));
        }
        if !is_menu || i > 0 && launcher.of_kind(i).is_empty() {
            continue;
        }
        let id = format!("kind-{i}");
        let look = look(&id, launcher.start.is_all && launcher.kind == i);
        parts.push(named(id, tr_now!(name), icon, look));
    }
    if is_menu && !launcher.places.is_empty() {
        parts.push(side_line());
    }
    for (i, path) in launcher.places.iter().enumerate() {
        let name = file_name(path);
        let id = format!("place-{i}");
        let look = look(&id, false);
        parts.push(Part::new("view", id, |id, page| {
            let icon = |page: &mut Page| {
                let props = [val("path", path.to_string_lossy()), val("size", "20")];
                page.put("file-icon", &format!("{id}-icon"), &props);
            };
            row_in(id, &name, look, BAND, icon, page);
        }));
    }
    if !is_menu && launcher.system().is_some() {
        parts.push(side_line());
        let look = look("foot-settings", false);
        let icon = "sf:gearshape.fill";
        parts.push(named("foot-settings".into(), tr!("Settings"), icon, look));
    }
    parts
}

/// Whether there is more than all apps to choose from
pub fn has_kinds(launcher: &Launcher) -> bool {
    (1..KINDS.len()).any(|i| !launcher.of_kind(i).is_empty())
}

fn side_line() -> Part {
    Part::new("view", "side-line", |id, page| {
        page.view(
            id,
            "w-full h-px horizontal-ui:my-1.5 shrink-0 bg-line-faint",
            |_| (),
        );
    })
}

pub fn file_name(path: &std::path::Path) -> String {
    if path == byo_kit::folders::home() {
        // Translators: The folder with all files of a person
        return tr!("Home").into();
    }
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// How a row is drawn in the menu with all apps
#[derive(Debug, Clone, Copy)]
pub struct Row {
    pub is_chosen: bool,
    /// Something opens next to it, or instead of what is there.
    pub has_more: bool,
    /// How many characters there is space for
    pub longest: usize,
}

/// The rows at the side if lines go from top to bottom: in bands that are below each other, as in a `source-list`
pub const BANDS: &str =
    "vertical-ui:flex-row vertical-ui:flex-wrap vertical-ui:content-start vertical-ui:gap-y-2";
/// How wide a row is there, with the space next to it
pub const IN_BAND: f64 = 34.0;
const BAND: &str = "flow-auto vertical-ui:w-8 vertical-ui:h-auto vertical-ui:max-h-44";

pub fn row(id: &str, name: &str, how: Row, icon: impl FnOnce(&mut Page), page: &mut Page) {
    row_in(id, name, how, "", icon, page);
}

fn row_in(
    id: &str,
    name: &str,
    how: Row,
    band: &str,
    icon: impl FnOnce(&mut Page),
    page: &mut Page,
) {
    let look = if how.is_chosen {
        "skin-launcher-item-selected"
    } else {
        "hover:bg-hover"
    };
    let class = format!(
        "w-full shrink-0 flex-row items-center gap-2 px-2 skin-launcher-item {look} {band}"
    );
    let props = [val("class", class), val("events", "click")];
    page.put_with("view", id, &props, |page| {
        icon(page);
        let class = "text-sm text-fg whitespace-nowrap";
        page.text(&format!("{id}-name"), &cut(name, how.longest), class);
        if how.has_more {
            page.view(&format!("{id}-space"), "flex-1", |_| ());
            start::more(id, page);
        }
    });
}

pub fn grid_props(count: usize, is_hidden: bool) -> Vec<Prop> {
    let class = match is_hidden {
        true => "hidden",
        false => "w-full flex-1 min-h-0",
    };
    vec![
        val("count", count.to_string()),
        val("item-width", "100"),
        val("item-height", "104"),
        val("class", class),
    ]
}

/// The apps that are used the most
pub fn often(launcher: &Launcher) -> Vec<Part> {
    let apps = launcher.often().into_iter();
    let parts = apps.map(|app| {
        let name = format!("often-{}", local(&app.id));
        Part::new("view", name, |id, page| {
            let props = [
                val("class", "w-[104px] h-24 rounded-xl hover:bg-hover"),
                val("events", "click, pointerdown"),
            ];
            page.put_with("view", id, &props, |page| cell(id, app, page));
        })
    });
    parts.collect()
}

/// An icon with the name below it
pub fn cell(id: &str, app: &Object, page: &mut Page) {
    let class = "w-full h-full flex-col items-center justify-center gap-1.5 pointer-events-none";
    page.view(&format!("{id}-in"), class, |page| {
        icon(&format!("{id}-icon"), Some(app), "w-12 h-12 shrink-0", page);
        let class = "text-xs text-fg text-center whitespace-nowrap";
        page.text(&format!("{id}-name"), &cut(text(app, "name"), 15), class);
    });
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
    let apps = launcher.shown_apps();
    let shown = apps.iter().enumerate().take(last).skip(first);
    let parts = shown.map(|(i, app)| {
        // By the app, as another one would have a different icon
        let name = format!("cell-{}", local(&app.id));
        Part::new("list-item", name, |id, page| {
            let props = [val("index", i.to_string()), val("class", "px-1")];
            page.put_with("list-item", id, &props, |page| {
                let events = "click, pointerdown";
                let props = [val("class", "w-full h-full"), val("events", events)];
                let pick = format!("pick-{}", local(&app.id));
                page.put_with("view", &pick, &props, |page| cell(id, app, page));
            });
        })
    });
    parts.collect()
}

/// Where something was that follows the pointer now
pub fn faint_if(is_held: bool) -> &'static str {
    if is_held { " opacity-30" } else { "" }
}

/// What follows the pointer when someone drags something in the dock
pub fn carried(launcher: &Launcher, thing: &Thing, page: &mut Page) {
    let app = match thing {
        Thing::Folder(path) => return folder_icon("carried-icon", path, 44, page),
        Thing::Task(view) => return launcher.carried_task(view, page),
        Thing::App(name) => name,
    };
    let known = launcher.app(app).filter(|a| !text(a, "icon").is_empty());
    let windows = launcher.tree.objects_of_type("window-info").into_iter();
    let mut windows = windows.filter(|w| text(w, "app-id") == app);
    let pictured = known.or_else(|| windows.find(|w| !text(w, "icon").is_empty()));
    icon("carried-icon", pictured, ICON, page);
}

pub fn folder_icon(id: &str, path: &std::path::Path, size: u32, page: &mut Page) {
    let size = size.to_string();
    match is_trash(path) {
        true => {
            let props = [
                val("name", "fd:user-trash sf:trash.fill"),
                val("size", size),
            ];
            page.put("icon", id, &props);
        }
        false => {
            let props = [val("path", path.to_string_lossy()), val("size", size)];
            page.put("file-icon", id, &props);
        }
    }
}

/// A folder in the dock
fn stack(number: usize, path: &std::path::Path, has_tip: bool, is_held: bool, how: How) -> Part {
    let name = match is_trash(path) {
        true => tr!("Trash").to_owned(),
        false => file_name(path),
    };
    let faint = faint_if(is_held);
    slot(&format!("stack-{number}"), Slot::Other, how, |id, page| {
        let class = format!("{}{faint}", how.item());
        let events = "click, pointerdown, pointerenter, pointerleave, dragover";
        let props = [val("class", class), val("events", events)];
        page.put_with("view", id, &props, |page| {
            folder_icon(&format!("{id}-icon"), path, 44, page);
            tip(id, &name, has_tip, how, page);
        });
    })
}

pub fn is_trash(path: &std::path::Path) -> bool {
    path == byo_kit::folders::trash_files()
}

/// What is in such a folder, next to the place in the dock where the pointer is. `length` is that of
/// the side of the screen that the dock is at.
pub fn open_stack(
    path: &std::path::Path,
    at: f64,
    length: f64,
    (side, space): (Side, f64),
    order: Vec<Prop>,
    page: &mut Page,
) {
    const WIDTH: f64 = 460.0;
    const TALL: f64 = 380.0;
    let own = if side.is_level() { WIDTH } else { TALL };
    let start = (at - own / 2.0).min(length - own - 8.0).max(8.0);
    let far = space + 6.0;
    let deep = if side.is_level() { TALL } else { WIDTH };
    let emerging = emerging(side, space, at, start + own / 2.0, far + deep / 2.0);
    let place = match side {
        Side::Bottom => format!("start-[{start:.0}px] bottom-[{far}px]"),
        Side::Left => format!("left-[{far}px] top-[{start:.0}px]"),
        Side::Right => format!("right-[{far}px] top-[{start:.0}px]"),
        Side::Top => format!("start-[{start:.0}px] top-[{far}px]"),
    };
    let mut props = order;
    props.extend([
        val("class", "absolute dir-auto left-0 top-0 w-full h-full"),
        val("events", "pointerdown, keydown"),
        flag("focus-over"),
    ]);
    page.put_with("view", "stack", &props, |page| {
        let class =
            format!("absolute {place} w-[{WIDTH}px] h-[{TALL}px] max-w-full flex-col {PANEL}");
        let mut props = vec![val("class", class), val("events", "pointerdown")];
        props.extend(emerging);
        page.put_with("view", "stack-panel", &props, |page| {
            let class = "w-full shrink-0 flex-row items-center justify-between ps-4 pe-3 py-2.5";
            page.view("stack-top", class, |page| {
                let name = if is_trash(path) {
                    tr!("Trash").to_owned()
                } else {
                    file_name(path)
                };
                page.text("stack-name", &name, "text-sm font-semibold text-fg");
                let props = [val("label", tr!("Open in Files")), val("size", "sm")];
                page.put("button", "stack-files", &props);
            });
            let mut files = vec![
                val("path", path.to_string_lossy()),
                val("view", "grid"),
                val("icon-size", "48"),
                val("class", "w-full flex-1 min-h-0"),
            ];
            files.extend(["multiple", "editable", "autofocus"].map(flag));
            if !is_trash(path) {
                // What came last is probably what someone is looking for.
                files.extend([val("sort", "modified"), flag("descending")]);
            }
            page.put("file-view", "stack-view", &files);
        });
    });
}

/// The name of something in the dock, next to it
fn tip(id: &str, name: &str, is_shown: bool, how: How, page: &mut Page) {
    let shown = if is_shown { "flex" } else { "hidden" };
    let (width, height) = how.tiles.size;
    // Next to the glass
    let away = width + how.tiles.beside() + 10.0;
    let (up, middle) = (height + 2.0, height / 2.0 - 20.0);
    let at = match how.side {
        Side::Bottom | Side::Top => {
            format!("bottom-[{up}px] left-[-100px] right-[-100px] justify-center")
        }
        Side::Left => format!("left-[{away}px] top-[{middle}px] w-[252px] justify-start"),
        Side::Right => format!("right-[{away}px] top-[{middle}px] w-[252px] justify-end"),
    };
    let class = format!("{shown} absolute {at} flex-row pointer-events-none");
    tip_in(id, name, &class, page);
}

/// The same somewhere else
pub fn tip_in(id: &str, name: &str, class: &str, page: &mut Page) {
    page.view(&format!("{id}-tip"), class, |page| {
        let class = "px-2.5 py-1 skin-tooltip";
        page.view(&format!("{id}-tip-box"), class, |page| {
            let class = "text-sm text-fg whitespace-nowrap";
            page.text(&format!("{id}-name"), &cut(name, 34), class);
        });
    });
}

pub fn results(launcher: &Launcher, found: &[Found]) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut had_files = false;
    let mut heading = "";
    for (i, found) in found.iter().enumerate() {
        let (name, more) = match found {
            Found::App(id) => {
                let app = launcher.tree.get(id);
                let get = |name| app.map(|o| text(o, name)).unwrap_or_default();
                let more = [get("comment"), get("generic-name")];
                let more = more.into_iter().find(|t| !t.is_empty());
                (get("name").to_owned(), more.unwrap_or_default().to_owned())
            }
            Found::Window(id) => {
                let window = launcher.tree.get(id);
                let app = window.and_then(|w| launcher.app_of(w));
                let of = app.map_or("", |a| text(a, "name"));
                let title = window.map_or("", |w| text(w, "title"));
                // Translators: a window that is open already, and the name of its app
                (title.to_owned(), tr!("Open window of {app}", app = of))
            }
            Found::File(path, snippet) => {
                let folder = path.parent().map(place).unwrap_or_default();
                let more = match snippet.is_empty() {
                    true => folder,
                    false => format!("{folder}: {snippet}"),
                };
                (file_name(path), more)
            }
            Found::Thing(thing) => (thing.title.clone(), thing.more()),
        };
        if matches!(found, Found::File(..)) && !std::mem::replace(&mut had_files, true) {
            parts.push(Part::new("view", "result-files", |id, page| {
                page.view(id, "w-full shrink-0 px-3 pt-3 pb-1", |page| {
                    let class = "text-xs font-semibold text-fg-muted";
                    page.text("result-files-t", tr!("Files"), class);
                });
            }));
        }
        if let Found::Thing(thing) = found
            && std::mem::replace(&mut heading, thing.heading()) != thing.heading()
        {
            let name = format!("result-kind-{}", thing.order());
            parts.push(Part::new("view", name, |id, page| {
                page.view(id, "w-full shrink-0 px-3 pt-3 pb-1", |page| {
                    let class = "text-xs font-semibold text-fg-muted";
                    page.text(&format!("{id}-t"), thing.heading(), class);
                });
            }));
        }
        parts.push(Part::new("view", format!("result-{i}"), |id, page| {
            let is_current = i == launcher.current;
            let look = if is_current { "skin-list-selected" } else { "" };
            let class = format!(
                "w-full shrink-0 flex-row items-center gap-3 px-3 py-1.5 rounded-xl {look}"
            );
            let props = [
                val("class", class),
                val("events", "click, pointerdown"),
                val("cursor", "pointer"),
            ];
            page.put_with("view", id, &props, |page| {
                let icon_id = format!("{id}-icon");
                match found {
                    Found::App(app) => {
                        icon(&icon_id, launcher.tree.get(app), "w-9 h-9 shrink-0", page);
                    }
                    Found::Window(window) => {
                        let app = launcher.tree.get(window);
                        let app = app.and_then(|w| launcher.app_of(w));
                        icon(&icon_id, app, "w-9 h-9 shrink-0", page);
                    }
                    Found::File(path, _) => {
                        let props = [val("path", path.to_string_lossy()), val("size", "36")];
                        page.put("file-icon", &icon_id, &props);
                    }
                    Found::Thing(thing) => {
                        page.view(
                            &format!("{icon_id}-box"),
                            "w-9 h-9 shrink-0 items-center justify-center",
                            |page| {
                                let props = [val("name", thing.icon()), val("size", "24")];
                                page.put("icon", &icon_id, &props);
                            },
                        );
                    }
                }
                let class = "flex-col flex-1 min-w-0 overflow-clip";
                page.view(&format!("{id}-texts"), class, |page| {
                    let class = format!("text-sm whitespace-nowrap {}", lists::label(is_current));
                    page.text(&format!("{id}-name"), &cut(&name, 60), &class);
                    let class = format!("text-xs whitespace-nowrap {}", lists::detail(is_current));
                    page.text(&format!("{id}-more"), &cut(&more, 80), &class);
                });
            });
        }));
    }
    parts
}

/// Where something is, as people say it
fn place(folder: &std::path::Path) -> String {
    match folder.strip_prefix(byo_kit::folders::home()) {
        // Translators: The folder with all files of a person
        Ok(inside) if inside.as_os_str().is_empty() => tr!("Home").into(),
        Ok(inside) => inside.to_string_lossy().into_owned(),
        Err(_) => folder.to_string_lossy().into_owned(),
    }
}
