//! What the window looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};

use super::{APP, App, Carried, Sheet, Shown};
use crate::backs;
use crate::game::{COLUMNS, FOUNDATIONS, Move, Pile, Scoring};
use crate::layout::{Layout, Rect, SHAPE};

/// How high the toolbar and the status bar are
pub const BAR: f64 = 44.0;
pub const STATUS: f64 = 28.0;

pub const SIZE: (f64, f64) = (680.0, 500.0);
const LEAST: (f64, f64) = (380.0, 320.0);

/// The menu bar: a name, a label and keys for each item. A dash is a line.
pub type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        "Game",
        &[
            ("deal", "Deal", "Ctrl+N"),
            ("same", "Deal the same cards again", "Ctrl+Shift+N"),
            LINE,
            ("backs", "Card backs…", "Ctrl+Shift+B"),
            ("options", "Options…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("undo", "Undo", "Ctrl+Z"),
            ("redo", "Redo", "Ctrl+Shift+Z"),
            LINE,
            ("draw", "Next cards from the stock", "Ctrl+D"),
            (
                "home",
                "Send all possible cards to the foundations",
                "Ctrl+Shift+A",
            ),
            ("hint", "Hint", "Ctrl+Shift+H"),
        ],
    ),
    (
        "View",
        &[
            ("status-bar", "Status bar", ""),
            ("outline", "Drag outlines only", ""),
            LINE,
            ("toolbar", "Customize toolbar…", ""),
        ],
    ),
    ("Help", &[("help", "How to play", "F1")]),
];

fn class(value: impl Into<String>) -> Prop {
    val("class", value)
}

fn number(name: &str, value: f64) -> Prop {
    val(name, ((value * 100.0).round() / 100.0).to_string())
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Solitaire"),
        val("app-id", APP),
        val("decorations", "overlay"),
        val("bar-height", BAR.to_string()),
        number("width", SIZE.0),
        number("height", SIZE.1),
        number("min-width", LEAST.0),
        number("min-height", LEAST.1),
    ];
    let body = [
        class("w-full h-full flex-col bg-surface rounded-concentric overflow-clip"),
        val("events", "keydown"),
        flag("focusable"),
        flag("autofocus"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let bar = [
                val("name", APP),
                val("window", "w"),
                class("w-full h-safe-top-or-11 px-safe-top-or-3 shrink-0"),
            ];
            page.put("toolbar", "bar", &bar);
            let table = [
                class(
                    "w-full flex-1 min-h-0 overflow-clip bg-emerald-700 dark:bg-emerald-900 \
                     rounded-b-concentric",
                ),
                val(
                    "events",
                    "pointerdown,pointermove,pointerup,dblclick,lostpointercapture,resize",
                ),
            ];
            page.put_with("view", "table", &table, |page| {
                for name in ["slots", "cards", "marks"] {
                    page.view(name, "absolute inset-0 pointer-events-none", |_| ());
                }
            });
            page.view("status", "hidden", |_| ());
        });
    });
    page.put("menu", "menus", &[val("window", "w")]);
}

/// Send what is different now. With `is_smooth`, cards move to where they are.
pub fn all(app: &mut App, page: &mut Page, is_smooth: bool) {
    let layout = app.layout();
    let slots = slots(app, &layout);
    app.parts.slots.update("slots", slots, page);
    cards(app, &layout, page, is_smooth);
    let marks = marks(app, &layout);
    app.parts.marks.update("marks", marks, page);
    let bar = bar(app);
    app.parts.bar.update_in("toolbar", "bar", bar, page);
    status(app, page);
    let menus = menus(app);
    app.parts.menus.update_in("menu", "menus", menus, page);
}

fn at(rect: Rect) -> Vec<Prop> {
    vec![
        number("left", rect.x),
        number("top", rect.y),
        number("width", rect.width),
        number("height", rect.height),
    ]
}

/// What is there without any cards
fn slots(app: &mut App, layout: &Layout) -> Vec<Part> {
    let stock = match app.game.table.has_passes(&app.game.rules) {
        true => "slot-redeal",
        false => "slot-stop",
    };
    let others = (0..FOUNDATIONS).map(Pile::Foundation);
    let others = others.chain((0..COLUMNS).map(Pile::Column));
    let all = others
        .enumerate()
        .map(|(i, pile)| (i + 1, pile, "slot-empty"));
    let all = std::iter::once((0, Pile::Stock, stock)).chain(all);
    let parts = all.map(|(i, pile, name)| {
        let mut props = at(layout.slot(pile));
        props.push(class("absolute"));
        props.extend(app.pieces.image(&app.out, name, app.piece));
        Part::new("view", format!("slot-{i}"), |id, page| {
            page.put("view", id, &props);
        })
    });
    parts.collect()
}

/// Cards that go somewhere are in front of those that lie there, and those that someone holds are in front
/// of all.
const LIFTED: usize = 200;
const HELD: usize = 400;

fn cards(app: &mut App, layout: &Layout, page: &mut Page, is_smooth: bool) {
    let stock = app.game.table.stock.len();
    let mut changed = Vec::new();
    // Whether any card further down in the same pile is on its way
    let mut below = (None, false);
    for place in layout.places(&app.game.table) {
        let i = place.card.index();
        if below.0 != Some(place.pile) {
            below = (Some(place.pile), false);
        }
        let held = app.held(&place);
        let (dx, dy) = held.unwrap_or_default();
        let spot = (place.x + dx, place.y + dy);
        let old = app.shown[i].as_ref();
        let has_moved = old.is_some_and(|o| o.spot != spot);
        below.1 |= match is_smooth {
            true => has_moved,
            false => old.is_some_and(|o| o.is_lifted),
        };
        // Those that are on their way go on.
        let moves = match has_moved {
            true => is_smooth && held.is_none(),
            false => old.is_some_and(|o| o.moves),
        };
        let order = place.index
            + match (held.is_some(), below.1) {
                (true, _) => HELD,
                (_, true) => LIFTED,
                _ => 0,
            };
        let is_top = place.pile == Pile::Stock && place.index + 1 == stock;
        let name = match place.is_up {
            true => place.card.name(),
            false => backs::picture(&app.back(), app.is_second && is_top),
        };
        let look = match (app.is_gone(&place), moves) {
            (true, _) => "hidden",
            (_, true) => "absolute left-0 top-0 transition-transform duration-200 ease-out",
            _ => "absolute left-0 top-0",
        };
        let mut props = vec![
            number("width", layout.card.0),
            number("height", layout.card.1),
            number("translate-x", spot.0),
            number("translate-y", spot.1),
            val("order", order.to_string()),
            class(look),
        ];
        props.extend(app.pieces.image(&app.out, &name, app.piece));
        if app.shown[i].as_ref().is_none_or(|o| o.props != props) {
            changed.push((i, props.clone()));
        }
        app.shown[i] = Some(Shown {
            props,
            spot,
            is_lifted: below.1,
            moves,
        });
    }
    if !changed.is_empty() {
        page.patch_with("view", "cards", |page| {
            for (i, props) in &changed {
                page.put("view", &format!("card-{i}"), props);
            }
        });
    }
}

/// Lines around what someone is about to do
fn marks(app: &App, layout: &Layout) -> Vec<Part> {
    let table = &app.game.table;
    let corner = (layout.card.0 * 0.07).round();
    let mark = |id: &str, rect: Rect, look: &str| {
        let mut props = at(rect);
        props.push(class(format!("absolute rounded-[{corner}px] {look}")));
        Part::new("view", id, |id, page| page.put("view", id, &props))
    };
    let mut all = Vec::new();
    if let Some((x, y)) = app.outline() {
        let drag = app.drag.as_ref().expect("there is an outline of it");
        let rect = layout.run(table, drag.cards.pile, drag.cards.count);
        let rect = Rect {
            x: rect.x + x,
            y: rect.y + y,
            ..rect
        };
        all.push(mark("outline", rect, "border-2 border-white/80"));
    }
    if let Some(Carried { pile, count }) = app.carried {
        let rect = layout.run(table, pile, count);
        all.push(mark("carried", rect, "border-3 border-white bg-white/30"));
    }
    if let Some(cursor) = app.cursor {
        let rect = match app.carried {
            Some(_) => layout.top(table, cursor.pile),
            None => layout.run(table, cursor.pile, cursor.count),
        };
        all.push(mark("cursor", rect, "border-3 border-accent"));
    }
    if let Some((hint, _)) = app.hint {
        let look = "border-3 border-amber-400";
        let (from, to) = match hint {
            Move::Deal | Move::Recycle => (layout.top(table, Pile::Stock), None),
            Move::Turn(i) => (layout.top(table, Pile::Column(i)), None),
            Move::Shift { from, count, to } => {
                (layout.run(table, from, count), Some(layout.top(table, to)))
            }
        };
        all.push(mark("hint-from", from, look));
        all.extend(to.map(|to| mark("hint-to", to, look)));
    }
    all
}

fn is_possible(app: &App, name: &str) -> bool {
    let game = &app.game;
    match name {
        "undo" => game.can_undo(),
        "redo" => game.can_redo(),
        "draw" => game.can(Move::Deal) || game.can(Move::Recycle),
        "home" | "hint" => !game.is_won,
        _ => true,
    }
}

fn bar(app: &App) -> Vec<Part> {
    let button = |name: &str, icon: &str, label: &str, more: &[Prop]| {
        let mut props = vec![val("icon", icon), val("label", label)];
        props.extend_from_slice(more);
        flag_if(&mut props, "disabled", !is_possible(app, name));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let past = {
        let [undo, redo] = [
            ("undo", "sf:arrow.uturn.backward fd:edit-undo", "Undo"),
            ("redo", "sf:arrow.uturn.forward fd:edit-redo", "Redo"),
        ]
        .map(|(name, icon, label)| button(name, icon, label, &[]));
        Part::new("button-group", "past", |id, page| {
            let props = [val("label", "Undo and redo"), flag("separators")];
            page.put_with("button-group", id, &props, |page| {
                undo.draw(page);
                redo.draw(page);
            });
        })
    };
    let space = Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    });
    let hidden = [flag("hidden")];
    vec![
        button("deal", "sf:plus fd:document-new", "Deal", &[]),
        past,
        space,
        button("hint", "sf:lightbulb fd:help-hint", "Hint", &[]),
        button(
            "home",
            "sf:suit.spade fd:go-top",
            "Send to the foundations",
            &hidden,
        ),
        button(
            "backs",
            "sf:paintpalette fd:preferences-desktop-theme",
            "Card backs",
            &[],
        ),
        button(
            "options",
            "sf:gearshape fd:preferences-system",
            "Options",
            &[],
        ),
    ]
}

/// With a real minus, and dollars for Vegas
pub fn score(app: &App) -> Option<String> {
    let game = &app.game;
    let money = |sum: i32| {
        let sign = if sum < 0 { "−" } else { "" };
        format!("{sign}${}", sum.unsigned_abs())
    };
    match game.rules.scoring {
        Scoring::Standard => Some(game.points.to_string()),
        Scoring::Vegas => Some(money(game.points + app.shown_bank())),
        Scoring::None => None,
    }
}

fn status(app: &mut App, page: &mut Page) {
    let look = match app.options.has_status {
        true => {
            "w-full h-7 shrink-0 flex-row items-center gap-4 px-3 border-t border-line-faint \
             bg-surface rounded-b-concentric"
        }
        false => "hidden",
    };
    if app.parts.status_look != look {
        app.parts.status_look = look;
        page.patch("view", "status", &[class(look)]);
    }
    let text = |id: &'static str, text: String, look: &str| {
        let look = format!("text-xs {look}");
        Part::new("text", id, |id, page| page.text(id, &text, &look))
    };
    let mut parts = vec![text(
        "note",
        app.note.clone().unwrap_or_default(),
        "text-fg-muted flex-1 min-w-0 truncate",
    )];
    let look = "text-fg shrink-0 whitespace-nowrap";
    parts.extend(score(app).map(|s| text("score", format!("Score: {s}"), look)));
    if app.game.rules.is_timed {
        parts.push(text("time", format!("Time: {}", app.game.seconds), look));
    }
    app.parts.status.update("status", parts, page);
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
                    let is_on = match *name {
                        "status-bar" => Some(app.options.has_status),
                        "outline" => Some(app.options.has_outline),
                        _ => None,
                    };
                    if let Some(is_on) = is_on {
                        props.push(val("type", "checkbox"));
                        flag_if(&mut props, "checked", is_on);
                    }
                    flag_if(&mut props, "disabled", !is_possible(app, name));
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
            class("w-full h-full flex-col gap-3 p-5 bg-surface rounded-concentric overflow-clip"),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("view", "sheet-body", &body, |page| {
            let look = "text-base font-semibold text-fg truncate w-full shrink-0";
            page.text("sheet-title", title, look);
            inside(page);
        });
    });
}

fn buttons(all: &[(&str, &str, &str)], page: &mut Page) {
    let look = "w-full shrink-0 flex-row justify-end gap-2";
    page.view("sheet-buttons", look, |page| {
        for (name, label, variant) in all {
            let props = [val("label", *label), val("variant", *variant)];
            page.put("button", &format!("sheet-{name}"), &props);
        }
    });
}

const CHOICE: [(&str, &str, &str); 2] = [("no", "Cancel", "default"), ("yes", "OK", "primary")];

pub fn open(app: &App, sheet: Sheet, page: &mut Page) {
    match sheet {
        Sheet::Options => options(app, page),
        Sheet::Backs => choose_back(app, page),
        Sheet::Again => again(app, page),
        Sheet::Help => help(page),
    }
}

fn options(app: &App, page: &mut Page) {
    let get = |key: &str| app.draft.get(key);
    let group = |id: &str, label: &str, key: &str, options: &str, page: &mut Page| {
        page.view(id, "flex-1 min-w-0 flex-col gap-2", |page| {
            let look = "text-xs font-semibold text-fg-muted";
            page.text(&format!("{id}-label"), label, look);
            let props = [val("options", options), val("default-value", get(key))];
            page.put("radio-group", &format!("set-{key}"), &props);
        });
    };
    sheet("Options", (400, 384), page, |page| {
        page.view("groups", "w-full shrink-0 flex-row gap-4", |page| {
            let options = "1=Draw one\n3=Draw three";
            group("draws", "From the stock", "draw", options, page);
            let options = "standard=Standard\nvegas=Vegas\nnone=None";
            group("scores", "Scoring", "scoring", options, page);
        });
        page.view("checks", "w-full flex-1 min-h-0 flex-col gap-2 pt-1", |page| {
            for (key, label) in [
                ("timed", "Timed game"),
                ("cumulative", "Keep the score of Vegas from game to game"),
                ("turn", "Turn cards over by themselves"),
                ("status-bar", "Status bar"),
                ("outline", "Drag outlines only"),
            ] {
                let mut props = vec![val("label", label)];
                flag_if(&mut props, "default-checked", get(key) == "true");
                page.put("checkbox", &format!("set-{key}"), &props);
            }
            let look = "text-xs text-fg-muted w-full break-words pt-1";
            let note = "Changing the cards from the stock, the scoring or the clock starts a new game.";
            page.text("options-note", note, look);
        });
        buttons(&CHOICE, page);
    });
}

/// How high a back is among those to choose from
const SMALL: f64 = 104.0;

fn choose_back(app: &App, page: &mut Page) {
    sheet("Card backs", (480, 400), page, |page| {
        let at = app.back_index().map_or(String::new(), |i| i.to_string());
        let grid = [
            val("count", app.backs.len().to_string()),
            val("item-width", "100"),
            val("item-height", "136"),
            val("selected", at),
            flag("autofocus"),
            class("w-full flex-1 min-h-0"),
        ];
        page.put("grid-view", "backs", &grid);
        page.view("tones", "w-full shrink-0 flex-row items-center", |_| ());
        buttons(&CHOICE, page);
    });
}

/// What is in the sheet with the backs, which depends on what is chosen
pub fn backs(app: &mut App, page: &mut Page) {
    let height = (SMALL * app.scale).round() as u32;
    let width = (SMALL * SHAPE.0 / SHAPE.1).round();
    let count = app.backs.len();
    let mut items = Vec::new();
    for i in app.range.0.min(count)..app.range.1.min(count) {
        let back = app.backs[i].clone();
        let mut picture = vec![number("width", width), number("height", SMALL)];
        let name = backs::picture(&back.name, false);
        picture.extend(app.pieces.image(&app.out, &name, height));
        items.push(Part::new("list-item", format!("back-{i}"), |id, page| {
            let look = "w-full h-full flex-col items-center justify-center gap-1";
            let props = [val("index", i.to_string()), class(look)];
            page.put_with("list-item", id, &props, |page| {
                page.put("view", &format!("{id}-picture"), &picture);
                let look = "text-xs text-fg truncate max-w-full";
                page.text(&format!("{id}-label"), &backs::label(&back.name), look);
            });
        }));
    }
    app.parts.items.update_in("grid-view", "backs", items, page);
    let chosen = app.back_index().map(|i| &app.backs[i]);
    let tone = chosen.filter(|b| b.has_tones).map(|_| {
        let options = backs::TONES.map(|(tone, label)| match tone {
            "" => format!("yellow={label}"),
            tone => format!("{tone}={label}"),
        });
        let (_, tone) = app.split_back(&app.draft.back);
        let tone = if tone.is_empty() { "yellow" } else { tone };
        let props = [
            val("options", options.join("\n")),
            val("value", tone),
            class("w-44"),
        ];
        Part::new("view", "tone-row", |id, page| {
            page.view(id, "flex-row items-center gap-3", |page| {
                page.text("tone-label", "Skin tone", "text-sm text-fg");
                page.put("select", "tone", &props);
            });
        })
    });
    let tone: Vec<_> = tone.into_iter().collect();
    app.parts.tones.update("tones", tone, page);
}

fn again(app: &App, page: &mut Page) {
    let game = &app.game;
    let mut lines = Vec::new();
    lines.extend(score(app).map(|s| format!("Score: {s}")));
    if game.bonus > 0 {
        lines.push(format!("Bonus for the time: {}", game.bonus));
    }
    if game.rules.is_timed {
        lines.push(format!("Time: {} seconds", game.seconds));
    }
    sheet("You have won!", (320, 190), page, |page| {
        page.view("lines", "w-full flex-1 min-h-0 flex-col gap-1", |page| {
            for (i, line) in lines.iter().enumerate() {
                page.text(&format!("line-{i}"), line, "text-sm text-fg-muted");
            }
        });
        let all = [
            ("no", "Not now", "default"),
            ("yes", "Deal again", "primary"),
        ];
        buttons(&all, page);
    });
}

const HELP: [&str; 6] = [
    "Put all cards on the four foundations at the upper right, each suit from its ace to its king.",
    "In the seven columns, a card goes on one that is one higher and has the other color. Several that \
     are in order can be moved together. Only a king goes to an empty column.",
    "Click the stock for more cards. Double-click a card to send it to its foundation, or press the right \
     button anywhere to send all that can go there.",
    "Standard: 10 points for a card on a foundation, 5 for one from the stock to a column and for turning \
     one over. One that is taken back costs 15, every ten seconds cost 2, and so do more passes through \
     the stock: 100 after the first if you draw one, and 20 after the third if you draw three. Those who win \
     get a bonus for the time.",
    "Vegas: a game costs $52, and each card on a foundation is worth $5. There is only one pass through the \
     stock, or three if you draw three.",
    "Keys: arrows choose cards, with Up for more of a column. Space or Enter picks them up and puts them \
     down. D draws from the stock, F sends a card to its foundation, A sends all, H gives a hint.",
];

fn help(page: &mut Page) {
    sheet("How to play", (480, 440), page, |page| {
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
