//! What the window looks like.

use byo::Prop;
use byo_kit::device;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::share;
use byo_kit::{tr, tr_later, trc_later};

use super::{APP, App};
use crate::calculator::{Calculator, Mode};
use crate::format::angle_name;
use crate::functions::Angle;
use crate::keys::{self, Key, Kind};
use crate::word::{Base, character, control_name, letters};

/// How wide the paper tape is
pub const TAPE: f64 = 220.0;

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
pub type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 5] = [
    (
        trc_later!("menu", "File"),
        &[
            ("share", share::LABEL, ""),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("copy", tr_later!("Copy"), "Ctrl+C"),
            ("copy-all", tr_later!("Copy Calculation"), "Ctrl+Shift+C"),
            ("paste", tr_later!("Paste"), "Ctrl+V"),
            LINE,
            ("use-result", tr_later!("Use Selected Result"), "Ctrl+Alt+V"),
            ("copy-result", tr_later!("Copy Selected Result"), ""),
            ("clear-tape", tr_later!("Clear History"), ""),
        ],
    ),
    (
        trc_later!("menu", "Memory"),
        &[
            // Translators: Shows the number in the memory of the calculator
            ("memory-recall", tr_later!("Recall"), "Ctrl+R"),
            ("memory-add", tr_later!("math", "Add"), "Ctrl+P"),
            // Translators: Subtracts what is shown from the number in the memory
            ("memory-subtract", tr_later!("Subtract"), "Ctrl+Shift+P"),
            ("memory-clear", tr_later!("Clear"), "Ctrl+L"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("regular", tr_later!("Basic"), "Ctrl+1"),
            // Translators: The calculator with functions such as sine and logarithm
            ("scientific", tr_later!("Scientific"), "Ctrl+2"),
            // Translators: A mode of the calculator, with binary and hexadecimal numbers
            ("programmer", tr_later!("Programmer"), "Ctrl+3"),
            LINE,
            ("tape", tr_later!("History"), "Ctrl+B"),
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
    (
        trc_later!("menu", "Numbers"),
        &[
            ("degrees", tr_later!("Degrees"), "Ctrl+Shift+G"),
            ("radians", tr_later!("Radians"), "Ctrl+Shift+R"),
            LINE,
            ("hex", tr_later!("Hexadecimal"), "Ctrl+Shift+H"),
            ("dec", tr_later!("Decimal"), "Ctrl+Shift+D"),
            ("oct", tr_later!("Octal"), "Ctrl+Shift+O"),
            ("bin", tr_later!("Binary"), "Ctrl+Shift+B"),
            LINE,
            // Translators: Whole numbers that can be negative; nothing to do with signatures
            ("signed", tr_later!("Signed"), "Ctrl+Shift+S"),
        ],
    ),
];

/// The size of the window without the tape. It always has that, as the keys of the simple one are round then,
/// and those of the others as wide as they should be.
pub fn size(mode: Mode) -> (f64, f64) {
    match mode {
        Mode::Regular => (244.0, 391.0),
        Mode::Scientific => (500.0, 300.0),
        Mode::Programmer => (400.0, 540.0),
    }
}

fn class(value: impl Into<String>) -> Prop {
    val("class", value)
}

/// The number, what is around the keys, and the keys, unless it is a phone
pub const USUAL: [&str; 3] = [DISPLAY, AROUND_PAD, PAD];
const AROUND_PAD: &str = "w-full flex-1 min-h-0 flex-col px-2 pb-2 -mt-1";
const FRONT: &str = "flex-1 min-w-0 h-full flex-col";
const PAD: &str = "relative w-full flex-1 min-h-0";
const DISPLAY: &str = "w-full flex-col shrink-0 px-4 pb-1.5";

/// On a phone, the window is as large as the screen. The keys have the size that they should have there, at the
/// bottom, and what is left is for the number.
fn fit(app: &mut App, page: &mut Page) {
    let mode = app.calculator.mode;
    let look = match device::is_phone("w") {
        false => USUAL.map(str::to_owned),
        true => {
            let rows = keys::of(mode);
            let columns = rows.iter().map(|row| row.len()).max().unwrap_or(1);
            // As high as they are wide, but not too low for a finger. The rest is the bars, the number and
            // what programmers have.
            let wide = (app.size.0 - 16.0) / columns as f64;
            let others = match mode {
                Mode::Programmer => 508.0,
                _ => 230.0,
            };
            let space = (app.size.1 - others) / rows.len() as f64;
            let high = wide.clamp(48.0, 100.0).min(space).max(36.0) * rows.len() as f64;
            [
                "w-full flex-1 min-h-0 flex-col justify-end px-4 pb-3".to_owned(),
                "w-full shrink-0 flex-col px-2 pb-safe-or-2".to_owned(),
                format!("relative w-full h-[{high:.0}px] shrink-0"),
            ]
        }
    };
    if app.fit_look != look {
        for (id, look) in ["display", "around-pad", "pad"].iter().zip(&look) {
            page.patch("view", id, &[class(&**look)]);
        }
        app.fit_look = look;
    }
}

pub fn window(app: &App, page: &mut Page) {
    let mut window = vec![
        val("title", tr!("Calculator")),
        val("app-id", APP),
        // What it can do is in its menus.
        val("menus", "bar"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar-sm"),
        flag("fixed"),
    ];
    window.extend(app.size_props());
    let body = [
        class("w-full h-full flex-col skin-window-content rounded-concentric overflow-clip"),
        val("events", "keydown,keyup,blur"),
        flag("focusable"),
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
            page.view("rest", "w-full flex-1 min-h-0 flex-row", |page| {
                page.view("front", FRONT, |page| {
                    page.view("display", DISPLAY, |_| ());
                    page.view("panel", "hidden", |_| ());
                    page.view("around-pad", AROUND_PAD, |page| {
                        page.view("pad", PAD, |_| ());
                    });
                });
                page.view("side", "hidden", |page| {
                    let list = [
                        val("count", "0"),
                        val("item-height", "56"),
                        val("tap", "open"),
                        class("w-full flex-1 min-h-0"),
                    ];
                    let around = [
                        class("w-full flex-1 min-h-0 flex-col"),
                        val("events", "pointerdown"),
                    ];
                    page.put_with("view", "tape-box", &around, |page| {
                        page.put("list-view", "tape", &list);
                    });
                    let row = "w-full flex-row shrink-0 gap-1.5 px-3 pt-3 pb-safe-or-3 border-t \
                               border-line-faint";
                    page.view("tape-buttons", row, |_| ());
                });
            });
        });
    });
    page.put("menu", "menus", &[val("window", "w")]);
}

/// Send what is different now.
pub fn all(app: &mut App, page: &mut Page) {
    let bar = bar(app);
    app.bar.update_in("toolbar", "bar", bar, page);
    let display = display(app);
    app.display.update("display", display, page);
    let panel = panel(app);
    // It is only there for programmers.
    if panel.is_empty() == app.panel.has("bases") {
        let look = match panel.is_empty() {
            true => "hidden",
            false => "w-full flex-col shrink-0 px-4 pb-2",
        };
        page.patch("view", "panel", &[class(look)]);
    }
    app.panel.update("panel", panel, page);
    fit(app, page);
    pad(app, page);
    tape(app, page);
    let menus = menus(app);
    app.menus.update_in("menu", "menus", menus, page);
}

fn bar(app: &App) -> Vec<Part> {
    let mode = app.calculator.mode;
    let modes = Part::new("toolbar-item", "modes", |id, page| {
        let props = [
            val("name", "mode"),
            val("label", tr!("Mode")),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let options = Mode::ALL.map(|m| format!("{}={}", m.name(), m.label()));
            let props = [
                val("options", options.join("\n")),
                val("value", mode.name()),
                val("variant", "bubble"),
                // Next to it, there is hardly any space in the simple one.
                class(match mode {
                    _ if device::is_phone("w") => "w-36",
                    // As in German, and in most languages
                    Mode::Regular if mode.label().chars().count() > 5 => "w-28",
                    Mode::Regular => "w-[88px]",
                    Mode::Scientific => "w-28",
                    Mode::Programmer => "w-36",
                }),
            ];
            page.put("select", "mode", &props);
        });
    });
    let space = Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    });
    let button = |name: &str, icon: &str, label: &str, more: &[Prop]| {
        let mut props = vec![val("name", name), val("icon", icon), val("label", label)];
        props.extend_from_slice(more);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let hidden = [flag("hidden")];
    let share = Part::new("button", "do-share", |id, page| {
        let mut props = share::props(app.calculator.copied().is_some());
        // The simple one has no space for it, unless people want it there.
        flag_if(&mut props, "hidden", mode == Mode::Regular);
        page.put("button", id, &props);
    });
    let chosen = [flag("selected")];
    let more = if app.has_tape { &chosen[..] } else { &[] };
    vec![
        modes,
        space,
        button("copy", "sf:doc.on.doc fd:edit-copy", tr!("Copy"), &hidden),
        button(
            "paste",
            "sf:doc.on.clipboard fd:edit-paste",
            tr!("Paste"),
            &hidden,
        ),
        share,
        button(
            "tape",
            "sf:clock fd:document-open-recent",
            tr!("History"),
            more,
        ),
    ]
}

/// As large as fits into one line, but not larger than `largest`
fn text_size(app: &App, text: &str, largest: f64) -> f64 {
    let count = text.chars().count().max(1) as f64;
    // Digits are a bit more than half as wide as they are high, and there are 16 px next to them.
    let fits = (app.main_width() - 32.0) / count / 0.62;
    fits.clamp(10.0, largest).floor()
}

/// More than 32 binary digits don't fit into a line. The first one is empty if there are less.
fn two_lines(text: &str) -> (&str, &str) {
    // They are in groups of four with a space after each.
    let at = text.len().checked_sub(8 * 5 - 1);
    let split = at.and_then(|at| text.split_at_checked(at));
    split.map_or(("", text), |(start, end)| (start.trim_end(), end))
}

fn display(app: &App) -> Vec<Part> {
    let calculator = &app.calculator;
    let display = calculator.display();
    let mut notes = Vec::new();
    if calculator.memory.is_some() {
        notes.push("M");
    }
    if calculator.mode == Mode::Scientific {
        notes.push(angle_name(calculator.angle));
    }
    notes.extend(app.has_wrong_paste.then(|| tr!("Can’t paste this here")));
    let above = Part::new("view", "above", |id, page| {
        page.view(
            id,
            "w-full h-4 phone:h-6 flex-row items-center gap-2",
            |page| {
                page.text(
                    "notes",
                    &notes.join("  "),
                    "text-xs text-fg-muted shrink-0 whitespace-nowrap",
                );
                // The end counts if it is too long.
                let row = "flex-1 min-w-0 h-full flex-row items-center justify-end overflow-clip";
                page.view("expression-row", row, |page| {
                    let look = "text-xs text-fg-muted shrink-0 whitespace-nowrap";
                    page.text("expression", &display.above, look);
                });
            },
        );
    });
    // Programmers have a lot between the number and the keys.
    let is_low = calculator.mode == Mode::Programmer;
    let (largest, high) = match (device::is_phone("w"), is_low) {
        (false, _) => (32.0, "h-9"),
        (true, false) => (72.0, "h-20"),
        (true, true) => (44.0, "h-12"),
    };
    let main = Part::new("view", "result-row", |id, page| {
        let row = format!("w-full {high} flex-col items-end justify-center overflow-clip");
        page.view(id, &row, |page| {
            let is_binary = calculator.mode == Mode::Programmer && calculator.base == Base::Binary;
            let (start, end) = match is_binary && !display.is_error {
                true => two_lines(&display.main),
                false => ("", &*display.main),
            };
            let (size, color) = match display.is_error {
                true => (text_size(app, end, 20.0), "text-danger"),
                false if !start.is_empty() => (12.0, "text-fg"),
                false => (text_size(app, end, largest), "text-fg"),
            };
            let look = format!(
                "text-[{size}px] leading-tight font-light {color} shrink-0 whitespace-nowrap"
            );
            if !start.is_empty() {
                page.text("result-start", start, &look);
            }
            page.text("result", end, &look);
        });
    });
    vec![above, main]
}

/// The number in all bases, what kind of number it is, and its bits
fn panel(app: &App) -> Vec<Part> {
    let calculator = &app.calculator;
    if calculator.mode != Mode::Programmer {
        return Vec::new();
    }
    let bases = Part::new("view", "bases", |id, page| {
        page.view(id, "w-full flex-col", |page| {
            for base in Base::ALL {
                base_row(calculator, base, page);
            }
        });
    });
    let word = Part::new("view", "words", |id, page| {
        let row = "w-full h-8 my-1.5 flex-row items-center gap-3";
        page.view(id, row, |page| {
            let bits = [
                val("options", "8=8\n16=16\n32=32\n64=64"),
                val("value", calculator.word.bits.to_string()),
                class("min-w-44 shrink-0"),
            ];
            page.put("segmented", "word", &bits);
            let signed = [
                val("label", tr!("Signed")),
                val("checked", calculator.word.is_signed.to_string()),
            ];
            page.put("checkbox", "sign", &signed);
            let look = "text-xs text-fg-muted flex-1 min-w-0 text-right truncate";
            page.text("character", &describe(calculator.bits()), look);
        });
    });
    let mut all = vec![bases, word];
    all.extend((0..4).map(|row| bit_row(calculator, 3 - row)));
    all
}

fn base_row(calculator: &Calculator, base: Base, page: &mut Page) {
    let name = base.name();
    let is_it = calculator.base == base;
    let back = if is_it { "bg-selected-inactive" } else { "" };
    // Binary numbers can have two lines. The keys shouldn't move if they get that long.
    let height = if base == Base::Binary { "h-7" } else { "h-5" };
    let row =
        format!("w-full {height} phone:h-9 flex-row items-center gap-3 px-2 rounded-item {back}");
    page.press(&format!("base-{name}"), &row, |page| {
        let color = if is_it {
            "text-accent"
        } else {
            "text-fg-muted"
        };
        let look = format!("w-7 shrink-0 text-xs font-semibold {color}");
        page.text(&format!("base-{name}-n"), &name.to_uppercase(), &look);
        let shown = calculator.shown_bits(base);
        let (start, end) = match base {
            Base::Binary => two_lines(&shown),
            _ => ("", &*shown),
        };
        let size = if start.is_empty() {
            "text-xs"
        } else {
            "text-[10px] leading-tight"
        };
        let look = format!("{size} font-mono text-fg whitespace-nowrap");
        page.view(
            &format!("base-{name}-row"),
            "flex-1 min-w-0 flex-col",
            |page| {
                if !start.is_empty() {
                    page.text(&format!("base-{name}-s"), start, &look);
                }
                page.text(&format!("base-{name}-v"), end, &look);
            },
        );
    });
}

/// What character it is
fn describe(bits: u64) -> String {
    if let Some(name) = control_name(bits) {
        return name.into();
    }
    if let Some(text) = letters(bits) {
        return format!("“{text}”");
    }
    match character(bits) {
        Some(character) => format!("“{character}”  U+{bits:04X}"),
        None => String::new(),
    }
}

/// 16 of the bits, between the numbers of the first and the last one
fn bit_row(calculator: &Calculator, row: u32) -> Part {
    let bits = calculator.bits();
    Part::new("view", format!("bits-{row}"), |id, page| {
        let look = "w-full h-[18px] phone:h-6 flex-row items-center justify-between";
        page.view(id, look, |page| {
            let look = "w-4 shrink-0 text-[9px] text-fg-faint";
            page.text(
                &format!("bits-{row}-first"),
                &(row * 16 + 15).to_string(),
                look,
            );
            for nibble in (0..4).rev() {
                let first = row * 16 + nibble * 4;
                page.view(&format!("nibble-{first}"), "flex-row", |page| {
                    for bit in (first..first + 4).rev() {
                        bit_cell(bits, bit, bit < calculator.word.bits, page);
                    }
                });
            }
            let look = "w-4 shrink-0 text-[9px] text-fg-faint text-right";
            page.text(&format!("bits-{row}-last"), &(row * 16).to_string(), look);
        });
    })
}

fn bit_cell(bits: u64, bit: u32, is_there: bool, page: &mut Page) {
    let is_set = is_there && (bits >> bit) & 1 == 1;
    let id = format!("bit-{bit}");
    let label = format!("bit-{bit}-t");
    let digit = if is_set { "1" } else { "0" };
    let look = "w-[17px] h-[18px] phone:h-6 flex-row items-center justify-center rounded-md";
    if !is_there {
        page.view(&id, look, |page| {
            page.text(&label, digit, "text-xs font-mono text-fg-faint opacity-50");
        });
        return;
    }
    let color = if is_set {
        "text-accent font-semibold"
    } else {
        "text-fg-muted"
    };
    page.press(&id, look, |page| {
        page.text(&label, digit, &format!("text-xs font-mono {color}"));
    });
}

fn key(app: &App, key: Key) -> Part {
    let (name, _, kind) = key;
    let calculator = &app.calculator;
    let is_on = match name {
        "second" => calculator.is_second,
        "angle" => calculator.angle == Angle::Radians,
        _ => false,
    };
    let size = match (kind, calculator.mode) {
        (Kind::Function, _) => "sm",
        (_, Mode::Regular) => "xl",
        _ => "lg",
    };
    let mut props = vec![
        val("label", keys::label(calculator, key)),
        val("variant", "bubble"),
        val("size", size),
        flag("raised"),
        class("w-full h-full min-w-0 p-0"),
    ];
    let is_quiet = matches!(name, "clear" | "sign" | "percent" | "backspace");
    if kind == Kind::Function || is_quiet {
        props.push(val("tone", "quiet"));
    }
    if kind == Kind::Operator {
        props.push(val("tone", "accent"));
    }
    flag_if(&mut props, "selected", is_on);
    flag_if(&mut props, "disabled", keys::is_disabled(calculator, key));
    let is_held = app.held.values().any(|held| held == name);
    flag_if(&mut props, "pressed", is_held);
    Part::new("button", format!("key-{name}"), |id, page| {
        page.put("button", id, &props);
    })
}

/// How keys get to their new places in another mode
const GLIDE: &str = "left 260ms ease-in-out, top 260ms ease-in-out, width 260ms ease-in-out, \
                     height 260ms ease-in-out, opacity 160ms ease-out";

/// All keys, each at its place in a grid. Those that both modes have glide from one to the other, and the rest fades.
fn pad(app: &mut App, page: &mut Page) {
    let mode = app.calculator.mode;
    app.has_switched |= app.pad_mode.replace(mode).is_some_and(|old| old != mode);
    // The bubbles reflect each other, so they need some space.
    let space = match mode {
        Mode::Regular => "p-1",
        _ => "p-[3px]",
    };
    let part = |i: usize, count: usize| format!("{:.4}%", i as f64 * 100.0 / count as f64);
    let rows = keys::of(mode);
    let mut all = Vec::new();
    for (y, row) in rows.iter().enumerate() {
        for (x, one) in row.iter().enumerate() {
            let button = key(app, *one);
            let mut props = vec![
                class(format!("absolute {space}")),
                val("left", part(x, row.len())),
                val("top", part(y, rows.len())),
                val("width", part(1, row.len())),
                val("height", part(1, rows.len())),
                val("transition", GLIDE),
                val("exit", "opacity-0"),
            ];
            // They are there at once in a new window.
            if app.has_switched {
                props.push(val("enter", "opacity-0"));
            }
            all.push(Part::new("view", format!("place-{}", one.0), |id, page| {
                page.put_with("view", id, &props, |page| button.draw(page));
            }));
        }
    }
    app.pad.update("pad", all, page);
}

fn tape(app: &mut App, page: &mut Page) {
    let look = match app.has_tape {
        // There is only space for one of them.
        true if device::is_phone("w") => "w-full h-full flex-col".to_owned(),
        true => format!("w-[{TAPE}px] h-full shrink-0 flex-col border-l border-line-faint"),
        false => "hidden".into(),
    };
    if app.side_look != look {
        page.patch("view", "side", &[class(&*look)]);
        let is_covered = device::is_phone("w") && app.has_tape;
        let front = if is_covered { "hidden" } else { FRONT };
        page.patch("view", "front", &[class(front)]);
        app.side_look = look;
    }
    let entries = &app.calculator.history;
    let count = entries.len();
    let at = entries.iter().rev().position(|e| Some(e.id) == app.chosen);
    let state = (count, at);
    if app.tape_state != state {
        let props = [
            val("count", count.to_string()),
            val("selected", at.map_or(String::new(), |i| i.to_string())),
        ];
        page.patch("list-view", "tape", &props);
        app.tape_state = state;
    }
    let range = app.range.0.min(count)..app.range.1.min(count);
    // The newest one is at the top.
    let items = range.map(|i| {
        let entry = &entries[count - 1 - i];
        Part::new("list-item", format!("item-{}", entry.id), |id, page| {
            let look = "w-full h-full flex-col items-end justify-center px-4";
            let props = [val("index", i.to_string()), class(look)];
            page.put_with("list-item", id, &props, |page| {
                let look = "max-w-full truncate text-xs text-fg-muted";
                page.text(&format!("{id}-e"), &entry.expression, look);
                let look = "max-w-full truncate text-base text-fg";
                page.text(&format!("{id}-r"), &entry.shown, look);
            });
        })
    });
    let items = items.collect();
    app.items.update_in("list-view", "tape", items, page);
    let button = |name: &str, label: &str, is_possible: bool| {
        let mut props = vec![val("label", label), val("size", "sm")];
        flag_if(&mut props, "disabled", !is_possible);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let space = Part::new("view", "tape-space", |id, page| {
        page.view(id, "flex-1", |_| ())
    });
    let buttons = vec![
        // Translators: Puts the old result into the calculation
        button("use-result", tr!("Use"), at.is_some()),
        button("copy-result", tr!("Copy"), at.is_some()),
        space,
        button("clear-tape", tr!("Clear"), count > 0),
    ];
    app.tape_buttons.update("tape-buttons", buttons, page);
}

fn menus(app: &App) -> Vec<Part> {
    let calculator = &app.calculator;
    let mode = calculator.mode;
    let is_programmer = mode == Mode::Programmer;
    // Whether it is on, for those that can be
    let is_on = |name: &str| match name {
        "tape" => Some(app.has_tape),
        "signed" => Some(calculator.word.is_signed),
        "degrees" => Some(calculator.angle == Angle::Degrees),
        "radians" => Some(calculator.angle == Angle::Radians),
        _ => Mode::by_name(name)
            .map(|m| m == mode)
            .or_else(|| Base::by_name(name).map(|b| b == calculator.base)),
    };
    let is_possible = |name: &str| match name {
        "copy" | "copy-all" | "share" => calculator.copied().is_some(),
        "use-result" | "copy-result" => app.chosen.is_some(),
        "clear-tape" => !calculator.history.is_empty(),
        "degrees" | "radians" => mode == Mode::Scientific,
        "signed" => is_programmer,
        "memory-recall" | "memory-clear" => calculator.memory.is_some(),
        _ => is_programmer || Base::by_name(name).is_none(),
    };
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        if let Some(is_on) = is_on(name) {
            let kind = match name {
                "tape" | "signed" => "checkbox",
                _ => "radio",
            };
            item.mark(kind, is_on);
        }
        item.disable(!is_possible(name));
    })
}
