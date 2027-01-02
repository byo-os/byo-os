//! What one sees: the keys, what is above a finger, and the emoji.

use byo::Prop;
use byo_kit::motion::FIRM;
use byo_kit::out::{clean, flag, val};
use byo_kit::page::{Page as Out, Part};
use byo_kit::{tr, trc};

use crate::board::{Act, Arm, Board, Enter, Key, Page, Pane, Rect, SIDEWAYS, Spot};
use crate::mods::{Held, Mod, Mods};
use crate::track;

/// Above windows and their panels, but below menus and what an input method shows
const ORDER: &str = "895000";

/// The preview of a letter, compared with its key
const WIDER: f64 = 18.0;
const PREVIEW: (f64, f64) = (46.0, 56.0);
/// Between that and the key
const ABOVE: f64 = 2.0;
/// How close to the edges of the screen it may be
const EDGE: f64 = 4.0;

/// Variants next to each other, and languages below each other
const CELL: (f64, f64) = (40.0, 48.0);
const LINE: (f64, f64) = (220.0, 44.0);
const PADDING: f64 = 5.0;

/// What is above a finger that holds a key
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    pub at: Rect,
    pub items: Vec<String>,
    pub chosen: Option<usize>,
    /// Languages, which have names instead of single letters
    pub is_list: bool,
}

/// How Shift is drawn
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShiftLook {
    #[default]
    Off,
    On,
    Locked,
}

/// What the keys look like besides where they are
pub struct Look<'a> {
    pub pressed: Vec<&'a str>,
    pub shift: ShiftLook,
    pub enter: Enter,
    /// On the space bar
    pub language: &'a str,
    pub page: Page,
    pub category: usize,
    pub mods: Mods,
    /// Keys have the symbols of a Mac.
    pub is_mac: bool,
    /// Backspace deletes what is after the caret.
    pub is_forward: bool,
    /// The words above the keys, and whether one is what a space makes of what was typed
    pub words: &'a [(String, bool)],
    /// A finger moves the caret, so the keys mean nothing.
    pub is_moving: bool,
}

pub fn frame(page: &mut Out) {
    let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
    // Only there to know how large the screen is
    let props = [
        val("order", "-1000"),
        val("class", class),
        val("events", "resize"),
    ];
    page.put("view", "screen", &props);
    let class = format!("{class} overflow-clip");
    let props = [val("order", ORDER), val("class", class)];
    page.put_with("view", "all", &props, |_| ());
}

/// Where everything is on the screen. `shown` is how far down someone has pulled it. While it isn't shown, it is right below
/// the screen.
pub fn place(board: &Board, screen: f64, shown: Option<f64>, moves: bool) -> Vec<Prop> {
    let (top, height) = (board.y, board.height);
    let y = shown.unwrap_or(screen - top);
    // Fingers can only be on its parts, as there can be something else between them.
    let class =
        format!("absolute left-0 top-[{top:.0}px] w-full h-[{height:.0}px] pointer-events-none");
    let transition = match moves {
        true => format!("translate-y {}", FIRM.name()),
        false => "none".to_owned(),
    };
    vec![
        val("class", class),
        val("translate-y", format!("{y:.0}")),
        val("transition", transition),
    ]
}

/// What a part with keys is called
pub fn pane_id(index: usize) -> String {
    match index {
        0 => "pad".to_owned(),
        _ => format!("pad-{}", index + 1),
    }
}

/// What the keys are in. It gets all fingers itself, as only it knows which key is the closest one.
fn pane(index: usize, pane: &Pane, board: &Board) -> Part {
    let at = Rect {
        x: pane.at.x + board.x,
        ..pane.at
    };
    Part::new("view", pane_id(index), |id, page| {
        let skin = match pane.is_loose {
            true => "skin-keyboard skin-keyboard-loose",
            false => "skin-keyboard",
        };
        let class = format!("{} {skin} pointer-events-auto", within(at));
        let props = [
            val("class", class),
            val(
                "events",
                "pointerdown verbose, pointermove verbose, pointerup verbose, \
                 pointercancel verbose, lostpointercapture, scroll",
            ),
            // Right away: nothing scrolls there, and what holding means is up to us.
            val("touch-action", "none"),
        ];
        page.put_with("view", id, &props, |page| {
            if pane.is_loose && index == 0 {
                let x = (pane.at.w - 40.0) / 2.0;
                let y = pane.at.h - 11.0;
                let class = format!(
                    "absolute left-[{x:.0}px] top-[{y:.0}px] w-[40px] h-[4px] rounded-full \
                     bg-fg-faint pointer-events-none"
                );
                page.view(&format!("{id}-handle"), &class, |_| ());
            }
        });
    })
}

pub fn panes(board: &Board) -> Vec<Part> {
    let panes = board.panes.iter().enumerate();
    panes.map(|(i, one)| pane(i, one, board)).collect()
}

/// The keys in one of these
pub fn keys(board: &Board, index: usize, look: &Look) -> Vec<Part> {
    board.keys_of(index).iter().map(|k| key(k, look)).collect()
}

pub fn within(at: Rect) -> String {
    let Rect { x, y, w, h } = at;
    format!("absolute left-[{x:.1}px] top-[{y:.1}px] w-[{w:.1}px] h-[{h:.1}px]")
}

/// The name of an icon, and what is shown if the computer doesn't have it
struct Symbol(&'static str, &'static str);

/// Symbols in the color of the text, as what is on the other keys, whatever people have chosen elsewhere
const ONE_COLOR: &str = "NudgeMonochrome";

/// Only what isn't about typing has an icon.
fn symbol_of(act: &Act) -> Option<Symbol> {
    Some(match act {
        Act::Globe => Symbol("sf:globe", "🌐"),
        Act::Page(Page::Emoji) => Symbol("sf:face.smiling fd:face-smile", "☺"),
        Act::Page(Page::Characters) => {
            Symbol("sf:character.magnify fd:accessories-character-map", "Ω")
        }
        Act::Page(Page::Stickers) => Symbol("sf:face.smiling.inverse fd:insert-image", "▣"),
        Act::Page(Page::Track) => {
            Symbol("sf:rectangle.and.hand.point.up.left fd:input-touchpad", "▭")
        }
        Act::Dictate => Symbol("sf:mic fd:audio-input-microphone", "🎤"),
        Act::Tools => Symbol("sf:pencil.and.outline fd:document-edit", "✎"),
        Act::Move(Spot::Full) => Symbol(
            "sf:arrow.up.left.and.arrow.down.right fd:view-fullscreen",
            "⤢",
        ),
        Act::Move(Spot::Left) => Symbol("sf:chevron.left fd:go-previous", "‹"),
        Act::Move(Spot::Right) => Symbol("sf:chevron.right fd:go-next", "›"),
        _ => return None,
    })
}

/// What is on a key that isn't a letter, as on the keyboards of Macs or those of PCs
fn name_of(act: &Act, is_mac: bool) -> &'static str {
    let (mac, pc) = match act {
        Act::Mod(Mod::Shift) => ("⇧", "Shift"),
        Act::Mod(Mod::Ctrl) => ("⌃", "Ctrl"),
        Act::Mod(Mod::Alt) => ("⌥", "Alt"),
        Act::Mod(Mod::Meta) => ("⌘", "Win"),
        Act::Mod(Mod::Third) => ("⌥", "AltGr"),
        Act::Caps => ("⇪", "Caps"),
        Act::Named("Escape") => ("esc", "Esc"),
        Act::Named("Tab") => ("⇥", "Tab"),
        Act::Named("Home") => ("↖", "Home"),
        Act::Named("End") => ("↘", "End"),
        Act::Named("Delete") => ("⌦", "Del"),
        Act::Named("ArrowLeft") => ("◀", "◀"),
        Act::Named("ArrowRight") => ("▶", "▶"),
        Act::Named("ArrowUp") => ("▲", "▲"),
        Act::Named("ArrowDown") => ("▼", "▼"),
        _ => ("", ""),
    };
    if is_mac { mac } else { pc }
}

/// What a screen reader says for what is on a key, as it may only have a sign
pub fn spoken(sign: &str) -> &str {
    match sign {
        "⇧" => tr!("Shift"),
        "⇪" => tr!("Caps Lock"),
        "⌃" => tr!("Control"),
        "⌥" => tr!("Option"),
        "⌘" => tr!("Command"),
        "⌫" => tr!("Delete Backward"),
        "⌦" => tr!("Delete Forward"),
        "↩" => trc!("key", "Return"),
        "⇥" => trc!("key", "Tab"),
        "esc" => trc!("key", "Escape"),
        "⌄" => tr!("Hide Keyboard"),
        "◀" => tr!("Left Arrow"),
        "▶" => tr!("Right Arrow"),
        "▲" => tr!("Up Arrow"),
        "▼" => tr!("Down Arrow"),
        "↖" => trc!("key", "Home"),
        "↘" => trc!("key", "End"),
        "ABC" => tr!("Letters"),
        "123" => tr!("Numbers"),
        "#+=" => tr!("Symbols"),
        sign => sign,
    }
}

/// What a key is for someone who can't see it
fn spoken_key(key: &Key, look: &Look) -> String {
    let word = match &key.act {
        Act::Space => trc!("key", "Space"),
        Act::Globe => tr!("Next Keyboard"),
        Act::Dictate => tr!("Dictate"),
        Act::Tools => tr!("Writing Tools"),
        Act::Page(Page::Emoji) => tr!("Emoji"),
        Act::Page(Page::Track) => tr!("Trackpad"),
        _ => return spoken(&label_of(key, look)).to_owned(),
    };
    word.to_owned()
}

/// The view of a key
pub fn key_view(id: &str, class: &str, name: &str, page: &mut Out, inside: impl FnOnce(&mut Out)) {
    let props = [
        val("class", class),
        val("role", "button"),
        val("aria-label", name),
    ];
    page.put_with("view", id, &props, inside);
}

/// Between the words on keys and the edge
const WORD_EDGE: f64 = 6.0;

/// The word below the symbol of a key, as on a Mac, and how large it can be. `None` if there isn't enough space for it.
pub fn word_of(one: Mod, at: Rect) -> Option<(&'static str, f64)> {
    const LARGEST: f64 = 11.0;
    const SMALLEST: f64 = 8.0;
    /// How wide a letter is, compared with the size of the font
    const LETTER: f64 = 0.6;
    let word = match one {
        Mod::Ctrl => "control",
        Mod::Alt | Mod::Third => "option",
        Mod::Meta => "command",
        Mod::Shift => return None,
    };
    let space = at.w - 2.0 * WORD_EDGE;
    let size = (space / (word.len() as f64 * LETTER)).min(LARGEST).floor();
    (size >= SMALLEST && at.h >= 38.0).then_some((word, size))
}

/// How large a word can be in a key that is so wide
fn size_in(word: &str, width: f64) -> f64 {
    const LETTER: f64 = 0.55;
    const SIDES: f64 = 8.0;
    let size = (width - SIDES) / (word.chars().count().max(1) as f64 * LETTER);
    size.floor().clamp(9.0, 16.0)
}

/// A key that looks like an L upside down. The compositor only has rectangles, so there are four, which each show the edges
/// that they have in common with the whole.
pub fn high_key(
    id: &str,
    (at, arm): (Rect, Arm),
    (skin, name): (&str, &str),
    page: &mut Out,
    content: impl FnOnce(&mut Out),
) {
    /// The line around a key, which goes on around the inner corner
    const LINE: f64 = 1.0;
    /// The lower corner at the left has to fit in.
    const EDGE_OF_ARM: f64 = 10.0;
    /// For shadows
    const AROUND: f64 = 2.0;
    let row = arm.row(at);
    // All are as seen from the upper left corner of the whole.
    let (inner, wide, high) = (arm.wide + LINE, row.w, at.h);
    let rect = |x, y, w, h| Rect { x, y, w, h };
    let whole = rect(0.0, 0.0, wide, high);
    let upper = rect(0.0, 0.0, wide, arm.high);
    let lower = rect(arm.wide, 0.0, at.w, high);
    // Its lower edge belongs to another one, so that colors that change from the top to the bottom look like those next to it.
    let edge = arm.high - EDGE_OF_ARM;
    let left = rect(-AROUND, -AROUND, inner + AROUND, edge + AROUND);
    let under = rect(
        -AROUND,
        edge - LINE,
        inner + AROUND,
        EDGE_OF_ARM + LINE + AROUND,
    );
    let corner = rect(inner, -AROUND, at.w - LINE + AROUND, arm.high + AROUND);
    let below = rect(
        // It begins below the one above it, as `under` does, so that there is no line between them.
        arm.wide - AROUND,
        arm.high - LINE,
        at.w + 2.0 * AROUND,
        high - arm.high + LINE + AROUND,
    );
    let place = Rect {
        w: wide,
        h: high,
        ..row
    };
    let class = format!("{} pointer-events-none", within(place));
    key_view(id, &class, name, page, |page| {
        let mut content = Some(content);
        for (name, seen, shape) in [
            ("under", under, upper),
            ("left", left, whole),
            ("below", below, lower),
            ("corner", corner, whole),
        ] {
            let class = format!("{} overflow-clip", within(seen));
            page.view(&format!("{id}-{name}"), &class, |page| {
                let (x, y) = (shape.x - seen.x, shape.y - seen.y);
                let class = format!("{} {skin}", within(Rect { x, y, ..shape }));
                page.view(&format!("{id}-{name}-in"), &class, |page| {
                    if name != "corner" {
                        return;
                    }
                    // What is on it is in the upper row, as on a real one.
                    let class = "absolute right-0 top-0 flex-row items-center justify-center";
                    let class = format!("{class} w-[{:.1}px] h-[{:.1}px]", at.w, arm.high);
                    page.view(&format!("{id}-on"), &class, |page| {
                        content.take().into_iter().for_each(|content| content(page));
                    });
                });
            });
        }
    });
}

/// A symbol in the upper corner of a key that is closer to the space bar, with its word below
pub fn sign_and_word(
    id: &str,
    sign: &str,
    (word, size): (&str, f64),
    is_right: bool,
    color: &str,
    page: &mut Out,
) {
    let side = if is_right { "items-start" } else { "items-end" };
    let class =
        format!("w-full h-full flex-col justify-between {side} px-[{WORD_EDGE}px] py-[4px]");
    page.view(&format!("{id}-both"), &class, |page| {
        let class = format!("{color} whitespace-nowrap select-none");
        let of_sign = format!("text-[15px] leading-[18px] {class}");
        page.text(&format!("{id}-text"), sign, &of_sign);
        let class = format!("text-[{size}px] leading-[14px] {class}");
        page.text(&format!("{id}-word"), word, &class);
    });
}

fn label_of(key: &Key, look: &Look) -> String {
    let word = match &key.act {
        Act::Type(sign) => return sign.label.clone(),
        Act::Pad(pad) => return pad.label(look.shift != ShiftLook::Off),
        Act::Word(i) => {
            return look
                .words
                .get(*i)
                .map(|w| clean(&w.0, 60))
                .unwrap_or_default();
        }
        Act::Backspace if look.is_forward => "⌦",
        // Large keys have names as on computers.
        _ if !key.label.is_empty() && !matches!(key.act, Act::Space) => key.label,
        Act::Space => look.language,
        Act::Page(Page::Letters) => "ABC",
        Act::Page(Page::Numbers) => "123",
        Act::Page(Page::Symbols) => "#+=",
        Act::Category(i) => look.page.categories().get(*i).map_or("", |c| c.1),
        Act::Shift if look.shift == ShiftLook::Locked => "⇪",
        Act::Shift => "⇧",
        Act::Backspace => "⌫",
        Act::Hide => "⌄",
        Act::Return => match look.enter {
            Enter::Return => "↩",
            Enter::Search => tr!("Search"),
            // Translators: The Enter key of the keyboard on the screen, if it opens an address. It must be short
            Enter::Go => trc!("enter key", "Go"),
            Enter::Send => tr!("Send"),
            // Translators: The Enter key of the keyboard on the screen, if it goes to the next field. It must be short
            Enter::Next => trc!("enter key", "Next"),
            Enter::Done => tr!("Done"),
        },
        act => name_of(act, look.is_mac),
    };
    word.to_owned()
}

fn key(key: &Key, look: &Look) -> Part {
    Part::new("view", format!("key-{}", key.id), |id, page| {
        let act = &key.act;
        let is_pressed = look.pressed.contains(&key.id.as_str());
        let is_chosen = match act {
            Act::Category(i) => *i == look.category,
            Act::Word(i) => look.words.get(*i).is_some_and(|w| w.1),
            _ => false,
        };
        let is_held = match act {
            Act::Shift => look.shift != ShiftLook::Off,
            Act::Caps => look.shift == ShiftLook::Locked,
            Act::Mod(one) => look.mods.get(*one) != Held::Off,
            _ => false,
        };
        let skin = match act {
            Act::Word(_) if is_pressed || is_chosen => "rounded-item bg-control",
            _ if key.is_quiet && (is_pressed || is_chosen) => "rounded-item bg-selected",
            _ if key.is_quiet => "rounded-item",
            // One that does something else than a new line stands out.
            Act::Return if look.enter != Enter::Return => {
                "skin-keyboard-key skin-keyboard-key-special skin-keyboard-key-primary"
            }
            Act::Type(_) | Act::Space | Act::Pad(_) => "skin-keyboard-key",
            // It changes what the others type now, so it looks like them.
            _ if is_held => "skin-keyboard-key",
            _ => "skin-keyboard-key skin-keyboard-key-special",
        };
        let pressed = match act {
            _ if !is_pressed || key.is_quiet => "",
            Act::Return if look.enter != Enter::Return => " skin-keyboard-key-primary-pressed",
            _ => " skin-keyboard-key-pressed",
        };
        let place = within(key.at);
        // As on a real one, the sign with Shift is above the other.
        let has_two = !key.other.is_empty() && key.at.h >= 30.0;
        let way = if has_two { "flex-col" } else { "flex-row" };
        let class = format!(
            "{place} {way} items-center justify-center pointer-events-none {skin}{pressed}"
        );
        let on_it = |page: &mut Out| {
            if look.is_moving {
                return;
            }
            if let Some(Symbol(name, other)) = symbol_of(act) {
                let color = if key.is_quiet {
                    "text-fg-muted"
                } else {
                    "text-fg"
                };
                let props = [
                    val("name", name),
                    val("size", if key.is_quiet { "19" } else { "20" }),
                    val("symbol-theme", ONE_COLOR),
                    val("class", color),
                ];
                page.put_with("icon", &format!("{id}-icon"), &props, |page| {
                    page.text(&format!("{id}-other"), other, &format!("text-lg {color}"));
                });
                return;
            }
            let label = label_of(key, look);
            if let Act::Mod(one) = act
                && look.is_mac
                && let Some(word) = word_of(*one, key.at)
            {
                let is_right = key.id.ends_with("Right");
                return sign_and_word(id, &label, word, is_right, "text-fg", page);
            }
            let count = label.chars().count();
            let is_low = key.at.h < 34.0;
            // Signs of Chinese and Japanese are as wide as they are high.
            let is_wide = label.contains(['（', '〜']);
            let size = match act {
                _ if has_two => "text-[17px] leading-[20px] text-fg",
                Act::Word(_) => "text-[16px] text-fg",
                Act::Pad(_) if count > 3 && is_wide => "text-[11px] text-fg",
                Act::Pad(_) if count > 3 && key.at.w < 62.0 => "text-[13px] text-fg",
                Act::Pad(_) if count > 1 => "text-[18px] text-fg",
                Act::Pad(_) => "text-[22px] text-fg",
                Act::Named(name) if name.starts_with("Arrow") => "text-[11px] text-fg",
                Act::Named(_) | Act::Mod(_) | Act::Caps if count > 1 => "text-[12px] text-fg",
                Act::Type(_) if is_low => "text-[17px] text-fg",
                _ if board_size(key) && count > 1 && !matches!(act, Act::Space) => {
                    "text-[12px] text-fg"
                }
                Act::Type(_) if count == 1 => "text-[22px] text-fg",
                Act::Type(_) => "text-[17px] text-fg",
                Act::Category(_) => "text-[18px] text-fg",
                Act::Space => "text-[14px] text-fg-muted",
                Act::Return if look.enter != Enter::Return => {
                    &format!("text-[{}px] text-on-accent", size_in(&label, key.at.w))
                }
                Act::Shift | Act::Backspace | Act::Return => "text-[20px] text-fg",
                Act::Hide => "text-[24px] text-fg-muted",
                _ => "text-[15px] text-fg",
            };
            if has_two {
                let class =
                    "text-[13px] leading-[16px] text-fg-muted whitespace-nowrap select-none";
                page.text(&format!("{id}-over"), &key.other, class);
            }
            if !label.is_empty() {
                let class = format!("{size} whitespace-nowrap select-none");
                page.text(&format!("{id}-text"), &label, &class);
            }
        };
        let name = spoken_key(key, look);
        match key.arm {
            Some(arm) => {
                let skin = format!("{skin}{pressed}");
                high_key(id, (key.at, arm), (&skin, &name), page, on_it)
            }
            None => key_view(id, &class, &name, page, on_it),
        }
    })
}

/// What is around the key that someone is at with a controller, as around everything else then
pub fn ring(at: Rect) -> Part {
    const GAP: f64 = 3.0;
    let at = Rect {
        x: at.x - GAP,
        y: at.y - GAP,
        w: at.w + 2.0 * GAP,
        h: at.h + 2.0 * GAP,
    };
    Part::new("view", "ring", move |id, page| {
        let class = format!(
            "{} pointer-events-none rounded-item skin-controller-focus",
            within(at)
        );
        page.view(id, &class, |_| ());
    })
}

/// It is one of those of a computer, which have names on them instead of signs.
fn board_size(key: &Key) -> bool {
    !key.label.is_empty()
}

/// The emoji and so on, in a view that keeps the focus where the text goes
pub fn grid(board: &Board, page: Page, category: usize, stickers: &[String]) -> Option<Part> {
    let mut at = board.grid?;
    at.x += board.x;
    let place = format!("{} pointer-events-auto", within(at));
    if page == Page::Track {
        return Some(Part::new("view", "track", |id, out| {
            let class = format!("{place} rounded-control skin-keyboard-key");
            out.put("view", id, &track::props(class));
        }));
    }
    if page == Page::Stickers {
        return Some(crate::stickers::grid(&place, stickers));
    }
    let (category, _) = page.categories().get(category)?;
    let is_sideways = page == Page::Emoji;
    Some(Part::new("view", "emoji", |id, page| {
        let props = [val("class", place), flag("focus-over")];
        page.put_with("view", id, &props, |page| {
            let mut props = vec![
                val("size", "44"),
                flag("picks"),
                val("class", "w-full h-full"),
            ];
            // All emoji are next to each other, so what it begins with doesn't change. `.navigate` goes elsewhere.
            props.extend(match is_sideways {
                true => [val("category", "recent"), val("sideways", SIDEWAYS)],
                false => [val("category", *category), Prop::remove("sideways")],
            });
            page.put("character-view", "characters", &props);
        });
    }))
}

/// The letter above the finger that is on it
pub fn preview(id: &str, key: &Key, label: &str, board: &Board, screen: (f64, f64)) -> Part {
    let wide = (key.at.w + WIDER).max(PREVIEW.0);
    let x = board.x + key.at.x + (key.at.w - wide) / 2.0;
    let at = Rect {
        x: x.min(screen.0 - EDGE - wide).max(EDGE),
        y: board.y + key.at.y - ABOVE - PREVIEW.1,
        w: wide,
        h: PREVIEW.1,
    };
    Part::new("view", id, |id, page| {
        let place = within(at);
        let class = format!(
            "{place} flex-row items-center justify-center pointer-events-none skin-keyboard-preview"
        );
        page.view(id, &class, |page| {
            let class = "text-[32px] text-fg whitespace-nowrap select-none";
            page.text(&format!("{id}-text"), label, class);
        });
    })
}

/// Where a finger has been that draws a word, as dots that get smaller
pub fn trail(path: &[(f64, f64)], board: &Board) -> Part {
    const DOTS: usize = 22;
    Part::new("view", "trail", |id, page| {
        page.view(id, "absolute inset-0 pointer-events-none", |page| {
            for (i, (x, y)) in path.iter().rev().take(DOTS).enumerate() {
                let size = 9.0 * (1.0 - i as f64 / DOTS as f64) + 2.0;
                let at = Rect {
                    x: board.x + x - size / 2.0,
                    y: board.y + y - size / 2.0,
                    w: size,
                    h: size,
                };
                let class = format!("{} rounded-full bg-accent", within(at));
                page.view(&format!("{id}-{i}"), &class, |_| ());
            }
        });
    })
}

/// How large the cells of one with so many are, on that screen
fn cell(count: usize, is_list: bool, screen: f64) -> (f64, f64) {
    match is_list {
        true => LINE,
        false => {
            let most = (screen - 2.0 * (EDGE + PADDING)) / count.max(1) as f64;
            (CELL.0.min(most), CELL.1)
        }
    }
}

impl Popup {
    /// One above a key, with the first item right above it if there is space
    pub fn new(
        key: &Key,
        items: Vec<String>,
        is_list: bool,
        board: &Board,
        screen: (f64, f64),
    ) -> Self {
        let (w, h) = cell(items.len(), is_list, screen.0);
        let (wide, high) = match is_list {
            true => (w, h * items.len() as f64),
            false => (w * items.len() as f64, h),
        };
        let (wide, high) = (wide + 2.0 * PADDING, high + 2.0 * PADDING);
        let middle = board.x + key.at.x + key.at.w / 2.0;
        let x = middle - w.min(CELL.0) / 2.0 - PADDING;
        let at = Rect {
            x: x.min(screen.0 - EDGE - wide).max(EDGE),
            y: (board.y + key.at.y - ABOVE - high).max(EDGE),
            w: wide,
            h: high,
        };
        let mut popup = Self {
            at,
            items,
            chosen: None,
            is_list,
        };
        if !is_list {
            popup.choose(middle, at.y);
        }
        popup
    }

    /// The finger is there on the screen. It doesn't have to be on the letters, which are above it.
    pub fn choose(&mut self, x: f64, y: f64) {
        let count = self.items.len();
        let (along, start, size) = match self.is_list {
            true => (y, self.at.y, self.at.h),
            false => (x, self.at.x, self.at.w),
        };
        let part = (along - start - PADDING) / ((size - 2.0 * PADDING) / count as f64);
        // In a list, one that is still on its key has chosen nothing.
        let is_in = !self.is_list || part < count as f64;
        let index = (part.max(0.0) as usize).min(count.saturating_sub(1));
        self.chosen = is_in.then_some(index);
    }

    /// `stays` is for a list that doesn't need the finger that has opened it any more.
    pub fn part(&self, id: &str, stays: bool) -> Part {
        let way = if self.is_list { "flex-col" } else { "flex-row" };
        Part::new("view", id, |id, page| {
            let place = within(self.at);
            let events = if stays {
                "pointer-events-auto"
            } else {
                "pointer-events-none"
            };
            let class = format!("{place} {way} p-[{PADDING}px] {events} skin-keyboard-preview");
            page.view(id, &class, |page| {
                for (i, item) in self.items.iter().enumerate() {
                    let is_chosen = self.chosen == Some(i);
                    let (back, color) = match is_chosen {
                        true => ("bg-accent", "text-on-accent"),
                        false => ("", "text-fg"),
                    };
                    let (align, size) = match self.is_list {
                        true => ("w-full px-3", "text-base"),
                        false => ("h-full justify-center", "text-[24px]"),
                    };
                    let class =
                        format!("flex-1 {align} flex-row items-center rounded-control {back}");
                    let text = format!("{size} {color} whitespace-nowrap select-none");
                    let mut props = vec![val("class", class)];
                    if stays {
                        props.push(val("events", "click"));
                    }
                    page.put_with("view", &format!("{id}-{i}"), &props, |page| {
                        page.text(&format!("{id}-{i}-text"), &clean(item, 40), &text);
                    });
                }
            });
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_fit_in_narrow_keys() {
        assert_eq!((size_in("Search", 80.0), size_in("Go", 40.0)), (16.0, 16.0));
        assert_eq!(size_in("Search", 54.0), 13.0);
    }
    use crate::board::tests::wants;

    const SCREEN: (f64, f64) = (390.0, 844.0);

    fn items(count: usize) -> Vec<String> {
        (0..count).map(|i| i.to_string()).collect()
    }

    #[test]
    fn popups_stay_on_the_screen() {
        for width in [320.0, 390.0, 1024.0] {
            let board = Board::new(&wants(width, "en"));
            for key in &board.keys {
                for (count, is_list) in [(1, false), (10, false), (4, true)] {
                    let popup = Popup::new(key, items(count), is_list, &board, (width, 844.0));
                    let at = popup.at;
                    assert!(at.x >= 0.0 && at.x + at.w <= width && at.y >= 0.0, "{at:?}");
                    assert!(at.y + at.h <= board.y + key.at.y, "{at:?}");
                }
            }
        }
    }

    #[test]
    fn sliding_chooses() {
        let board = Board::new(&wants(390.0, "en"));
        let key = board.keys[2].clone();
        let mut popup = Popup::new(&key, items(5), false, &board, SCREEN);
        // The first one is right above the finger.
        assert_eq!(popup.chosen, Some(0));
        let x = key.at.x + key.at.w / 2.0;
        popup.choose(x + 85.0, 700.0);
        assert_eq!(popup.chosen, Some(2));
        popup.choose(x + 900.0, 100.0);
        assert_eq!(popup.chosen, Some(4));
        popup.choose(0.0, 800.0);
        assert_eq!(popup.chosen, Some(0));

        let key = board.find("globe").unwrap();
        let mut popup = Popup::new(key, items(3), true, &board, SCREEN);
        assert_eq!(popup.chosen, None);
        popup.choose(50.0, popup.at.y + PADDING + 1.5 * LINE.1);
        assert_eq!(popup.chosen, Some(1));
        popup.choose(50.0, 840.0);
        assert_eq!(popup.chosen, None);
    }
}
