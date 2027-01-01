//! What windows look like.

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::formats;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Sheet, flag_if};
use byo_kit::share;
use byo_kit::{tr, tr_later, tr_now};

use crate::board::Writing;
use crate::brush::Brush;
use crate::file::name_of;
use crate::letters::LEADING;
use crate::screen::{Lens, ZOOMS};
use crate::shapes::Fill;
use crate::tools::{PALETTE, TOLERANCES, TOOLS, Tool, Tools, hex};
use crate::window::{Ask, Sizing, Window};
use crate::{APP, MENUS};

const SIZE: (u32, u32) = (980, 720);

/// What all windows show the same way
pub struct Common<'a> {
    pub tools: &'a Tools,
    pub recent: &'a [String],
    pub has_grid: bool,
    pub can_paste: bool,
}

/// Narrower windows have the tools at the bottom. Only phones have those.
pub const NARROW: f64 = 560.0;

pub const PAPER_EVENTS: &str =
    "pointerdown,pointermove,pointerup,pointercancel,pointerleave,dblclick,resize";

/// The parts of a window that stay
pub fn window(n: u64, window: &Window, page: &mut Page) {
    let props = [
        val("title", &*window.name),
        val("app-id", APP),
        val("width", SIZE.0.to_string()),
        val("height", SIZE.1.to_string()),
        val("min-width", "560"),
        val("min-height", "560"),
        // Its tools are around the picture, and all else is in the menus.
        val("menus", "bar"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    page.put_with("app-window", &format!("w{n}"), &props, |page| {
        let class = byo_kit::page::WINDOW;
        let body = [
            val("class", class),
            val("events", "keydown, dragover capture"),
            flag("focusable"),
            flag("autofocus"),
        ];
        page.put_with("view", &format!("body{n}"), &body, |page| inside(n, page));
    });
    let bar = [val("window", format!("w{n}"))];
    page.put_with("menu", &format!("menu{n}"), &bar, |_| ());
}

fn inside(n: u64, page: &mut Page) {
    let class =
        "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
    let bar = [
        val("name", APP),
        val("window", format!("w{n}")),
        val("class", class),
    ];
    page.put("toolbar", &format!("bar{n}"), &bar);
    let rest = [
        val("class", "w-full flex-1 min-h-0 flex-col phone:pb-safe"),
        val("safe-area", "0 inherit inherit"),
        val("safe-corners", "0 0 inherit inherit"),
    ];
    page.put_with("view", &format!("rest{n}"), &rest, |page| {
        page.view(
            &format!("middle{n}"),
            "w-full flex-1 min-h-0 flex-row",
            |page| {
                page.view(&format!("side{n}"), SIDE, |page| {
                    page.view(&format!("tools{n}"), TOOLBOX, |_| ());
                    page.view(&format!("line{n}"), SIDE_LINE, |_| ());
                    page.view(&format!("options{n}"), OPTIONS, |_| ());
                });
                let hold = [
                    val("class", "flex-1 min-w-0 h-full"),
                    val("events", "pinch"),
                ];
                page.put_with("view", &format!("hold{n}"), &hold, |page| {
                    let stage = [
                        val("class", "w-full h-full skin-canvas flow-horizontal"),
                        val("direction", "both"),
                        val("events", "scroll,resize"),
                    ];
                    page.put_with("scroll-view", &format!("stage{n}"), &stage, |page| {
                        page.view(&format!("paper{n}"), "relative shrink-0", |page| {
                            let class = "absolute pointer-events-none";
                            page.view(&format!("pic{n}"), class, |_| ());
                            let class = "absolute inset-0 pointer-events-none";
                            page.view(&format!("over{n}"), class, |_| ());
                        });
                    });
                });
            },
        );
        page.view(&format!("colors{n}"), COLORS, |_| ());
        let class = "w-full h-7 px-status gap-4 shrink-0 flex-row items-center skin-status-bar";
        page.view(&format!("foot{n}"), class, |_| ());
    });
}

const SIDE: &str = "w-[88px] h-full shrink-0 flex-col items-center gap-2 py-2 border-e border-line-faint \
                    overflow-y-scroll";
const TOOLBOX: &str = "w-[68px] flex-row flex-wrap gap-1 shrink-0";
const SIDE_LINE: &str = "w-[68px] h-px shrink-0 bg-line-faint";
const OPTIONS: &str = "w-[72px] flex-col items-center gap-1 shrink-0";
const COLORS: &str = "w-full shrink-0 flex-row items-center gap-3 px-3 py-2 border-t border-line-faint \
                      overflow-clip";

/// Rows that a finger moves to the side
const SIDE_BELOW: &str = "w-full shrink-0 flex-col gap-1 py-1";
const ROW_BELOW: &str = "w-full shrink-0 flex-row items-center gap-1 px-2 overflow-x-scroll";
const COLORS_BELOW: &str = "w-full shrink-0 flex-row items-center gap-3 px-3 py-1.5 border-t border-line-faint \
                            overflow-x-scroll";

/// Have the tools at the side of the image, or below it: how large that is, the colors, what the tool can do, and all
/// tools closest to the thumb.
pub fn arrange(n: u64, is_narrow: bool, page: &mut Page) {
    let look = |name: &str, class: &str, page: &mut Page| {
        page.put("view", &format!("{name}{n}"), &[val("class", class)]);
    };
    let side = |page: &mut Page| match is_narrow {
        true => page.view(&format!("side{n}"), SIDE_BELOW, |page| {
            look("line", "hidden", page);
            look("options", ROW_BELOW, page);
            look("tools", ROW_BELOW, page);
        }),
        false => page.view(&format!("side{n}"), SIDE, |page| {
            look("tools", TOOLBOX, page);
            look("line", SIDE_LINE, page);
            look("options", OPTIONS, page);
        }),
    };
    page.patch_with("view", &format!("rest{n}"), |page| {
        page.patch_with("view", &format!("middle{n}"), |page| {
            if !is_narrow {
                side(page);
            }
            page.patch("view", &format!("hold{n}"), &[]);
        });
        match is_narrow {
            true => {
                page.patch("view", &format!("foot{n}"), &[]);
                look("colors", COLORS_BELOW, page);
                side(page);
            }
            false => {
                look("colors", COLORS, page);
                page.patch("view", &format!("foot{n}"), &[]);
            }
        }
    });
}

/// All that isn't the image
pub fn all(n: u64, window: &mut Window, common: &Common, page: &mut Page) {
    title(n, window, page);
    let parts = menus(n, window, common);
    window
        .shown
        .menus
        .update_in("menu", &format!("menu{n}"), parts, page);
    let parts = toolbar(n, window);
    window
        .shown
        .bar
        .update_in("toolbar", &format!("bar{n}"), parts, page);
    let parts = toolbox(n, common.tools);
    window.shown.tools.update(&format!("tools{n}"), parts, page);
    let parts = options(n, window, common.tools);
    window
        .shown
        .options
        .update(&format!("options{n}"), parts, page);
    let parts = colors(n, window.is_narrow, common.tools);
    window
        .shown
        .colors
        .update(&format!("colors{n}"), parts, page);
    if window.sizing.is_some() {
        let parts = sheet_parts(window);
        window
            .shown
            .sheet
            .update(&format!("size{n}-body"), parts, page);
    }
    paper(n, window, common.tools, page);
}

/// What changes with each move of the pointer
pub fn paper(n: u64, window: &mut Window, tools: &Tools, page: &mut Page) {
    let (width, height) = whole(window);
    let is_moving = tools.tool.is_selecting() && is_inside(window);
    let props = vec![
        val("class", "relative shrink-0"),
        val("width", width.to_string()),
        val("height", height.to_string()),
        val(
            "cursor",
            if is_moving {
                "move"
            } else {
                tools.tool.cursor()
            },
        ),
        val("events", PAPER_EVENTS),
        // One finger draws, and two move the image and make it larger.
        val("touch-action", "none"),
    ];
    if props != window.shown.paper {
        page.patch("view", &format!("paper{n}"), &props);
        window.shown.paper = props;
    }
    let parts = over(n, window, tools);
    window.shown.over.update(&format!("over{n}"), parts, page);
    let parts = foot(n, window);
    window.shown.foot.update(&format!("foot{n}"), parts, page);
}

/// How large the view with the image is: as large as the space for it at least
pub fn whole(window: &Window) -> (f64, f64) {
    let lens = &window.lens;
    let size = window.size();
    let side = |n: u32, margin: f64| (f64::from(n) * lens.zoom + 2.0 * margin).ceil();
    (
        side(size.0, lens.margin.0).max(lens.space.0),
        side(size.1, lens.margin.1).max(lens.space.1),
    )
}

fn is_inside(window: &Window) -> bool {
    let selection = window.board.selection.as_ref();
    let pointer = window.pointer;
    selection
        .zip(pointer)
        .is_some_and(|(s, (x, y))| s.has(x, y))
}

fn title(n: u64, window: &mut Window, page: &mut Page) {
    let path = window.path.as_ref().filter(|_| !window.is_gone);
    let path = path.map_or(String::new(), |p| p.to_string_lossy().into_owned());
    let title = vec![val("title", &*window.name), val("path", path)];
    if title != window.shown.title {
        page.patch("app-window", &format!("w{n}"), &title);
        window.shown.title = title;
    }
}

fn menus(n: u64, window: &Window, common: &Common) -> Vec<Part> {
    let board = &window.board;
    let is_writing = board.writing.is_some();
    let is_possible = |name: &str| match name {
        "undo" => board.sheet.can_undo() || board.has_shape(),
        "redo" => board.sheet.can_redo(),
        "cut" | "delete" | "deselect" | "crop" => board.selection.is_some(),
        "paste" | "new-clipboard" => common.can_paste,
        "revert" => window.path.is_some() && !window.is_gone,
        "zoom-in" => window.lens.zoom < ZOOMS[ZOOMS.len() - 1],
        "zoom-out" => window.lens.zoom > ZOOMS[0],
        _ => true,
    };
    let is_checked = |name: &str| match name {
        "clear" => Some(board.is_clear),
        "grid" => Some(common.has_grid),
        _ => None,
    };
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title{n}-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    for (i, (name, label, keys)) in items.iter().enumerate() {
                        let standard = byo_kit::bar::standard(title, name);
                        // While someone writes, these are about the text, and the field knows what can be done.
                        if is_writing && standard.is_some() {
                            continue;
                        }
                        if *name == "-" {
                            let line = [val("type", "separator")];
                            page.put("menu-item", &format!("line{n}-{title}-{i}"), &line);
                            continue;
                        }
                        if *name == "recent" {
                            recents(n, tr_now!(label), common.recent, page);
                            continue;
                        }
                        let mut props = vec![val("label", tr_now!(label))];
                        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                        props.extend(standard);
                        flag_if(&mut props, "disabled", !is_possible(name));
                        if let Some(is_on) = is_checked(name) {
                            props.push(val("type", "checkbox"));
                            flag_if(&mut props, "checked", is_on);
                        }
                        page.put("menu-item", &format!("do{n}-{name}-m"), &props);
                    }
                },
            );
        })
    });
    menus.collect()
}

fn recents(n: u64, label: &str, recent: &[String], page: &mut Page) {
    let mut props = vec![val("label", label)];
    flag_if(&mut props, "disabled", recent.is_empty());
    page.put_with("menu-item", &format!("recents{n}"), &props, |page| {
        for (i, path) in recent.iter().enumerate() {
            let name = name_of(path.as_ref());
            // With the folder, if there are two of that name
            let others = recent.iter().filter(|r| name_of(r.as_ref()) == name);
            let folder = path.rsplit('/').nth(1).unwrap_or_default();
            let label = match others.count() {
                0 | 1 => name,
                _ => format!("{name} — {folder}"),
            };
            let id = format!("do{n}-recent-{i}-m");
            page.put("menu-item", &id, &[val("label", label)]);
        }
        if !recent.is_empty() {
            let line = [val("type", "separator")];
            page.put("menu-item", &format!("line{n}-recent"), &line);
            let forget = [val("label", tr!("Clear Menu"))];
            page.put("menu-item", &format!("do{n}-forget-m"), &forget);
        }
    });
}

const UNDO: &str = "sf:arrow.uturn.backward fd:edit-undo";
const REDO: &str = "sf:arrow.uturn.forward fd:edit-redo";
const SMALLER: &str = "sf:minus.magnifyingglass fd:zoom-out";
const LARGER: &str = "sf:plus.magnifyingglass fd:zoom-in";

/// An icon and a label for what can be done
type Tip = (&'static str, &'static str, &'static str);

/// For those who want them in the toolbar
const MORE: [Tip; 7] = [
    ("new", "sf:doc.badge.plus fd:document-new", tr_later!("New")),
    ("open", "sf:folder fd:document-open", tr_later!("Open…")),
    (
        "save",
        "sf:square.and.arrow.down fd:document-save",
        tr_later!("Save"),
    ),
    ("copy", "sf:doc.on.doc fd:edit-copy", tr_later!("Copy")),
    (
        "paste",
        "sf:doc.on.clipboard fd:edit-paste",
        tr_later!("Paste"),
    ),
    (
        "turn-left",
        "sf:rotate.left fd:object-rotate-left",
        tr_later!("Rotate Left"),
    ),
    (
        "resize",
        "sf:arrow.up.left.and.arrow.down.right fd:transform-scale",
        tr_later!("Resize…"),
    ),
];

fn button(n: u64, (name, icon, label): Tip, can: bool, more: &[Prop], page: &mut Page) {
    let mut props = vec![val("icon", icon), val("label", label)];
    props.extend_from_slice(more);
    flag_if(&mut props, "disabled", !can);
    page.put("button", &format!("do{n}-{name}"), &props);
}

fn group(name: &str, label: &str) -> [Prop; 3] {
    [val("name", name), val("label", label), flag("separators")]
}

fn toolbar(n: u64, window: &Window) -> Vec<Part> {
    let board = &window.board;
    let zoom = window.lens.zoom;
    let mut parts = vec![
        Part::new("button-group", format!("past{n}"), |id, page| {
            page.put_with("button-group", id, &group("past", tr!("Undo")), |page| {
                let can_undo =
                    board.sheet.can_undo() || board.has_shape() || board.writing.is_some();
                button(n, ("undo", UNDO, tr!("Undo")), can_undo, &[], page);
                button(
                    n,
                    ("redo", REDO, tr!("Redo")),
                    board.sheet.can_redo(),
                    &[],
                    page,
                );
            });
        }),
        Part::new("toolbar-item", format!("names{n}"), |id, page| {
            let item = [
                val("name", "title"),
                val("label", tr!("Title")),
                val("min-width", "100"),
                flag("flexible"),
                flag("always"),
            ];
            page.put_with("toolbar-item", id, &item, |page| {
                let path = window.path.as_ref().filter(|_| !window.is_gone);
                let mut props = match path {
                    Some(path) => vec![val("path", path.to_string_lossy())],
                    None => Vec::new(),
                };
                props.push(val("title", &*window.name));
                props.push(val("window", format!("w{n}")));
                flag_if(&mut props, "edited", window.is_changed());
                page.put("document-title", &format!("name{n}"), &props);
            });
        }),
        Part::new("button-group", format!("zooms{n}"), |id, page| {
            page.put_with("button-group", id, &group("zoom", tr!("Zoom")), |page| {
                let can = zoom > ZOOMS[0];
                button(n, ("zoom-out", SMALLER, tr!("Zoom Out")), can, &[], page);
                let can = zoom < ZOOMS[ZOOMS.len() - 1];
                button(n, ("zoom-in", LARGER, tr!("Zoom In")), can, &[], page);
            });
        }),
        Part::new("button", format!("do{n}-crop"), |_, page| {
            let tip = (
                "crop",
                "sf:crop fd:transform-crop",
                tr!("Crop to Selection"),
            );
            let can = board.selection.is_some();
            button(n, tip, can, &[val("name", "crop")], page);
        }),
        Part::new("button", format!("do{n}-turn-right"), |_, page| {
            let icon = "sf:rotate.right fd:object-rotate-right";
            let name = [val("name", "turn-right")];
            button(
                n,
                ("turn-right", icon, tr!("Rotate Right")),
                true,
                &name,
                page,
            );
        }),
        share::button(&format!("do{n}-share"), true),
    ];
    parts.extend(MORE.iter().map(|tip| {
        Part::new("button", format!("do{n}-{}", tip.0), |_, page| {
            button(n, *tip, true, &[val("name", tip.0), flag("hidden")], page);
        })
    }));
    parts
}

/// Something to press that looks as buttons in a toolbar do
fn cell(
    id: &str,
    class: &str,
    label: &str,
    is_on: bool,
    page: &mut Page,
    inside: impl FnOnce(&mut Page),
) {
    let props = [
        val(
            "class",
            format!("relative shrink-0 items-center justify-center {class}"),
        ),
        val("events", "pointerdown"),
        val("tooltip", label),
        val("aria-label", label),
    ];
    page.put_with("view", id, &props, |page| {
        let state = if is_on { "skin-bubble-selected" } else { "" };
        let back = format!("absolute inset-0 pointer-events-none skin-bubble-back {state}");
        page.view(&format!("{id}-back"), &back, |_| ());
        page.view(
            &format!("{id}-in"),
            "relative pointer-events-none items-center justify-center",
            inside,
        );
    });
}

fn toolbox(n: u64, tools: &Tools) -> Vec<Part> {
    let cells = TOOLS.iter().map(|(tool, name, icon, label)| {
        let label = tr_now!(label);
        Part::new("view", format!("tool{n}-{name}"), |id, page| {
            let is_on = tools.tool == *tool;
            cell(id, SQUARE, label, is_on, page, |page| {
                let props = [val("name", *icon), val("size", "18")];
                page.put("icon", &format!("{id}-icon"), &props);
            });
        })
    });
    cells.collect()
}

const ROW: &str = "w-[68px] h-6 phone:w-20 phone:h-9 flex-row";
const SQUARE: &str = "w-8 h-8 phone:w-10 phone:h-10 flex-row";
const SMALL: &str = "text-xs text-fg whitespace-nowrap";

/// How the current tool is set up
fn options(n: u64, window: &Window, tools: &Tools) -> Vec<Part> {
    let mut parts = Vec::new();
    let row = |name: String, label: &str, is_on: bool, inside: &dyn Fn(&str, &mut Page)| {
        Part::new("view", format!("opt{n}-{name}"), |id, page| {
            cell(id, ROW, label, is_on, page, |page| inside(id, page));
        })
    };
    let words = |text: &str| {
        let text = text.to_owned();
        move |id: &str, page: &mut Page| page.text(&format!("{id}-text"), &text, SMALL)
    };
    match tools.tool {
        Tool::Lasso | Tool::Select => {
            parts.push(row(
                "opaque".into(),
                tr!("Move everything"),
                !tools.leaves_out,
                // Translators: When moving a selection, its background is moved, too
                &words(tr!("Opaque")),
            ));
            let label = tr!("Leave out Color 2");
            parts.push(row(
                "through".into(),
                label,
                tools.leaves_out,
                // Translators: Color 2 is left out when drawing
                &words(tr!("Transparent")),
            ));
        }
        Tool::Bucket => {
            for (tolerance, label) in TOLERANCES {
                let is_on = tools.tolerance == tolerance;
                let name = format!("tolerance-{tolerance}");
                let about = match tolerance {
                    0 => tr!("Fill only this color"),
                    _ => tr!("Fill similar colors, too"),
                };
                parts.push(row(name, about, is_on, &words(tr_now!(label))));
            }
        }
        Tool::Magnifier => {
            for zoom in [1, 2, 4, 8, 20] {
                let is_on = window.lens.zoom == f64::from(zoom);
                let label = formats::percent(f64::from(zoom));
                parts.push(row(format!("zoom-{zoom}"), &label, is_on, &words(&label)));
            }
        }
        Tool::Text => parts.push(Part::new("button", format!("opt{n}-font"), |id, page| {
            let props = [val("label", tr!("Font…")), val("size", "sm")];
            page.put("button", id, &props);
        })),
        _ => {}
    }
    let several = several(window.is_narrow);
    if tools.tool == Tool::Brush {
        parts.push(Part::new("view", format!("brushes{n}"), |id, page| {
            page.view(id, several, |page| {
                for (brush, name, label) in Brush::ALL {
                    let label = tr_now!(label);
                    let icon = match brush {
                        Brush::Round => "sf:paintbrush fd:draw-brush",
                        Brush::Pen => "sf:pencil.tip fd:draw-calligraphic",
                        Brush::Marker => "sf:highlighter fd:draw-highlight",
                        Brush::Crayon => "sf:scribble.variable fd:draw-freehand",
                    };
                    let id = format!("opt{n}-brush-{name}");
                    cell(&id, SQUARE, label, tools.brush == brush, page, |page| {
                        let props = [val("name", icon), val("size", "16")];
                        page.put("icon", &format!("{id}-icon"), &props);
                    });
                }
            });
        }));
    }
    let is_open = matches!(tools.tool, Tool::Line | Tool::Curve);
    if tools.tool.shape().is_some() && !is_open {
        for (fill, name, label) in Fill::ALL {
            let label = tr_now!(label);
            let look = match fill {
                Fill::Outline => "border-2 border-fg",
                Fill::Both => "border-2 border-fg bg-fg-muted",
                Fill::Inside => "bg-fg-muted",
            };
            let class = format!("w-9 h-3.5 {look}");
            let picture =
                move |id: &str, page: &mut Page| page.view(&format!("{id}-box"), &class, |_| ());
            parts.push(row(
                format!("fill-{name}"),
                label,
                tools.fill == fill,
                &picture,
            ));
        }
    }
    parts.extend(sizes(n, several, tools));
    parts
}

/// The class of a view with several squares
fn several(is_narrow: bool) -> &'static str {
    match is_narrow {
        true => "flex-row shrink-0 gap-1",
        false => "w-[68px] flex-row flex-wrap gap-1",
    }
}

/// How thick lines are, as lines, or how large a tool is, as dots
fn sizes(n: u64, several: &'static str, tools: &Tools) -> Option<Part> {
    let sizes = tools.tool.sizes();
    if sizes.is_empty() {
        return None;
    }
    let is_line = tools.tool.shape().is_some();
    let corner = match tools.tool {
        Tool::Eraser | Tool::Pencil => "",
        _ => "rounded-full",
    };
    Some(Part::new("view", format!("sizes{n}"), |id, page| {
        page.view(id, several, |page| {
            for size in sizes {
                let id = format!("opt{n}-size-{size}");
                let label = tr!("{size, number} px", size);
                // Large ones are only a bit larger here.
                let side = match size {
                    ..=12 => *size,
                    13..=20 => 16,
                    21..=39 => 20,
                    _ => 24,
                };
                let (class, look) = match is_line {
                    true => (ROW, format!("w-12 h-[{size}px] bg-fg")),
                    false => (SQUARE, format!("w-[{side}px] h-[{side}px] bg-fg {corner}")),
                };
                cell(&id, class, &label, tools.size() == *size, page, |page| {
                    page.view(&format!("{id}-dot"), &look, |_| ());
                });
            }
        });
    }))
}

fn colors(n: u64, is_narrow: bool, tools: &Tools) -> Vec<Part> {
    let well = |which: usize| {
        Part::new("color-well", format!("ink{n}-{which}"), move |id, page| {
            let label = tr!("Color {number}", number = which + 1);
            let props = [
                val("value", hex(tools.colors[which])),
                val("label", &*label),
                val("tooltip", label),
            ];
            page.put("color-well", id, &props);
        })
    };
    let swap = Part::new("button", format!("do{n}-swap"), |id, page| {
        let props = [
            val(
                "icon",
                "sf:arrow.left.arrow.right fd:object-flip-horizontal",
            ),
            val("label", tr!("Swap Colors")),
            val("variant", "bubble"),
            val("size", "sm"),
        ];
        page.put("button", id, &props);
    });
    let palette = Part::new("view", format!("palette{n}"), |id, page| {
        let class = match is_narrow {
            true => "flex-row gap-1 shrink-0",
            false => "flex-col gap-1 shrink-0",
        };
        page.view(id, class, |page| {
            for (i, row) in PALETTE.chunks(PALETTE.len() / 2).enumerate() {
                page.view(&format!("{id}-{i}"), "flex-row gap-1", |page| {
                    for (j, color) in row.iter().enumerate() {
                        let at = i * PALETTE.len() / 2 + j;
                        let props = [
                            val(
                                "class",
                                "w-5 h-5 phone:w-9 phone:h-9 shrink-0 rounded-sm border border-line",
                            ),
                            val("background-color", hex(*color)),
                            val("events", "pointerdown"),
                            val("aria-label", hex(*color)),
                        ];
                        page.put("view", &format!("color{n}-{at}"), &props);
                    }
                });
            }
        });
    });
    vec![well(0), swap, well(1), palette]
}

/// `1200%`, or `12.5%`
pub fn percent(zoom: f64) -> String {
    let percent = (zoom * 1000.0).round() / 10.0;
    format!("{percent}%")
}

fn foot(n: u64, window: &Window) -> Vec<Part> {
    let (width, height) = window.size();
    let size = match &window.edge {
        Some(edge) => edge.new,
        None => (width, height),
    };
    let place = window
        .pointer
        .filter(|(x, y)| window.board.sheet.area().has(*x, *y));
    let fields = [
        (
            "place",
            place.map_or(String::new(), |(x, y)| format!("{x}, {y}")),
        ),
        (
            "part",
            window
                .board
                .measure()
                .map_or(String::new(), |(w, h)| format!("{w} × {h}")),
        ),
        (
            "size",
            tr!("{width} × {height} pixels", width = size.0, height = size.1),
        ),
        ("zoom", percent(window.lens.zoom)),
    ];
    // There is only space for two, and fingers aren't over anything.
    let is_shown = |name: &str| !window.is_narrow || matches!(name, "size" | "zoom");
    let fields = fields.into_iter().filter(|(name, _)| is_shown(name));
    let fields = fields.map(|(name, text)| {
        Part::new("view", format!("foot{n}-{name}"), |id, page| {
            let class = "flex-1 min-w-0 flex-row items-center skin-status-field";
            page.view(id, class, |page| {
                let class = "text-xs text-fg-muted truncate";
                page.text(&format!("{id}-text"), &text, class);
            });
        })
    });
    fields.collect()
}

/// The class of a pointer for something that moves in this direction
fn cursor(side: (i32, i32)) -> &'static str {
    match side {
        (0, _) => "ns-resize",
        (_, 0) => "ew-resize",
        (x, y) if x == y => "nwse-resize",
        _ => "nesw-resize",
    }
}

fn handle(id: String, (x, y): (f64, f64), side: (i32, i32)) -> Part {
    const HALF: f64 = 4.5;
    Part::new("view", id, |id, page| {
        let props = [
            val(
                "class",
                "absolute w-[9px] h-[9px] bg-white border border-accent pointer-events-auto",
            ),
            val("left", (x - HALF).to_string()),
            val("top", (y - HALF).to_string()),
            val("events", "pointerdown,pointermove,pointerup,pointercancel"),
            val("cursor", cursor(side)),
        ];
        page.put("view", id, &props);
    })
}

/// All directions in which something can be made larger, with the names of their handles
pub const SIDES: [((i32, i32), &str); 8] = [
    ((-1, -1), "nw"),
    ((0, -1), "n"),
    ((1, -1), "ne"),
    ((1, 0), "e"),
    ((1, 1), "se"),
    ((0, 1), "s"),
    ((-1, 1), "sw"),
    ((-1, 0), "w"),
];

/// What is on top of the image: handles, and the box for text
fn over(n: u64, window: &Window, tools: &Tools) -> Vec<Part> {
    let lens = &window.lens;
    let mut parts = Vec::new();
    if let Some(edge) = &window.edge {
        // How large the canvas will be
        parts.push(Part::new("view", format!("ghost{n}"), |id, page| {
            let side = |n: u32| (f64::from(n) * lens.zoom).to_string();
            let props = [
                val("class", "absolute border border-accent"),
                val("left", lens.margin.0.to_string()),
                val("top", lens.margin.1.to_string()),
                val("width", side(edge.new.0)),
                val("height", side(edge.new.1)),
            ];
            page.put("view", id, &props);
        }));
    }
    if let Some(writing) = &window.board.writing {
        parts.push(field(n, window.round, writing, lens, tools));
        return parts;
    }
    let between = |from: f64, to: f64, side: i32| match side {
        -1 => from,
        0 => (from + to) / 2.0,
        _ => to,
    };
    if let Some(selection) = &window.board.selection {
        let area = selection.area;
        let (left, top) = lens.place((area.left.into(), area.top.into()));
        let (right, bottom) = lens.place((area.right.into(), area.bottom.into()));
        // On small ones, only the corners have space.
        let is_small = (right - left).min(bottom - top) < 30.0;
        let sides = SIDES.iter();
        let sides = sides.filter(|(side, _)| !is_small || (side.0 != 0 && side.1 != 0));
        for (side, name) in sides {
            let at = (between(left, right, side.0), between(top, bottom, side.1));
            parts.push(handle(format!("grip{n}-{name}"), at, *side));
        }
        return parts;
    }
    let (width, height) = window.size();
    let (left, top) = lens.place((0.0, 0.0));
    let (right, bottom) = lens.place((width.into(), height.into()));
    for (side, name) in SIDES.iter().filter(|(side, _)| side.0 >= 0 && side.1 >= 0) {
        // Outside of the image, so that they are never in the way
        let at = (
            between(left, right, side.0) + f64::from(side.0) * 7.0,
            between(top, bottom, side.1) + f64::from(side.1) * 7.0,
        );
        parts.push(handle(format!("edge{n}-{name}"), at, *side));
    }
    parts
}

fn weight(weight: f32) -> &'static str {
    match weight as u32 {
        0..=149 => "font-thin",
        150..=249 => "font-extralight",
        250..=349 => "font-light",
        350..=449 => "font-normal",
        450..=549 => "font-medium",
        550..=649 => "font-semibold",
        650..=749 => "font-bold",
        750..=849 => "font-extrabold",
        _ => "font-black",
    }
}

/// Where someone writes. It looks as it will in the image.
fn field(n: u64, round: u64, writing: &Writing, lens: &Lens, tools: &Tools) -> Part {
    let font = &tools.font;
    let (left, top) = lens.place((writing.area.left.into(), writing.area.top.into()));
    let width = f64::from(writing.area.width()) * lens.zoom;
    let height = f64::from(writing.area.height()) * lens.zoom;
    Part::new("view", format!("write{n}-{round}"), |id, page| {
        let props = [
            val("class", "absolute border border-accent pointer-events-auto"),
            // The line is around it.
            val("left", (left - 1.0).to_string()),
            val("top", (top - 1.0).to_string()),
            val("width", (width + 2.0).to_string()),
            val("min-height", (height + 2.0).to_string()),
        ];
        page.put_with("view", id, &props, |page| {
            let size = f64::from(font.size) * lens.zoom;
            let italic = if font.is_italic { " italic" } else { "" };
            let look = format!(
                "text-[{size:.1}px] leading-[{LEADING}] text-[{}] {}{italic}",
                hex(tools.colors[0]),
                weight(font.weight)
            );
            let props = [
                flag("multiline"),
                flag("grow"),
                val("rows", "1"),
                val("variant", "plain"),
                val("spelling", "off"),
                val("events", "input"),
                val("class", "w-full"),
                val("font-family", font.list()),
                val("text-class", look),
            ];
            page.put("text-field", &format!("letters{n}-{round}"), &props);
        });
    })
}

/// The panel for the font of the text tool
pub fn fonts(n: u64, tools: &Tools, page: &mut Page) {
    let font = &tools.font;
    let mut props = vec![
        val("title", tr!("Font")),
        val("parent", format!("w{n}")),
        val("family", &*font.family),
        val("size", font.size.to_string()),
        val("weight", font.weight.to_string()),
    ];
    flag_if(&mut props, "italic", font.is_italic);
    page.put("font-dialog", &format!("fonts{n}"), &props);
}

// Questions and sheets

fn target_name(window: &Window) -> String {
    let target = window.target.as_ref();
    target.map_or(window.name.clone(), |(path, _)| name_of(path))
}

pub fn ask(n: u64, window: &Window, ask: &Ask, page: &mut Page) {
    let name = &window.name;
    let (title, note) = match ask {
        Ask::Unsaved => (
            tr!("Save changes to “{name}”?", name),
            tr!("Your changes will be lost if you don’t save them.").to_owned(),
        ),
        Ask::Changed(_) => (
            tr!("“{name}” was changed by another app", name),
            match window.is_changed() {
                true => tr!("If you load the new version, your changes will be lost."),
                false => tr!("You can load the new version or keep yours."),
            }
            .to_owned(),
        ),
        Ask::Conflict => (
            tr!("“{name}” was changed by another app", name),
            tr!("Do you want to replace the file with your version?").to_owned(),
        ),
        Ask::Exists => (
            format!("“{}” already exists", target_name(window)),
            tr!("Do you want to replace it?").to_owned(),
        ),
        Ask::Revert => (
            tr!("Revert “{name}” to the saved version?", name),
            tr!("Changes you made since you last saved will be lost.").to_owned(),
        ),
        Ask::Error(title, why) => (title.clone(), why.clone()),
    };
    let alert = Alert::new(&title)
        .text(&note)
        .with("app-id", APP)
        .parent(&format!("w{n}"));
    let alert = match ask {
        Ask::Unsaved => alert
            .danger("discard", tr!("Don’t Save"))
            .button("save", tr!("Save"))
            .cancel(),
        Ask::Changed(_) => alert
            .button("keep", tr!("Keep My Version"))
            .button("load", tr!("Load New Version")),
        Ask::Conflict => alert
            .danger("yes", tr!("Replace"))
            .button("load", tr!("Load New Version"))
            .cancel()
            // Both of the others lose something.
            .with("default", "cancel"),
        Ask::Exists => alert.danger("yes", tr!("Replace")).cancel(),
        Ask::Revert => alert.danger("load", tr!("Revert")).cancel(),
        Ask::Error(..) => alert,
    };
    alert.put(&format!("ask{n}-{}", window.asked), page);
}

/// The sheet for another size
pub fn sheet(n: u64, sizing: &Sizing, page: &mut Page) {
    let title = sheet_title(sizing);
    let (id, parent) = (format!("size{n}"), format!("w{n}"));
    let sheet = Sheet {
        id: &id,
        parent: &parent,
        ..Sheet::new(APP, title, 300)
    };
    sheet.window(page, |_| ());
    page.focus(&format!("{id}-width"), "");
}

fn sheet_title(sizing: &Sizing) -> &'static str {
    match sizing.is_canvas {
        true => tr!("Canvas Size"),
        false => tr!("Resize Image"),
    }
}

fn sheet_parts(window: &Window) -> Vec<Part> {
    let Some(sizing) = &window.sizing else {
        return Vec::new();
    };
    let n = window.number;
    let action = match sizing.is_canvas {
        // Translators: The verb, on a button: change the size of the canvas
        true => tr!("Change"),
        false => tr!("Resize"),
    };
    let actions = Actions::new()
        .cancel(&format!("size{n}-no"), tr!("Cancel"))
        .confirm(&format!("size{n}-yes"), action);
    let id = format!("size{n}-dialog");
    vec![Dialog::new(&id, sheet_title(sizing), actions).part(sheet_rows(n, sizing))]
}

fn sheet_rows(n: u64, sizing: &Sizing) -> Vec<Part> {
    let row = "w-full flex-row items-center gap-3 shrink-0";
    let unit = if sizing.is_percent { "%" } else { "px" };
    let mut parts = Vec::new();
    let sides = [
        ("width", tr!("Width"), &sizing.told.0),
        ("height", tr!("Height"), &sizing.told.1),
    ];
    for (name, label, value) in sides {
        parts.push(Part::new(
            "view",
            format!("size{n}-{name}-row"),
            |id, page| {
                page.view(id, row, |page| {
                    page.text(
                        &format!("{id}-label"),
                        label,
                        "text-sm text-fg flex-1 min-w-0",
                    );
                    let field = [
                        val("value", &**value),
                        val("events", "input"),
                        val("class", "w-24"),
                        val("aria-label", label),
                    ];
                    page.put("text-field", &format!("size{n}-{name}"), &field);
                    page.text(&format!("{id}-unit"), unit, "text-sm text-fg-muted w-5");
                });
            },
        ));
    }
    if !sizing.is_canvas {
        parts.push(Part::new(
            "segmented",
            format!("size{n}-unit"),
            |id, page| {
                let props = [
                    val(
                        "options",
                        format!("pixels={}\npercent={}", tr!("Pixels"), tr!("Percent")),
                    ),
                    val(
                        "value",
                        if sizing.is_percent {
                            "percent"
                        } else {
                            "pixels"
                        },
                    ),
                    val("class", "shrink-0"),
                ];
                page.put("segmented", id, &props);
            },
        ));
        parts.push(Part::new(
            "checkbox",
            format!("size{n}-keeps"),
            |id, page| {
                let props = [
                    val("label", tr!("Keep proportions")),
                    val("checked", sizing.keeps_shape.to_string()),
                ];
                page.put("checkbox", id, &props);
            },
        ));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(percent(1.0), "100%");
        assert_eq!(percent(0.125), "12.5%");
        assert_eq!(percent(32.0), "3200%");
        assert_eq!(
            (weight(400.0), weight(700.0), weight(950.0)),
            ("font-normal", "font-bold", "font-black")
        );
        assert_eq!(
            (cursor((1, 0)), cursor((-1, 1))),
            ("ew-resize", "nesw-resize")
        );
    }
}
