//! What the window looks like.

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::props::get;

use super::{APP, App, Sheet};
use crate::board::{self, HEIGHTS, LEAST_MINES, Level, Sight, Size, State, WIDTHS};
use crate::layout;

/// How high the toolbar is, and what is above the field: the counters and the face
pub const BAR: f64 = 44.0;
pub const HEAD: f64 = 64.0;

const LED: f64 = 34.0;
pub const FACE: f64 = 40.0;

/// The frames are drawn as if they were pictures of that size, so that their edges are as wide as they
/// should be. Only the middle third is stretched.
const FRAMES: f64 = 75.0;
/// The counters and the face need that much.
const LEAST_WIDTH: f64 = 232.0;
/// So do the buttons of the window and the toolbar.
const LEAST_WINDOW: f64 = 300.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
pub type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        "Game",
        &[
            ("new", "New Game", "Ctrl+N"),
            LINE,
            ("beginner", "Beginner", "Ctrl+1"),
            ("intermediate", "Intermediate", "Ctrl+2"),
            ("expert", "Expert", "Ctrl+3"),
            ("custom", "Custom…", "Ctrl+4"),
            LINE,
            ("marks", "Question Marks", ""),
            ("best", "Best Times…", "Ctrl+B"),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "View",
        &[
            ("color", "Color", ""),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
        ],
    ),
    ("Help", &[("help", "How to Play", "F1")]),
];

fn class(value: impl Into<String>) -> Prop {
    val("class", value)
}

fn number(name: &str, value: f64) -> Prop {
    val(name, ((value * 100.0).round() / 100.0).to_string())
}

/// How large the window is with cells of that size, and a toolbar that is so high
pub fn window_size(size: Size, cell: f64, bar: f64) -> (f64, f64) {
    let (width, height) = layout::needed(size, cell);
    (width.max(LEAST_WINDOW), height + bar + HEAD)
}

/// How small and large it can get, as cells don't get any larger than that
pub fn limit_props(size: Size, bar: f64) -> [Prop; 4] {
    let (least, most) = (
        window_size(size, layout::LEAST, bar),
        window_size(size, layout::MOST, bar),
    );
    [
        number("min-width", least.0),
        number("min-height", least.1),
        number("max-width", most.0),
        number("max-height", most.1),
    ]
}

pub fn size_props((width, height): (f64, f64)) -> [Prop; 2] {
    [number("width", width), number("height", height)]
}

pub fn window(app: &App, page: &mut Page) {
    let mut window = vec![
        val("title", "Minefield"),
        val("app-id", APP),
        // What it can do is in its menus.
        val("menus", "bar"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar-sm"),
    ];
    let size = window_size(app.board.size, layout::CELL, app.bar);
    window.extend(size_props(size));
    window.extend(limit_props(app.board.size, app.bar));
    let body = [
        class(
            "w-full h-full flex-col skin-window-content rounded-concentric overflow-clip \
             phone:pb-safe",
        ),
        val("events", "keydown"),
        flag("focusable"),
        flag("keep-size"),
        flag("autofocus"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let bar = [
                val("name", APP),
                val("window", "w"),
                class("w-full h-safe-top-or-toolbar-sm px-safe-top-or-toolbar shrink-0"),
            ];
            page.put("toolbar", "bar", &bar);
            let look = "w-full shrink-0 flex-row items-center justify-center";
            let head = [class(look), number("height", HEAD)];
            page.put("view", "head", &head);
            let stage = [
                class("w-full flex-1 min-h-0 overflow-scroll"),
                val("events", "resize"),
            ];
            page.put_with("view", "stage", &stage, |page| {
                page.put_with("view", "field", &field(app), |page| {
                    for name in ["frame", "cells", "marks"] {
                        page.view(name, "absolute inset-0 pointer-events-none", |_| ());
                    }
                });
            });
        });
    });
    page.put("menu", "menus", &[val("window", "w")]);
}

/// The place for the cells, which is larger than the space for it if they are too large on a phone
fn field(app: &App) -> Vec<Prop> {
    let whole = app.layout().whole(app.space);
    let mut props = vec![
        class("relative shrink-0"),
        val(
            "events",
            "pointerdown,pointermove,pointerup,pointercancel,dblclick,lostpointercapture",
        ),
    ];
    props.extend(size_props(whole));
    props
}

/// Send what is different now.
pub fn all(app: &mut App, page: &mut Page) {
    let field = field(app);
    if field != app.parts.field {
        page.patch("view", "field", &field);
        app.parts.field = field;
    }
    let head = head(app);
    app.parts.head.update("head", head, page);
    let frame = frame(app);
    app.parts.frame.update("frame", frame, page);
    cells(app, page);
    let marks = cursor(app);
    app.parts.marks.update("marks", marks, page);
    let bar = bar(app);
    app.parts.bar.update_in("toolbar", "bar", bar, page);
    let menus = menus(app);
    app.parts.menus.update_in("menu", "menus", menus, page);
}

fn pixels(app: &App, length: f64) -> u32 {
    (length * app.scale).round().clamp(4.0, 2048.0) as u32
}

/// A picture behind something of any size, or else a class for it
fn stretched(app: &mut App, name: &str, otherwise: &str, look: &str) -> Vec<Prop> {
    let height = pixels(app, FRAMES).min(256);
    let scale = f64::from(height) / FRAMES;
    let image = app.pieces.image(&app.out, name, height);
    let image = image.as_ref().map(std::slice::from_ref);
    let image = image.and_then(|i| get(i, "background-image"));
    match image.and_then(|i| i.strip_suffix(')')) {
        Some(image) => vec![
            class(look),
            val("background-image", format!("{image} @{scale:.3}x)")),
            val("background-image-slice", (FRAMES / 3.0).to_string()),
        ],
        None => vec![class(format!("{look} {otherwise}"))],
    }
}

/// The counters, with the face between them
fn head(app: &mut App) -> Vec<Part> {
    let layout = app.layout();
    let look = "flex-row items-center justify-between px-3 shrink-0";
    let mut panel = stretched(
        app,
        "panel",
        "bg-raised border border-line rounded-card",
        look,
    );
    let most = app.space.0 - 2.0 * layout::MARGIN;
    let width = layout.frame()[2].min(most).max(LEAST_WIDTH);
    panel.push(number("width", width));
    panel.push(number("height", HEAD - 8.0));
    let [led, side] = [LED, FACE].map(|length| pixels(app, length));
    let mut counter = |number: i32| {
        board::digits(number).map(|digit| {
            let name = match digit {
                '-' => "led-minus".to_owned(),
                digit => format!("led-{digit}"),
            };
            let mut props = size_props(((LED * 13.0 / 23.0).round(), LED)).to_vec();
            props.extend(app.pieces.image(&app.out, &name, led));
            props
        })
    };
    let mines = counter(app.board.left());
    let time = counter(app.board.seconds as i32);
    let name = match (app.is_face_down, app.press.is_some(), app.board.state) {
        (true, ..) => "face-pressed",
        (_, true, _) => "face-oh",
        (_, _, State::Won) => "face-cool",
        (_, _, State::Lost) => "face-dead",
        _ => "face-smile",
    };
    let mut face = vec![
        class("shrink-0"),
        val("events", "pointerdown,pointerup,lostpointercapture"),
        val("cursor", "pointer"),
    ];
    face.extend(size_props((FACE, FACE)));
    face.extend(app.pieces.image(&app.out, name, side));
    vec![Part::new("view", "panel", |id, page| {
        page.put_with("view", id, &panel, |page| {
            let counter = |id: &str, digits: &[Vec<Prop>; 3], page: &mut Page| {
                let look = "flex-row shrink-0 rounded-sm overflow-clip";
                page.view(id, look, |page| {
                    for (i, props) in digits.iter().enumerate() {
                        page.put("view", &format!("{id}-{i}"), props);
                    }
                });
            };
            counter("mines", &mines, page);
            page.put("view", "face", &face);
            counter("time", &time, page);
        });
    })]
}

/// The edge of the field
fn frame(app: &mut App) -> Vec<Part> {
    let [left, top, width, height] = app.layout().frame();
    let otherwise = "bg-line border border-line-strong rounded-lg";
    let mut props = stretched(app, "well", otherwise, "absolute");
    props.extend([number("left", left), number("top", top)]);
    props.extend(size_props((width, height)));
    vec![Part::new("view", "well", |id, page| {
        page.put("view", id, &props);
    })]
}

/// The picture of a cell. Those that are pressed look as if there were nothing below them.
fn piece(sight: Sight, is_pressed: bool) -> &'static str {
    const OPEN: [&str; 9] = [
        "tile-open",
        "tile-1",
        "tile-2",
        "tile-3",
        "tile-4",
        "tile-5",
        "tile-6",
        "tile-7",
        "tile-8",
    ];
    match sight {
        Sight::Closed if is_pressed => "tile-open",
        Sight::Closed => "tile",
        Sight::Question if is_pressed => "tile-question-open",
        Sight::Question => "tile-question",
        Sight::Open(count) => OPEN[usize::from(count.min(8))],
        Sight::Flag => "tile-flag",
        Sight::Mine => "tile-mine",
        Sight::Hit => "tile-mine-hit",
        Sight::Wrong => "tile-mine-wrong",
    }
}

fn cells(app: &mut App, page: &mut Page) {
    let layout = app.layout();
    let pressed = app.pressed();
    let count = app.board.size.count();
    let gone: Vec<_> = (count..app.shown.len()).collect();
    app.shown.resize(count, Vec::new());
    let mut changed = Vec::new();
    for i in 0..count {
        let name = piece(app.board.sight(i), pressed.contains(&i));
        let (left, top) = layout.place(i);
        let mut props = vec![
            class("absolute"),
            number("left", left),
            number("top", top),
            number("width", layout.cell),
            number("height", layout.cell),
        ];
        props.extend(app.pieces.image(&app.out, name, app.piece));
        if app.shown[i] != props {
            changed.push(i);
            app.shown[i] = props;
        }
    }
    gone.iter()
        .for_each(|i| page.remove("view", &format!("c-{i}")));
    if !changed.is_empty() {
        page.patch_with("view", "cells", |page| {
            for i in changed {
                page.put("view", &format!("c-{i}"), &app.shown[i]);
            }
        });
    }
}

fn cursor(app: &App) -> Vec<Part> {
    let layout = app.layout();
    let cursor = app.cursor.map(|at| {
        let (left, top) = layout.place(at);
        let mut props = vec![
            class("absolute rounded-sm border-3 border-accent"),
            number("left", left),
            number("top", top),
        ];
        props.extend(size_props((layout.cell, layout.cell)));
        Part::new("view", "cursor", |id, page| page.put("view", id, &props))
    });
    cursor.into_iter().collect()
}

fn bar(app: &App) -> Vec<Part> {
    let button = |name: &str, icon: &str, label: &str| {
        let props = [val("icon", icon), val("label", label)];
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let level = app.saved.level;
    let levels = Part::new("toolbar-item", "levels", |id, page| {
        let props = [val("label", "Level"), val("sample", "Beginner")];
        page.put_with("toolbar-item", id, &props, |page| {
            let options = Level::ALL.map(|l| format!("{}={}", l.name(), l.label()));
            let props = [
                val("options", options.join("\n")),
                val("value", level.name()),
                val("variant", "bubble"),
                class("w-32 shrink-0"),
            ];
            page.put("select", "level", &props);
        });
    });
    let space = Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    });
    vec![
        button("new", "sf:plus fd:document-new", "New Game"),
        space,
        levels,
        button("best", "sf:trophy fd:games-highscores", "Best Times"),
    ]
}

fn menus(app: &App) -> Vec<Part> {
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
                    let level = Level::by_name(name);
                    let is_on = match *name {
                        "marks" => app.has_questions,
                        "color" => app.has_color,
                        _ => level == Some(app.saved.level),
                    };
                    let kind = match *name {
                        "marks" | "color" => Some("checkbox"),
                        _ => level.map(|_| "radio"),
                    };
                    props.extend(kind.map(|kind| val("type", kind)));
                    flag_if(&mut props, "checked", kind.is_some() && is_on);
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

// Sheets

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
        let body = [
            class(byo_kit::page::SHEET),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("view", "sheet-body", &body, |page| {
            let look = byo_kit::page::SHEET_TITLE;
            page.text("sheet-title", title, look);
            inside(page);
        });
    });
    page.focus("sheet-body", "");
}

fn buttons(all: &[(&str, &str, &str)], page: &mut Page) {
    let look = "w-full shrink-0 flex-row justify-end gap-buttons";
    page.view("sheet-buttons", look, |page| {
        for (name, label, variant) in all {
            let props = [val("label", *label), val("variant", *variant)];
            page.put("button", &format!("sheet-{name}"), &props);
            // Nobody should hit it instead of another one.
            if *variant == "danger" {
                page.view("sheet-space", "flex-1", |_| ());
            }
        }
    });
}

pub fn open(app: &App, which: Sheet, page: &mut Page) {
    match which {
        Sheet::Custom => sheet("Custom Field", (290, 250), page, |page| {
            page.view("sizes", "w-full flex-1 min-h-0 flex-col gap-2", |_| ());
            let all = [("no", "Cancel", "default"), ("yes", "OK", "primary")];
            buttons(&all, page);
        }),
        Sheet::Name(level) => {
            let text = format!(
                "{}: {} seconds. Enter your name.",
                level.label(),
                app.board.seconds
            );
            Alert::new("New Best Time")
                .text(&text)
                .with("field", &app.saved.name)
                .with("placeholder", crate::saved::NOBODY)
                .with("app-id", APP)
                .parent("w")
                .put("name", page);
        }
        Sheet::Best => best(app, page),
        Sheet::Help => help(page),
    }
}

/// What is in the sheet about a field of one's own. There can't be more mines than fit.
pub fn custom(app: &mut App, page: &mut Page) {
    let Size {
        width,
        height,
        mines,
    } = app.draft;
    let most = Size::most_mines(width, height);
    let all = [
        ("height", "Height", HEIGHTS, height),
        ("width", "Width", WIDTHS, width),
        ("mines", "Mines", (LEAST_MINES, most), mines),
    ];
    let rows = all.map(|(name, label, (min, max), value)| {
        Part::new("view", format!("row-{name}"), |id, page| {
            let look = "w-full flex-row items-center justify-between gap-3 shrink-0";
            page.view(id, look, |page| {
                page.text(&format!("{id}-label"), label, "text-sm text-fg");
                let props = [
                    val("min", min.to_string()),
                    val("max", max.to_string()),
                    val("value", value.to_string()),
                ];
                page.put("stepper", &format!("size-{name}"), &props);
            });
        })
    });
    app.parts.sizes.update("sizes", rows.into(), page);
}

fn best(app: &App, page: &mut Page) {
    sheet("Best Times", (380, 220), page, |page| {
        page.view("times", "w-full flex-1 min-h-0 flex-col gap-2", |page| {
            for (level, best) in Level::TIMED.iter().zip(&app.saved.best) {
                let id = format!("time-of-{}", level.name());
                page.view(&id, "w-full flex-row gap-3", |page| {
                    let part = |i, text: &str, look: &str, page: &mut Page| {
                        let look = format!("text-sm truncate {look}");
                        page.text(&format!("{id}-{i}"), text, &look);
                    };
                    part(0, level.label(), "text-fg w-24 shrink-0", page);
                    let time = format!("{} seconds", best.seconds);
                    part(1, &time, "text-fg-muted w-24 shrink-0", page);
                    part(2, &best.name, "text-fg flex-1 min-w-0", page);
                });
            }
        });
        let all = [("reset", "Reset", "danger"), ("no", "Done", "primary")];
        buttons(&all, page);
    });
}

const HELP: [&str; 6] = [
    "Uncover all cells without a mine. A number shows how many mines are in the eight cells around it. The \
     first cell is always safe.",
    "Press a cell to uncover it. Right-click to flag a cell that you think has a mine, and again for a \
     question mark or nothing. On a trackpad, hold Ctrl or ⌘ and click.",
    "If a number has that many flags around it, press both mouse buttons on it, middle-click, Shift-click or \
     double-click it to uncover all other cells around it. If a flag is \
     wrong, you lose.",
    "On a touchscreen, press a cell to uncover it, press a number to uncover the cells around it, and hold a cell to flag it.",
    "The left counter shows how many mines aren’t flagged yet, and the right one shows the seconds passed. \
     Press the face to start a new game.",
    "Keyboard: use the arrow keys to move. Press Space or Enter to uncover a cell or all cells around a number, F to \
     flag a cell, and F2 to start a new game.",
];

fn help(page: &mut Page) {
    sheet("How to Play", (460, 420), page, |page| {
        let look = "w-full flex-1 min-h-0 flex-col gap-3 overflow-y-scroll";
        page.view("help-text", look, |page| {
            for (i, line) in HELP.iter().enumerate() {
                let look = "text-sm text-fg w-full break-words shrink-0";
                page.text(&format!("help-{i}"), line, look);
            }
        });
        buttons(&[("no", "Done", "primary")], page);
    });
}
