//! What the windows look like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::settings::Settings;
use byo_kit::{tr, tr_now};

use super::{BUBBLE, MENUS, Window, name_of};
use crate::{layout, tools};

/// What one can draw with, while one does
pub(super) fn draw_tools(n: u64, window: &mut Window, page: &mut Page) {
    let id = format!("tools{n}");
    let class = if window.is_marking {
        "w-full shrink-0"
    } else {
        "hidden"
    };
    let bar = window
        .is_marking
        .then(|| tools::draw(n, &window.pen, &window.can()));
    page.patch("view", &id, &[val("class", class)]);
    window.tools.update(&id, bar.into_iter().collect(), page);
}

pub(super) fn draw_menus(n: u64, settings: &Settings, page: &mut Page) {
    let bar = [val("window", format!("w{n}"))];
    page.put_with("menu", &format!("menu{n}"), &bar, |page| {
        for (title, items) in MENUS {
            let id = format!("title{n}-{title}");
            page.put_with(
                "menu-item",
                &id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    for (i, (name, label, keys)) in items.iter().enumerate() {
                        if *name == "-" {
                            let line = [val("type", "separator")];
                            page.put("menu-item", &format!("line{n}-{title}-{i}"), &line);
                            continue;
                        }
                        let mut props = vec![val("label", tr_now!(label))];
                        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                        if let Some((kind, is_on)) = checked(name, settings) {
                            props.extend([val("type", kind), val("checked", is_on.to_string())]);
                        }
                        page.put("menu-item", &format!("do{n}-{name}-m"), &props);
                    }
                },
            );
        }
    });
}

/// What kind of check an item of the menu has, and whether it is on
pub(super) fn checked(name: &str, settings: &Settings) -> Option<(&'static str, bool)> {
    match name.strip_prefix("layout-") {
        Some(layout) => Some(("radio", settings.get("layout") == layout)),
        None => (name == "checks").then(|| ("checkbox", settings.is("checks"))),
    }
}

pub(super) fn draw_bar(n: u64, window: &Window, page: &mut Page) {
    let button = |page: &mut Page, name: &str, icon: &str, label: &str, rest: &[Prop]| {
        let mut props = vec![val("icon", icon), val("label", label)];
        props.extend_from_slice(rest);
        page.put("button", &format!("do{n}-{name}"), &props);
    };
    let unless = |can: bool| if can { vec![] } else { vec![flag("disabled")] };
    let count = window.count();
    let is_known = !window.document.pages.is_empty();
    let at = if window.has_pages() {
        window.page()
    } else {
        window.at
    };
    let can_go = match window.is_paged() {
        true => window.book.place(count).can_go,
        false => (at > 0, at + 1 < count),
    };
    page.patch_with("toolbar", &format!("bar{n}"), |page| {
        let group = |name: &str, label: &str, can: bool| {
            let mut props = unless(can);
            props.extend([val("name", name), val("label", label), flag("separators")]);
            props
        };
        page.put_with(
            "button-group",
            &format!("steps{n}"),
            &group("steps", tr!("Navigation"), count > 1),
            |page| {
                button(
                    page,
                    "previous",
                    "sf:chevron.left fd:go-previous",
                    tr!("Previous"),
                    &unless(can_go.0),
                );
                let next = unless(can_go.1);
                button(
                    page,
                    "next",
                    "sf:chevron.right fd:go-next",
                    tr!("Next"),
                    &next,
                );
            },
        );
        let title = [
            val("name", "title"),
            val("label", tr!("Title")),
            val("min-width", "100"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", &format!("names{n}"), &title, |page| {
            let mut note = match count {
                0 | 1 => String::new(),
                _ if window.has_pages() => tr!(
                    "Page {number, number} of {count, number}",
                    number = at + 1,
                    count
                ),
                _ => tr!(
                    "{number, number} of {count, number}",
                    number = at + 1,
                    count
                ),
            };
            if let ([(width, height)], false) =
                (&window.document.pages[..], window.document.is_paper)
            {
                let line = if note.is_empty() { "" } else { "  ·  " };
                note += &format!("{line}{width} × {height}");
            }
            let mut title = vec![
                val("path", window.path().to_string_lossy()),
                val("note", note),
                val("window", format!("w{n}")),
            ];
            flag_if(&mut title, "edited", window.marks.is_changed());
            page.put("document-title", &format!("title{n}"), &title);
        });
        let percent = window.percent();
        let zoom = [
            val("name", "percent"),
            val("label", tr!("Zoom Level")),
            val("sample", "100%"),
            val("priority", "-1"),
        ];
        page.put_with("toolbar-item", &format!("percent{n}"), &zoom, |page| {
            let class = match percent.is_empty() {
                true => "hidden".to_owned(),
                false => format!("w-18 justify-center {BUBBLE}"),
            };
            page.view(&format!("zoom-bubble{n}"), &class, |page| {
                let class = "text-xs text-fg whitespace-nowrap";
                page.text(&format!("zoom{n}"), &percent, class);
            });
        });
        page.put_with(
            "button-group",
            &format!("sizes{n}"),
            &group("sizes", tr!("Zoom"), is_known),
            |page| {
                let can = unless(is_known);
                button(
                    page,
                    "smaller",
                    "sf:minus.magnifyingglass fd:zoom-out",
                    tr!("Zoom Out"),
                    &can,
                );
                let fit = "sf:arrow.up.left.and.arrow.down.right fd:zoom-fit-best";
                let can_fit = unless(is_known && !window.is_fit());
                button(page, "fit", fit, tr!("Zoom to Fit"), &can_fit);
                button(
                    page,
                    "larger",
                    "sf:plus.magnifyingglass fd:zoom-in",
                    tr!("Zoom In"),
                    &can,
                );
            },
        );
        let mut markup = vec![val("name", "markup")];
        markup.extend(unless(window.can_mark));
        flag_if(&mut markup, "selected", window.is_marking);
        let icon = "sf:pencil.tip.crop.circle fd:draw-freehand";
        // Translators: Drawing and writing on a picture or PDF
        button(page, "markup", icon, tr!("Markup"), &markup);
        let mut turn = vec![val("name", "turn")];
        turn.extend(unless(is_known && !window.has_marks()));
        button(
            page,
            "right",
            "sf:rotate.right fd:object-rotate-right",
            tr!("Rotate Right"),
            &turn,
        );
        page.put(
            "button",
            &format!("do{n}-share"),
            &byo_kit::share::props(true),
        );
        let mut side = vec![val("name", "sidebar")];
        side.extend(unless(count > 1));
        button(
            page,
            "sidebar",
            "sf:sidebar.right fd:sidebar-show-right",
            tr!("Sidebar"),
            &side,
        );
        // For those who want them
        let more = [
            (
                "left",
                "sf:rotate.left fd:object-rotate-left",
                tr!("Rotate Left"),
            ),
            (
                "actual",
                "sf:1.magnifyingglass fd:zoom-original",
                tr!("Actual Size"),
            ),
            ("crop", "sf:crop fd:transform-crop", tr!("Crop…")),
            ("print", "sf:printer fd:document-print", tr!("Print…")),
            (
                "save",
                "sf:square.and.arrow.down fd:document-save",
                tr!("Save"),
            ),
            ("copy", "sf:doc.on.doc fd:edit-copy", tr!("Copy")),
            ("open", "sf:folder fd:document-open", tr!("Open…")),
            (
                "full",
                "sf:arrow.up.left.and.arrow.down.right fd:view-fullscreen",
                tr!("Full Screen"),
            ),
        ];
        for (name, icon, label) in more {
            button(
                page,
                name,
                icon,
                label,
                &[val("name", name), flag("hidden")],
            );
        }
    });
}

pub(super) fn draw_sidebar(n: u64, window: &mut Window, page: &mut Page) {
    let has_sidebar = window.has_sidebar();
    // The bars are on top of it, too.
    let top = window.document.top;
    let class = match has_sidebar {
        true => format!(
            "w-40 phone:w-28 h-full pt-[{top}px] shrink-0 flex-col border-e border-line-faint"
        ),
        false => "hidden".to_owned(),
    };
    page.patch("view", &format!("side{n}"), &[val("class", class)]);
    let (has_pages, count) = (window.has_pages(), window.count());
    let at = if has_pages { window.page() } else { window.at };
    // It is another list if there are other things in it.
    let id = match has_pages {
        true => format!("list{n}-pages{}", window.round),
        false => format!("list{n}-files"),
    };
    let id = has_sidebar.then_some(id);
    if window.list != id {
        if let Some(old) = window.list.take() {
            page.remove("list-view", &old);
        }
        window.items.clear();
        window.range = (0, 0);
    }
    let Some(id) = id else {
        return;
    };
    let mut props = vec![
        val("count", count.to_string()),
        val("selected", at.to_string()),
    ];
    match window.list.is_some() {
        true => page.patch("list-view", &id, &props),
        false => {
            props.push(val("item-height", "136"));
            props.push(val("class", "w-full flex-1 min-h-0"));
            page.patch_with("view", &format!("side{n}"), |page| {
                page.put("list-view", &id, &props);
            });
        }
    }
    window.list = Some(id.clone());
    let items = (window.range.0..window.range.1.min(count)).map(|i| {
        let name = match has_pages {
            true => format!("item{n}-{}-{i}", window.round),
            false => format!("item{n}-{i}"),
        };
        Part::new("list-item", name, |id, page| {
            let class = "w-full h-full flex flex-col items-center justify-center gap-1 p-2";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let (path, label) = match has_pages {
                    true => (window.path(), (i + 1).to_string()),
                    false => (&*window.files[i], name_of(&window.files[i])),
                };
                let version = window.version(path);
                let path = val("path", path.to_string_lossy());
                let picture = format!("{id}-pic");
                match has_pages {
                    true => {
                        let mut props = vec![
                            path,
                            val("page", (i + 1).to_string()),
                            val("detail", "200"),
                            val("turn", window.document.turn.to_string()),
                            val("class", "w-full flex-1 min-h-0"),
                        ];
                        props.extend(version);
                        page.put("file-preview", &picture, &props);
                    }
                    false => {
                        let mut props = vec![path, val("size", "88")];
                        props.extend(version);
                        page.put("thumbnail", &picture, &props);
                    }
                }
                page.text(
                    &format!("{id}-t"),
                    &label,
                    "text-xs text-fg truncate max-w-full",
                );
            });
        })
    });
    let items = items.collect();
    window.items.update_in("list-view", &id, items, page);
}

/// The picture of a page, or of all that is in the file, with the marks on it if there are any
pub(super) fn picture(n: u64, window: &Window, index: usize, more: &[Prop], page: &mut Page) {
    let (round, path) = (window.round, window.path().to_string_lossy());
    let mut props = vec![val("path", &*path), val("class", "w-full h-full")];
    props.extend(window.version(window.path()));
    props.extend_from_slice(more);
    if !window.has_marks() || window.document.pages.is_empty() {
        let turn = window.document.turn.to_string();
        props.extend((!window.document.pages.is_empty()).then(|| val("turn", turn)));
        props.extend((index == 0).then(|| val("events", "load")));
        props.extend((!window.checks).then(|| val("checks", "false")));
        page.put("file-preview", &format!("pic{n}-{round}-{index}"), &props);
        return;
    }
    let (marks, pen) = (&window.marks, &window.pen);
    let number = index as u32 + 1;
    props.extend(marks.get(number).map(|data| val("data", data)));
    props.extend([
        val("tool", &*pen.tool),
        val("color", pen.color()),
        val("width", &*pen.width),
        val("fill", pen.is_filled.to_string()),
    ]);
    flag_if(&mut props, "read-only", !window.can().draw);
    let id = format!("marks{n}-{round}-{index}");
    page.put("annotation-view", &id, &props);
}

pub(super) fn draw_stage(n: u64, window: &mut Window, page: &mut Page) {
    let round = window.round;
    let is_paged = window.is_paged();
    // Both bars at the top are on top of it.
    let safe = format!("{} inherit inherit", window.document.top);
    page.patch("view", &format!("hold{n}"), &[val("safe-area", safe)]);
    let all = format!("all{n}");
    if window.document.pages.is_empty() {
        // Nobody knows yet how large it is, or it isn't something with a size.
        let props = [val("class", "w-full h-full")];
        page.patch("view", &all, &props);
        let top = window.document.top + 16.0;
        let class = format!("w-full h-full px-4 pb-4 pt-[{top}px]");
        let whole = Part::new("view", format!("page{n}-{round}-0"), |id, page| {
            page.view(id, &class, |page| picture(n, window, 0, &[], page));
        });
        window.pages.update(&all, vec![whole], page);
        return;
    }
    let scale = window.scale();
    let (pages, size) = window.document.place(scale);
    let (width, height) = (size.0.max(window.space.0), size.1.max(window.space.1));
    let can_move = window.is_larger();
    let props = [
        val("class", "relative shrink-0"),
        val("width", width.to_string()),
        val("height", height.to_string()),
        val("cursor", if can_move { "grab" } else { "default" }),
        val(
            "events",
            "pointerdown,pointermove,pointerup,pointercancel,dblclick",
        ),
    ];
    page.put("view", &all, &props);
    if let Some(transform) = window.transform() {
        page.patch("view", &all, &transform);
    }
    // A bit more than what can be seen, so that it is there in time
    let zooming = window.zooming.as_ref();
    let more = zooming.map_or(1.0, |z| (z.was.scale / z.now).max(1.0));
    let (top, bottom) = (
        window.scroll.1 - more * window.space.1,
        window.scroll.1 + 2.0 * more * window.space.1,
    );
    let is_paper = window.document.is_paper;
    let shown = pages
        .iter()
        // Other views have them if they are turned.
        .filter(|_| !is_paged)
        .filter(|p| p.index == 0 || (p.y < bottom && p.y + p.height > top));
    let shown = shown.map(|place| {
        Part::new(
            "view",
            format!("page{n}-{round}-{}", place.index),
            |id, page| {
                let (left, top) = window.document.corner(place, size, window.space);
                let props = [
                    val(
                        "class",
                        if is_paper {
                            "absolute bg-white shadow-md"
                        } else {
                            "absolute"
                        },
                    ),
                    val("left", left.to_string()),
                    val("top", top.to_string()),
                    val("width", place.width.to_string()),
                    val("height", place.height.to_string()),
                ];
                page.put_with("view", id, &props, |page| {
                    let more = [
                        val("page", (place.index + 1).to_string()),
                        val("detail", layout::detail(place, 6400).to_string()),
                    ];
                    picture(n, window, place.index, &more, page);
                });
            },
        )
    });
    let shown = shown.collect();
    window.pages.update(&all, shown, page);
}
