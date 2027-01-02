//! What menus look like.

use byo_kit::localized::second::{self, Kind};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::trc;

use crate::phone;
use crate::place::EDGE;
use crate::{Level, Object, Popup, Popups, has_more, is, is_separator, text};

/// How high a list is at most that comes up while someone types, in pixels
const HIGHEST: f64 = 280.0;

/// What a finger can do on an item of a menu on a phone, and between them
pub const FINGER_EVENTS: &str =
    "click, pointerdown, pointermove, pointerup, pointerenter, pointerleave";
pub const LEVEL_EVENTS: &str = "resize, pointerdown, pointermove, pointerup";

pub fn popup_id(popup: u32) -> String {
    format!("p{popup}")
}

fn level_id(popup: u32, level: usize) -> String {
    format!("p{popup}-l{level}")
}

pub fn item_id(popup: u32, level: usize, index: usize) -> String {
    format!("p{popup}-l{level}-i{index}")
}

/// The title of a menu that can be moved
pub fn title_id(popup: u32, level: usize) -> String {
    format!("p{popup}-l{level}-title")
}

/// Whether it is about a title, or else about what closes the menu.
pub fn is_title(id: &str) -> Option<bool> {
    match id.rsplit('-').next() {
        Some("title") => Some(true),
        Some("shut") => Some(false),
        _ => None,
    }
}

/// The popup, level and index that an ID is about.
pub fn parse_id(id: &str) -> Option<(u32, Option<usize>, Option<usize>)> {
    let mut parts = id.split('-');
    let popup = parts.next()?.strip_prefix('p')?.parse().ok()?;
    let level = parts.next().and_then(|l| l.strip_prefix('l')?.parse().ok());
    let index = parts.next().and_then(|i| i.strip_prefix('i')?.parse().ok());
    Some((popup, level, index))
}

pub fn frame(page: &mut Page) {
    let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
    let props = [
        // Only there to know how large the screen is
        val("order", "-1000"),
        val("class", class),
        val("events", "resize"),
    ];
    page.put("view", "screen", &props);
    // In front of panels and windows, but not of input methods
    let props = [val("order", "900000"), val("class", class)];
    page.put_with("view", "all", &props, |_| ());
}

pub fn popup(popups: &Popups, popup: &Popup) -> Vec<Part> {
    let number = popup.number;
    let behind = Part::new("view", popup_id(number), |id, page| {
        // What is behind a menu that stays can be used, unless one is choosing something in it.
        let lets_through = popup.stays && popup.levels.len() == 1;
        let events = if lets_through { "none" } else { "auto" };
        let class = format!("absolute left-0 top-0 w-full h-full pointer-events-{events}");
        let mut props = vec![
            val("class", class),
            val(
                "events",
                "pointerdown, pointerup, pointermove, keydown, keyup",
            ),
        ];
        if !popup.stays {
            props.extend([flag("focusable"), flag("focus-over")]);
        }
        // Pressing something on any screen closes it.
        if let Some(all) = popups.all_screens() {
            let sides = [
                ("left", all.x),
                ("top", all.y),
                ("width", all.w),
                ("height", all.h),
            ];
            props.extend(sides.map(|(name, v)| val(name, format!("{v}"))));
        }
        props.push(popup.whose());
        page.put("view", id, &props);
    });
    let object = popups.tree.get(&popup.id);
    let first = match popups.is_stacked(popup) {
        true => popup.levels.len() - 1,
        false => 0,
    };
    let titles = popup.titles.map(|titles| {
        Part::new("view", level_id(number, 0), |_, page| {
            phone::draw_titles(popups, popup, titles, page);
        })
    });
    let levels = popup
        .levels
        .iter()
        .enumerate()
        .skip(first.max(popup.base()))
        .map(move |(i, level)| {
            Part::new("view", level_id(number, i), |_, page| {
                draw_level(popups, popup, object, i, level, page);
            })
        });
    std::iter::once(behind)
        .chain(titles)
        .chain(levels)
        .collect()
}

fn draw_level(
    popups: &Popups,
    open: &Popup,
    popup: Option<&Object>,
    index: usize,
    level: &Level,
    page: &mut Page,
) {
    let number = open.number;
    let items = popups.items(level);
    let screen = popups.screen_of(level.anchor.unwrap_or_default());
    let is_choice = popup.is_some_and(|p| is(p, "choice")) && index == 0;
    let is_list = is_choice && popups.has_lists();
    let at = popups.place_of(number, index);
    // Nobody sees it until we know how large it is.
    let look = if at.is_some() {
        "opacity-100"
    } else {
        "opacity-0"
    };
    let is_stacked = popups.is_stacked(open);
    // Only the first one knows where it is.
    let width = popups.screen_for(open).map_or(screen.w, |s| s.place.width);
    let (x, y) = at.unwrap_or((EDGE, EDGE));
    let least = popup.filter(|_| index == 0).map_or(0.0, |p| {
        let own = text(p, "min-width").parse().unwrap_or(0.0);
        let anchor = level.anchor.filter(|_| is(p, "match-width"));
        anchor.map_or(own, |a| a.w.max(own))
    });
    let most = match is_stacked {
        true => popups.most_of(open),
        false if open.is_passive => {
            // Next to what someone types into, and not over it
            let free = popups.free(screen);
            let most = level.anchor.map_or(free.h, |a| phone::most(a, free));
            most.min(HIGHEST)
        }
        false => screen.h - 2.0 * EDGE,
    }
    .max(60.0);
    popups.use_second();
    let is_plain = popups.is_plain();
    let plain = match (is_plain, is_list) {
        (_, true) => "skin-menu-plain skin-select-list",
        (true, _) => "skin-menu-plain",
        _ => "",
    };
    // Items that go from top to bottom are next to each other, and as high as the longest one.
    let size = match popups.is_turned(open) {
        true => format!(
            "flow-auto min-h-[140px] min-w-[{least:.0}px] max-h-[{most:.0}px] max-w-[{:.0}px]",
            screen.w - 2.0 * EDGE
        ),
        false => format!("min-w-[{:.0}px] max-h-[{most:.0}px]", least.max(140.0)),
    };
    let class = format!(
        "absolute dir-auto pointer-events-auto left-[{x:.0}px] top-[{y:.0}px] {size} \
         flex-col overflow-y-scroll skin-menu {plain} {look}"
    );
    let (class, events) = match is_stacked {
        false => (class, "resize, pointerdown, pointermove"),
        true => (
            format!("{class} max-w-[{:.0}px]", width - 2.0 * EDGE),
            LEVEL_EVENTS,
        ),
    };
    let is_options = is_list || open.is_passive;
    let role = if is_options { "listbox" } else { "menu" };
    let mut props = vec![
        val("class", class),
        val("events", events),
        val("role", role),
    ];
    props.push(open.whose());
    props.extend(popups.device_of(open));
    props.extend(popups.accent_of(open));
    page.put_with("view", &level_id(number, index), &props, |page| {
        // Without any, all text starts as far from the edge as in other menus.
        let has_marks = !is_list && (popups.has_marks() || items.iter().any(|i| is(i, "checked")));
        let has_icons = items.iter().any(|i| !text(i, "icon").is_empty());
        if open.stays && !open.is_passive {
            draw_title(popups, popup, number, index, level, page);
        }
        if is_stacked && index > open.base() {
            let menu = popups.tree.get(&level.menu);
            let is_current = level.current == Some(phone::BACK);
            phone::draw_back(page, number, index, menu, is_current, is_plain);
        }
        for (i, item) in items.iter().enumerate() {
            let id = item_id(number, index, i);
            if is_separator(item) {
                page.view(&id, "shrink-0 skin-menu-separator", |_| ());
                continue;
            }
            let look = Look {
                is_current: match level.current {
                    // The one that is chosen looks like that until the pointer is on another.
                    None => is_list && is(item, "checked"),
                    current => current == Some(i),
                },
                is_list,
                is_option: is_options,
                has_marks,
                has_icons,
                is_plain,
                is_phone: is_stacked,
                keys: popups.keys,
            };
            draw_item(item, &id, look, page);
        }
        if items.is_empty() {
            let class = "text-sm text-fg-faint px-item py-1";
            page.text(
                &format!("{}-none", level_id(number, index)),
                trc!("state", "Empty"),
                class,
            );
        }
    });
}

/// The title of a menu that stays, which moves it. Submenus have one, too, as they can be torn off.
fn draw_title(
    popups: &Popups,
    popup: Option<&Object>,
    number: u32,
    index: usize,
    level: &Level,
    page: &mut Page,
) {
    let own = popup.filter(|_| index == 0);
    let title = own.map_or("", |p| text(p, "title"));
    let menu = popups.tree.get(&level.menu);
    let title = match title {
        "" => menu.map_or("", |m| text(m, "label")),
        title => title,
    };
    let id = title_id(number, index);
    let class = "flex-row items-center h-item px-item gap-group shrink-0 skin-menu-title";
    let props = [
        val("class", class),
        val("events", "pointerdown, pointermove, pointerup"),
    ];
    page.put_with("view", &id, &props, |page| {
        let class = "text-sm font-semibold whitespace-nowrap grow skin-menu-title-label";
        page.text(&format!("{id}-t"), &cut(title, 30), class);
        // The menu of the app itself is always there.
        if own.is_some_and(|p| is(p, "closes")) {
            let shut = format!("p{number}-l{index}-shut");
            let class =
                "flex-row items-center justify-center w-4 h-4 shrink-0 skin-menu-title-close";
            let props = [val("class", class), val("events", "click, pointerdown")];
            page.put_with("view", &shut, &props, |page| {
                let class = "w-2.5 h-2.5 skin-menu-title-label";
                let props = [
                    val("name", "sf:xmark"),
                    val("size", "10"),
                    val("class", class),
                ];
                page.put("icon", &format!("{shut}-i"), &props);
            });
        }
    });
}

#[derive(Clone, Copy)]
struct Look {
    is_current: bool,
    has_marks: bool,
    has_icons: bool,
    is_list: bool,
    /// It is one of a list, for those who don't see it.
    is_option: bool,
    /// Whether the theme has no glass
    is_plain: bool,
    /// Long labels are cut off, and there are no keys.
    is_phone: bool,
    keys: byo_kit::keys::KeyStyle,
}

fn draw_item(item: &Object, id: &str, look: Look, page: &mut Page) {
    let Look {
        is_current,
        has_marks,
        has_icons,
        is_list,
        is_option,
        is_plain,
        is_phone,
        keys,
    } = look;
    let is_disabled = is(item, "disabled");
    let is_marked = is_current && !is_disabled;
    let back = match (is_marked, is_plain) {
        (true, false) => "skin-menu-item-active",
        (true, true) => "skin-menu-item-active skin-menu-item-plain",
        _ => "",
    };
    let state = match is_disabled {
        true => "skin-menu-item-label-disabled",
        _ if is(item, "danger") => "skin-menu-item-label-danger",
        _ => "",
    };
    let marked = |skin| if is_marked { skin } else { "" };
    let active = marked("skin-menu-item-label-active");
    let color = format!("skin-menu-item-label {state} {active}");
    let faint = match is_disabled {
        true => "skin-menu-item-keys skin-menu-item-keys-disabled".to_owned(),
        false => format!(
            "skin-menu-item-keys {}",
            marked("skin-menu-item-keys-active")
        ),
    };
    let list = if is_list { "skin-select-list-item" } else { "" };
    let class = format!(
        "flex-row items-center h-item px-item gap-group shrink-0 skin-menu-item {list} {back}"
    );
    let props = [
        val("class", class),
        val(
            "events",
            match is_phone {
                true => FINGER_EVENTS,
                false => "click, pointerdown, pointerup, pointerenter, pointerleave",
            },
        ),
    ];
    let is_checked = is(item, "checked");
    let checked = if is_checked { "true" } else { "false" };
    // For those who don't see it
    let meaning: &[(&str, &str)] = match (is_option, text(item, "type")) {
        (true, _) => &[("role", "option"), ("aria-selected", checked)],
        (_, "radio") => &[("role", "menuitemradio"), ("aria-checked", checked)],
        _ if has_marks && is_checked => &[("role", "menuitemcheckbox"), ("aria-checked", checked)],
        _ => &[("role", "menuitem")],
    };
    let mut props = props.to_vec();
    props.extend(meaning.iter().map(|(name, value)| val(name, *value)));
    props.extend(is_disabled.then(|| val("aria-disabled", "true")));
    props.extend(is_current.then(|| val("aria-current", "true")));
    page.put_with("view", id, &props, |page| {
        if has_marks {
            let mark = match (is(item, "checked"), text(item, "type")) {
                (true, "radio") => "•",
                (true, _) => "✓",
                _ => "",
            };
            page.view(&format!("{id}-mark"), "w-3 shrink-0", |page| {
                page.text(&format!("{id}-mark-t"), mark, &format!("text-sm {color}"));
            });
        }
        if has_icons {
            let icon = text(item, "icon");
            let faint = if is_disabled { " opacity-50" } else { "" };
            // For fingers, they are nearly as large as on buttons.
            let (size, sides) = match is_phone {
                true => ("20", "w-5 h-5"),
                false => ("16", "w-4 h-4"),
            };
            let class = val("class", format!("{sides} shrink-0{faint}"));
            let id = format!("{id}-icon");
            match icon {
                "" => page.put("view", &id, &[class]),
                // A picture that someone has uploaded, or the name of an icon
                image if image.starts_with('$') => {
                    page.put("view", &id, &[class, val("background-image", image)]);
                }
                name => {
                    let mut props = vec![val("name", name), val("size", size), class];
                    flag_if(&mut props, "accent", is(item, "accent"));
                    page.put("icon", &id, &props);
                }
            }
        }
        let class = match is_phone {
            true => format!("text-sm truncate min-w-0 {color}"),
            false => format!("text-sm whitespace-nowrap shrink-0 {color}"),
        };
        let label = cut(text(item, "label"), 60);
        page.text(&format!("{id}-label"), &label, &class);
        if let Some(second) = second::of(Kind::Menu, text(item, "second"), &label) {
            let class = format!(
                "whitespace-nowrap shrink-0 opacity-70 {color} {}",
                second.size
            );
            let props = [
                val("content", second.text),
                val("lang", second.language),
                val("class", class),
            ];
            page.put("text", &format!("{id}-second"), &props);
        }
        page.view(&format!("{id}-space"), "grow", |_| ());
        if is_plain && has_more(item) {
            let state = match is_disabled {
                true => "skin-menu-arrow-disabled",
                false => marked("skin-menu-arrow-active"),
            };
            let class = format!("shrink-0 ms-shortcut skin-menu-arrow {state}");
            page.view(&format!("{id}-arrow"), &class, |_| ());
        }
        let more = match has_more(item) {
            true if is_plain => String::new(),
            true => "›".to_owned(),
            false if is_phone => String::new(),
            false => keys.show(text(item, "shortcut")),
        };
        let detail = cut(text(item, "detail"), 80);
        if !detail.is_empty() {
            let class = format!("text-sm truncate min-w-0 ps-shortcut {faint}");
            page.text(&format!("{id}-detail"), &detail, &class);
        }
        if !more.is_empty() {
            let class = format!("text-sm whitespace-nowrap ps-shortcut {faint}");
            page.text(&format!("{id}-more"), &more, &class);
        }
    });
}
