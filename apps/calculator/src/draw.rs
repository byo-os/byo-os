//! What the window looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};

use super::{APP, App};
use crate::calculator::{Calculator, Mode};
use crate::format::angle_name;
use crate::functions::Angle;
use crate::keys::{self, Key, Kind};
use crate::word::{Base, character, control_name, letters};

/// How wide the paper tape is
pub const TAPE: f64 = 240.0;

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
pub type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    ("File", &[("close", "Close", "Ctrl+W")]),
    (
        "Edit",
        &[
            ("copy", "Copy", "Ctrl+C"),
            ("copy-all", "Copy with the calculation", "Ctrl+Shift+C"),
            ("paste", "Paste", "Ctrl+V"),
            LINE,
            ("use-result", "Use the chosen result", "Ctrl+Shift+V"),
            ("copy-result", "Copy the chosen result", ""),
            ("clear-tape", "Clear history", ""),
        ],
    ),
    (
        "View",
        &[
            ("regular", "Regular", "Ctrl+1"),
            ("scientific", "Scientific", "Ctrl+2"),
            ("programmer", "Programmer", "Ctrl+3"),
            LINE,
            ("tape", "History", "Ctrl+B"),
            ("toolbar", "Customize toolbar…", ""),
        ],
    ),
    (
        "Numbers",
        &[
            ("degrees", "Degrees", "Ctrl+Shift+G"),
            ("radians", "Radians", "Ctrl+Shift+R"),
            LINE,
            ("hex", "Hexadecimal", "Ctrl+Shift+H"),
            ("dec", "Decimal", "Ctrl+Shift+D"),
            ("oct", "Octal", "Ctrl+Shift+O"),
            ("bin", "Binary", "Ctrl+Shift+B"),
            LINE,
            ("signed", "With a sign", "Ctrl+Shift+S"),
        ],
    ),
];

/// The size of the window without the tape, and the smallest one
pub fn size(mode: Mode) -> (f64, f64) {
    match mode {
        Mode::Regular => (300.0, 480.0),
        Mode::Scientific => (700.0, 440.0),
        Mode::Programmer => (540.0, 680.0),
    }
}

pub fn least(mode: Mode) -> (f64, f64) {
    match mode {
        Mode::Regular => (260.0, 380.0),
        Mode::Scientific => (560.0, 340.0),
        Mode::Programmer => (440.0, 560.0),
    }
}

fn class(value: impl Into<String>) -> Prop {
    val("class", value)
}

pub fn window(app: &App, page: &mut Page) {
    let mut window = vec![
        val("title", "Calculator"),
        val("app-id", APP),
        val("decorations", "overlay"),
        val("bar-height", "48"),
    ];
    window.extend(app.size_props());
    let body = [
        class("w-full h-full flex-col bg-surface rounded-concentric overflow-clip"),
        val("events", "keydown,keyup,blur"),
        flag("focusable"),
        flag("autofocus"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let bar = [
                val("name", APP),
                val("window", "w"),
                class("w-full h-safe-top-or-12 px-safe-top-or-3 shrink-0"),
            ];
            page.put("toolbar", "bar", &bar);
            page.view("rest", "w-full flex-1 min-h-0 flex-row", |page| {
                page.view("front", "flex-1 min-w-0 h-full flex-col", |page| {
                    page.view("display", "w-full flex-col shrink-0 px-4 pb-2", |_| ());
                    page.view("panel", "hidden", |_| ());
                    page.view(
                        "pad",
                        "w-full flex-1 min-h-0 flex-col gap-1.5 px-3 pb-3",
                        |_| (),
                    );
                });
                page.view("side", "hidden", |page| {
                    let list = [
                        val("count", "0"),
                        val("item-height", "56"),
                        class("w-full flex-1 min-h-0"),
                    ];
                    page.put("list-view", "tape", &list);
                    let row = "w-full flex-row shrink-0 gap-1.5 p-3 border-t border-line-faint";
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
            false => "w-full flex-col shrink-0 gap-2 px-4 pb-3",
        };
        page.patch("view", "panel", &[class(look)]);
    }
    app.panel.update("panel", panel, page);
    pad(app, page);
    tape(app, page);
    let menus = menus(app);
    app.menus.update_in("menu", "menus", menus, page);
}

fn bar(app: &App) -> Vec<Part> {
    let mode = app.calculator.mode;
    let modes = Part::new("toolbar-item", "modes", |id, page| {
        let props = [val("name", "mode"), val("label", "Mode"), flag("always")];
        page.put_with("toolbar-item", id, &props, |page| {
            let options = Mode::ALL.map(|m| format!("{}={}", m.name(), m.label()));
            let props = [
                val("options", options.join("\n")),
                val("value", mode.name()),
                class("w-32"),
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
    let chosen = [flag("selected")];
    let more = if app.has_tape { &chosen[..] } else { &[] };
    vec![
        modes,
        space,
        button("copy", "sf:doc.on.doc fd:edit-copy", "Copy", &hidden),
        button(
            "paste",
            "sf:doc.on.clipboard fd:edit-paste",
            "Paste",
            &hidden,
        ),
        button("tape", "sf:clock fd:document-open-recent", "History", more),
    ]
}

/// As large as fits into one line
fn text_size(app: &App, text: &str) -> f64 {
    let largest = match app.calculator.mode {
        Mode::Regular => 48.0,
        _ => 40.0,
    };
    let count = text.chars().count().max(1) as f64;
    // Digits are a bit more than half as wide as they are high, and there are 16 px next to them.
    let fits = (app.main_width() - 32.0) / count / 0.62;
    fits.clamp(14.0, largest).floor()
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
    notes.extend(app.note);
    let above = Part::new("view", "above", |id, page| {
        page.view(id, "w-full h-6 flex-row items-center gap-2", |page| {
            page.text(
                "notes",
                &notes.join("  "),
                "text-xs text-fg-muted shrink-0 whitespace-nowrap",
            );
            // The end counts if it is too long.
            let row = "flex-1 min-w-0 h-full flex-row items-center justify-end overflow-clip";
            page.view("expression-row", row, |page| {
                let look = "text-sm text-fg-muted shrink-0 whitespace-nowrap";
                page.text("expression", &display.above, look);
            });
        });
    });
    let main = Part::new("view", "result-row", |id, page| {
        let row = "w-full h-14 flex-row items-center justify-end overflow-clip";
        page.view(id, row, |page| {
            let (size, color) = match display.is_error {
                true => (22.0, "text-danger"),
                false => (text_size(app, &display.main), "text-fg"),
            };
            let look = format!("text-[{size}px] font-light {color} shrink-0 whitespace-nowrap");
            page.text("result", &display.main, &look);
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
        let row = "w-full h-control flex-row items-center gap-3";
        page.view(id, row, |page| {
            let bits = [
                val("options", "8=8\n16=16\n32=32\n64=64"),
                val("value", calculator.word.bits.to_string()),
                class("w-48"),
            ];
            page.put("segmented", "word", &bits);
            let signed = [
                val("label", "Signed"),
                val("checked", calculator.word.is_signed.to_string()),
            ];
            page.put("checkbox", "sign", &signed);
            let look = "text-sm text-fg-muted flex-1 min-w-0 text-right truncate";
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
    let row = format!("w-full h-6 flex-row items-center gap-3 px-2 rounded-item {back}");
    page.press(&format!("base-{name}"), &row, |page| {
        let color = if is_it {
            "text-accent"
        } else {
            "text-fg-muted"
        };
        let look = format!("w-8 shrink-0 text-xs font-semibold {color}");
        page.text(&format!("base-{name}-n"), &name.to_uppercase(), &look);
        let shown = calculator.shown_bits(base);
        // 64 binary digits need more space than there is.
        let size = if shown.len() > 48 {
            "text-[10px]"
        } else {
            "text-xs"
        };
        let look = format!("{size} font-mono text-fg flex-1 min-w-0 whitespace-nowrap");
        page.text(&format!("base-{name}-v"), &shown, &look);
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

/// 16 of the bits
fn bit_row(calculator: &Calculator, row: u32) -> Part {
    let bits = calculator.bits();
    Part::new("view", format!("bits-{row}"), |id, page| {
        page.view(id, "w-full flex-row justify-between", |page| {
            for nibble in (0..4).rev() {
                let first = row * 16 + nibble * 4;
                page.view(&format!("nibble-{first}"), "flex-col items-start", |page| {
                    page.view(&format!("nibble-{first}-row"), "flex-row", |page| {
                        for bit in (first..first + 4).rev() {
                            bit_cell(bits, bit, bit < calculator.word.bits, page);
                        }
                    });
                    // Which is the last one of the four
                    let look = "text-[9px] leading-tight text-fg-faint w-full text-right pr-1";
                    page.text(&format!("nibble-{first}-n"), &first.to_string(), look);
                });
            }
        });
    })
}

fn bit_cell(bits: u64, bit: u32, is_there: bool, page: &mut Page) {
    let is_set = is_there && (bits >> bit) & 1 == 1;
    let id = format!("bit-{bit}");
    let label = format!("bit-{bit}-t");
    let digit = if is_set { "1" } else { "0" };
    let look = "w-4 h-5 flex-row items-center justify-center rounded-md";
    if !is_there {
        page.view(&id, look, |page| {
            page.text(&label, digit, "text-sm font-mono text-fg-faint opacity-50");
        });
        return;
    }
    let color = if is_set {
        "text-accent font-semibold"
    } else {
        "text-fg-muted"
    };
    page.press(&id, look, |page| {
        page.text(&label, digit, &format!("text-sm font-mono {color}"));
    });
}

fn key(app: &App, key: Key) -> Part {
    let (name, _, kind) = key;
    let calculator = &app.calculator;
    let is_on = name == "second" && calculator.is_second;
    let (variant, size) = match (kind, calculator.mode) {
        _ if is_on => ("primary", "md"),
        (Kind::Digit, Mode::Regular) => ("default", "xl"),
        (Kind::Digit, _) => ("default", "lg"),
        (Kind::Operator, Mode::Regular) => ("primary", "xl"),
        (Kind::Operator, _) => ("primary", "lg"),
        (Kind::Function, _) => ("default", "md"),
        (Kind::Quiet, _) => ("ghost", "md"),
    };
    let mut props = vec![
        val("label", keys::label(calculator, key)),
        val("variant", variant),
        val("size", size),
        // All keys of a row are as wide and as high as each other.
        class("flex-1 h-full min-w-0 p-0"),
    ];
    flag_if(&mut props, "disabled", keys::is_disabled(calculator, key));
    let is_held = app.held.values().any(|held| held == name);
    flag_if(&mut props, "pressed", is_held);
    Part::new("button", format!("key-{name}"), |id, page| {
        page.put("button", id, &props);
    })
}

fn pad(app: &mut App, page: &mut Page) {
    let mode = app.calculator.mode;
    let rows = keys::of(mode);
    let id = |row: usize| format!("row-{}-{row}", mode.name());
    if !app.pad.has(&id(0)) {
        // All keys go with the rows that they are in.
        app.rows.clear();
    }
    let places = (0..rows.len()).map(|row| {
        // Those of the memory are less important.
        let look = match (mode, row) {
            (Mode::Regular, 0) => "w-full h-7 shrink-0 flex-row gap-1.5",
            _ => "w-full flex-1 min-h-0 flex-row gap-1.5",
        };
        Part::new("view", id(row), |id, page| page.view(id, look, |_| ()))
    });
    app.pad.update("pad", places.collect(), page);
    app.rows.resize_with(rows.len(), Default::default);
    for (i, row) in rows.iter().enumerate() {
        let keys = row.iter().map(|k| key(app, *k)).collect();
        app.rows[i].update(&id(i), keys, page);
    }
}

fn tape(app: &mut App, page: &mut Page) {
    let look = match app.shows_tape() {
        true => format!("w-[{TAPE}px] h-full shrink-0 flex-col border-l border-line-faint"),
        false => "hidden".into(),
    };
    if app.side_look != look {
        page.patch("view", "side", &[class(&*look)]);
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
        button("use-result", "Use", at.is_some()),
        button("copy-result", "Copy", at.is_some()),
        space,
        button("clear-tape", "Clear", count > 0),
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
        "copy" | "copy-all" => calculator.copied().is_some(),
        "use-result" | "copy-result" => app.chosen.is_some(),
        "clear-tape" => !calculator.history.is_empty(),
        "degrees" | "radians" => mode == Mode::Scientific,
        "signed" => is_programmer,
        _ => is_programmer || Base::by_name(name).is_none(),
    };
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &[val("label", *title)], |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    if let Some(is_on) = is_on(name) {
                        let kind = match *name {
                            "tape" | "signed" => "checkbox",
                            _ => "radio",
                        };
                        props.push(val("type", kind));
                        flag_if(&mut props, "checked", is_on);
                    }
                    flag_if(&mut props, "disabled", !is_possible(name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}
