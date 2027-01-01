//! What it looks like on a phone: a large clock until someone swipes up, and then keys of our own, as nothing else can be
//! in front of a lock. What is typed on them stays in this program.

use std::time::{Duration, Instant};

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::tr;

use crate::draw::{asked, avatar, end, message, note_card, other_ways, pattern, people};
use crate::layouts::{self, Layout};
use crate::people::Person;
use crate::talk::Secret;
use crate::ways::Way;
use crate::{Mode, Screen};

/// How far a finger has to go up, or not at all, which is a tap
pub const UP: f64 = 50.0;
pub const TAP: f64 = 8.0;

/// How long a key is held until there is what is similar to it
const HOLD: Duration = Duration::from_millis(400);

/// Nobody has a longer one. There is space for all of it from the start, so that no copies stay behind when it grows.
const LONGEST: usize = 512;

/// Wider than that, and thumbs would have to go too far.
const WIDEST: f64 = 700.0;
/// How high a row is, with what is around its keys, and on a phone that lies on its side
const ROW: f64 = 52.0;
const LOW_ROW: f64 = 40.0;
/// The same for the large keys with digits
const PAD: (f64, f64) = (96.0, 84.0);
const LOW_PAD: (f64, f64) = (84.0, 54.0);
/// A screen that is lower than that has no space for more than the keys and what is typed.
const LOW: f64 = 560.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Board {
    Letters,
    Signs,
    /// Only digits, which are large
    Digits,
}

impl Board {
    /// In the IDs of its keys. Someone can press one while the keys are being changed, and means the one that they saw.
    fn code(self) -> char {
        match self {
            Self::Letters => 'l',
            Self::Signs => 's',
            Self::Digits => 'd',
        }
    }

    fn of_code(code: char) -> Option<Self> {
        let all = [Self::Letters, Self::Signs, Self::Digits];
        all.into_iter().find(|b| b.code() == code)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Type(char),
    /// It takes the place of the last one.
    Instead(char),
    Shift,
    Backspace,
    Enter,
    To(Board),
    /// The next language
    Globe,
    /// There is no key, only space.
    Nothing,
}

/// How wide a key is, compared with a letter, and what it does
type Key = (f64, Act);

/// A letter that was typed last, with a finger that may still be on its key
struct Held {
    id: String,
    others: Vec<char>,
    /// When the others are shown. After that, they stay until something else is pressed.
    at: Option<Instant>,
}

/// The keys, and what was typed with them
pub struct Keys {
    pub typed: Secret,
    held: Option<Held>,
    pub board: Board,
    /// It is for a PIN, which has nothing but digits.
    pub is_pin: bool,
    is_large: bool,
    layouts: Vec<&'static Layout>,
    layout: usize,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            typed: empty(),
            held: None,
            board: Board::Letters,
            is_pin: false,
            is_large: false,
            layouts: vec![&layouts::languages()[0]],
            layout: 0,
        }
    }
}

fn empty() -> Secret {
    Secret::new(String::with_capacity(LONGEST))
}

impl Keys {
    /// Those of the setting of the keyboard on the screen
    pub fn set_layouts(&mut self, setting: &str) {
        let guess = || layouts::guess(&layouts::of_keyboards(), &layouts::language());
        self.layouts = layouts::with_latin(layouts::parse(setting).unwrap_or_else(guess));
        self.layout = 0;
    }

    pub fn insert(&mut self, text: &str) {
        let is_fine = |c: &char| !c.is_control();
        for c in text.chars().filter(is_fine) {
            if self.typed.len() + c.len_utf8() <= LONGEST {
                self.typed.push(c);
            }
        }
    }

    pub fn take(&mut self) -> Secret {
        (self.is_large, self.held) = (false, None);
        std::mem::replace(&mut self.typed, empty())
    }

    /// A finger is on a key that has typed a letter. If it stays there, others can be chosen instead of that.
    pub fn press(&mut self, id: &str, now: Instant) {
        // Keys with only digits are for those who have only digits.
        let typed = self.typed.chars().next_back();
        let typed = typed.filter(|_| self.board != Board::Digits);
        let others = typed.map(|c| self.layouts[self.layout].variants(c));
        self.held = others.filter(|o| !o.is_empty()).map(|others| Held {
            id: id.to_owned(),
            others,
            at: Some(now + HOLD),
        });
    }

    /// The finger is gone. What is shown already stays, so that one can choose something.
    pub fn lift(&mut self, id: &str) {
        self.held.take_if(|h| h.at.is_some() && h.id == id);
    }

    /// When the others are shown, if that is still to come
    pub fn due(&self) -> Option<Instant> {
        self.held.as_ref()?.at
    }

    /// Show them, if the finger has been there for long enough.
    pub fn wait(&mut self, now: Instant) {
        if let Some(held) = &mut self.held {
            held.at.take_if(|at| *at <= now);
        }
    }

    /// What can be chosen instead of the last letter
    fn others(&self) -> &[char] {
        let held = self.held.as_ref().filter(|h| h.at.is_none());
        held.map_or(&[], |h| &h.others)
    }

    /// Change the keys, or what is typed. Entering it is up to the caller.
    pub fn act(&mut self, act: Act) {
        self.held = None;
        match act {
            Act::Instead(c) => {
                self.typed.pop();
                self.insert(c.encode_utf8(&mut [0; 4]));
            }
            Act::Type(c) => {
                let c = match self.is_large {
                    true => self.layouts[self.layout].with_shift(c),
                    false => c,
                };
                self.insert(c.encode_utf8(&mut [0; 4]));
                self.is_large = false;
            }
            Act::Shift => self.is_large = !self.is_large,
            Act::Backspace => drop(self.typed.pop()),
            Act::To(board) => (self.board, self.is_large) = (board, false),
            Act::Globe => self.layout = (self.layout + 1) % self.layouts.len(),
            Act::Enter | Act::Nothing => {}
        }
    }

    /// What a key does, by its ID
    pub fn find(&self, id: &str) -> Option<Act> {
        if let Some(place) = id.strip_prefix("key-other-") {
            let others = self.others();
            return others
                .get(place.parse::<usize>().ok()?)
                .map(|c| Act::Instead(*c));
        }
        let mut parts = id.strip_prefix("key-")?.split('-');
        let board = Board::of_code(parts.next()?.chars().next()?)?;
        let layout = parts.next()?.parse().ok()?;
        let place: usize = parts.next()?.parse().ok()?;
        let rows = self.rows(board, layout)?;
        rows.into_iter().flatten().nth(place).map(|(_, act)| act)
    }

    fn rows(&self, board: Board, layout: usize) -> Option<Vec<Vec<Key>>> {
        let signs = |all: &str| -> Vec<Key> { all.chars().map(|c| (1.0, Act::Type(c))).collect() };
        let mut rows = match board {
            Board::Digits => {
                let mut rows: Vec<_> = ["123", "456", "789"].map(signs).into();
                let other = match self.is_pin {
                    true => Act::Nothing,
                    false => Act::To(Board::Letters),
                };
                rows.push(vec![
                    (1.0, other),
                    (1.0, Act::Type('0')),
                    (1.0, Act::Backspace),
                ]);
                return Some(rows);
            }
            Board::Letters => {
                let letters = self.layouts.get(layout)?.rows;
                let mut rows = vec![signs("1234567890")];
                rows.extend(letters.iter().map(|r| signs(r)));
                let last = rows.last_mut()?;
                if self.layouts[layout].has_shift {
                    last.insert(0, (1.5, Act::Shift));
                }
                last.push((1.5, Act::Backspace));
                rows
            }
            Board::Signs => {
                let mut last = signs(".,?!'");
                last.iter_mut().for_each(|k| k.0 = 1.4);
                last.push((1.5, Act::Backspace));
                vec![
                    signs("-/:;()$&@\""),
                    signs("[]{}#%^*+="),
                    signs("_\\|~<>`€£¥"),
                    last,
                ]
            }
        };
        let mut bottom = match board {
            Board::Letters => vec![(1.4, Act::To(Board::Signs)), (1.4, Act::To(Board::Digits))],
            _ => vec![(1.4, Act::To(Board::Letters))],
        };
        if board == Board::Letters && self.layouts.len() > 1 {
            bottom.push((1.2, Act::Globe));
        }
        let taken: f64 = bottom.iter().map(|k| k.0).sum();
        bottom.push((10.0 - taken - 1.8, Act::Type(' ')));
        bottom.push((1.8, Act::Enter));
        rows.push(bottom);
        Some(rows)
    }

    fn label(&self, act: Act) -> String {
        match act {
            Act::Type(' ') => self.layouts[self.layout].name.to_owned(),
            Act::Type(c) if self.is_large => {
                layouts::label(self.layouts[self.layout].with_shift(c))
            }
            Act::Type(c) | Act::Instead(c) => layouts::label(c),
            Act::Shift => "⇧".to_owned(),
            Act::Backspace => "⌫".to_owned(),
            Act::Enter => "↩".to_owned(),
            Act::To(Board::Letters) => "ABC".to_owned(),
            Act::To(Board::Signs) => "#+=".to_owned(),
            Act::To(Board::Digits) => "123".to_owned(),
            Act::Globe => "🌐".to_owned(),
            Act::Nothing => String::new(),
        }
    }
}

/// The colors that fit the wallpaper
struct Ink {
    text: &'static str,
    faint: &'static str,
    /// Of keys, and those that don't type something
    key: &'static str,
    other: &'static str,
}

fn ink(screen: &Screen) -> Ink {
    match screen.is_bright {
        true => Ink {
            text: "text-zinc-900",
            faint: "text-zinc-700",
            key: "bg-white/60",
            other: "bg-white/30",
        },
        false => Ink {
            text: "text-white",
            faint: "text-white/70",
            key: "bg-white/25",
            other: "bg-white/10",
        },
    }
}

/// Everything besides the wallpaper
pub fn all(screen: &Screen) -> Vec<Part> {
    let n = screen.number;
    let ink = ink(screen);
    let is_low = screen.area.1 > 0.0 && screen.area.1 < LOW;
    if !screen.is_up {
        let hint = Part::new("view", format!("hint-{n}"), |id, page| {
            page.view(id, "w-full pb-8 flex-row justify-center", |page| {
                let class = format!("text-[15px] font-medium {}", ink.faint);
                page.text("hint-text", tr!("Swipe up to unlock"), &class);
            });
        });
        // It is on top of everything, so it doesn't matter where one swipes.
        let lift = Part::new("view", format!("lift-{n}"), |id, page| {
            let props = [
                val("class", "absolute left-0 top-0 w-full h-full"),
                val(
                    "events",
                    "pointerdown, pointermove, pointerup, pointercancel",
                ),
                val("touch-action", "none"),
            ];
            page.put("view", id, &props);
        });
        return vec![clock(screen, n, true, &ink), space(n), hint, lift];
    }
    let mut parts = Vec::new();
    let has_keys = screen.asks_who()
        || screen.person.is_some() && !screen.is_ready && screen.way != Way::Pattern;
    let is_greeter = matches!(screen.mode, Mode::Greeter);
    let buttons = |class: &'static str| {
        Part::new("view", format!("end-{n}"), move |id, page| {
            end(screen, id, class, page)
        })
    };
    if (is_greeter || screen.wants_keys) && has_keys {
        // The keys are where they would be.
        parts.push(buttons(
            "w-full shrink-0 flex-row items-center px-3 pt-3 gap-2",
        ));
    }
    if !is_low {
        parts.push(clock(screen, n, false, &ink));
    }
    parts.push(match &screen.person {
        Some(person) => Part::new("view", format!("person-{n}"), |id, page| {
            page.view(id, "flex-col items-center gap-3", |page| {
                one(screen, person, is_low, &ink, page);
            });
        }),
        None if screen.asks_who() => Part::new("view", format!("people-{n}"), |id, page| {
            page.view(id, "flex-col items-center gap-3", |page| {
                let class = format!("text-lg font-semibold {}", ink.text);
                page.text("who-title", tr!("Log In"), &class);
                field(screen, tr!("User name"), false, &ink, page);
            });
        }),
        None => Part::new("view", format!("people-{n}"), |id, page| {
            people(screen, id, (ink.text, ink.faint), page)
        }),
    });
    parts.push(space(n));
    if has_keys {
        parts.push(Part::new("view", format!("keys-{n}"), |id, page| {
            keys(screen, id, is_low, &ink, page)
        }));
    } else if is_greeter {
        parts.push(buttons(
            "w-full shrink-0 flex-row flex-wrap items-center justify-end px-4 pb-8 gap-2",
        ));
    }
    parts
}

/// What is on a phone while one logs in on another screen. Whoever swipes up goes on here.
pub fn side(screen: &Screen, id: &str, page: &mut Page) {
    let ink = ink(screen);
    let class =
        "absolute dir-auto left-0 top-0 w-full h-full flex-col items-center pointer-events-none";
    page.view(&format!("{id}-in"), class, |page| {
        time(
            screen,
            &format!("{id}-clock"),
            &format!("{id}-"),
            true,
            &ink,
            page,
        );
        page.view(&format!("{id}-space"), "flex-1", |_| ());
        let class = "w-full pb-8 flex-row justify-center";
        page.view(&format!("{id}-hint"), class, |page| {
            let class = format!("text-[15px] font-medium {}", ink.faint);
            page.text(
                &format!("{id}-hint-text"),
                tr!("Swipe up to unlock"),
                &class,
            );
        });
    });
}

fn space(n: u64) -> Part {
    Part::new("view", format!("space-{n}"), |id, page| {
        page.view(id, "flex-1", |_| ())
    })
}

fn clock(screen: &Screen, n: u64, is_alone: bool, ink: &Ink) -> Part {
    Part::new("view", format!("clock-{n}"), |id, page| {
        time(screen, id, "", is_alone, ink, page);
    })
}

/// The IDs of the texts begin with `before`.
fn time(screen: &Screen, id: &str, before: &str, is_alone: bool, ink: &Ink, page: &mut Page) {
    let now = jiff::Zoned::now();
    let show = |format: &str| byo_kit::formats::time(&now, format);
    let (day, time) = (show("%A, %-d %B"), show("%H:%M"));
    let (place, size) = match is_alone {
        // “10:30 PM” needs more space.
        true if time.chars().count() > 5 => ("mt-[12vh]", "text-[68px]"),
        true => ("mt-[12vh]", "text-[104px]"),
        false => ("mt-12", "text-[44px]"),
    };
    let class = format!("flex-col items-center {place} mb-5 shrink-0");
    page.view(id, &class, |page| {
        let class = format!("text-lg font-medium {}", ink.text);
        page.text(&format!("{before}day"), &day, &class);
        let class = format!("{size} leading-none font-semibold {}", ink.text);
        page.text(&format!("{before}time"), &time, &class);
        note_card(screen, &format!("{before}note"), page);
    });
}

fn one(screen: &Screen, person: &Person, is_low: bool, ink: &Ink, page: &mut Page) {
    if !is_low {
        avatar(screen, person, "face", 72, page);
    }
    let class = format!("text-lg font-semibold {}", ink.text);
    page.text("name", &person.name, &class);
    if screen.is_ready {
        let label = match screen.mode {
            Mode::Greeter => tr!("Log In"),
            Mode::Lock => tr!("Unlock"),
        };
        let props = [val("label", label), val("variant", "primary")];
        page.put("button", &format!("ready-{}", screen.field), &props);
    } else if screen.way == Way::Pattern {
        pattern(screen, page);
    } else {
        let (hint, is_secret) = asked(screen);
        field(screen, hint, is_secret, ink, page);
    }
    let class = "min-h-6 px-6 flex-row items-center justify-center";
    message(screen, class, (ink.text, ink.faint), page);
    other_ways(screen, page);
}

/// What was typed. Of a password, others only get to know how long it is.
fn field(screen: &Screen, hint: &str, is_secret: bool, ink: &Ink, page: &mut Page) {
    let typed = &screen.keys.typed;
    let faint = if screen.is_busy { "opacity-50" } else { "" };
    let mut props = vec![
        val(
            "class",
            format!(
                "h-11 w-64 px-4 flex-row items-center justify-center overflow-clip rounded-full {} {faint}",
                ink.key
            ),
        ),
        // There can be real keys, too.
        val("events", "textinput, keydown"),
        flag("focusable"),
        flag("autofocus"),
    ];
    if is_secret {
        props.push(val("input-purpose", "password"));
    }
    page.put_with("view", &format!("typed-{}", screen.field), &props, |page| {
        let (text, class) = match typed.chars().count() {
            0 => (hint.to_owned(), format!("text-[16px] {}", ink.faint)),
            // More don't fit.
            count if is_secret => (
                "•".repeat(count.min(20)),
                format!("text-[20px] {}", ink.text),
            ),
            _ => (
                typed.as_str().to_owned(),
                format!("text-[16px] {}", ink.text),
            ),
        };
        page.text("typed-text", &text, &format!("{class} whitespace-nowrap"));
    });
}

fn keys(screen: &Screen, id: &str, is_low: bool, ink: &Ink, page: &mut Page) {
    let keys = &screen.keys;
    let (board, layout) = (keys.board, keys.layout);
    let rows = keys.rows(board, layout).unwrap_or_default();
    let is_pad = board == Board::Digits;
    let width = match screen.area.0 {
        0.0 => 390.0,
        width => width.min(WIDEST),
    };
    let props = [
        val(
            "class",
            "w-full shrink-0 flex-col items-center pt-2 pb-8 select-none",
        ),
        // Someone who types fast has the next finger there before the last one is gone.
        val("touch-action", "none"),
        flag("focus-over"),
    ];
    let has_keys = |page: &mut Page| {
        let others = keys.others();
        if !others.is_empty() {
            // Right above the keys, in front of whatever is there
            let props = [
                val(
                    "class",
                    "absolute left-0 top-0 w-full flex-row justify-center",
                ),
                val("translate-y", format!("-{ROW}")),
                val("order", "1"),
            ];
            page.put_with("view", "others", &props, |page| {
                let most = (width - 6.0) / others.len() as f64;
                for (i, c) in others.iter().enumerate() {
                    let act = Act::Instead(*c);
                    let size = (most.min(44.0), ROW);
                    key(
                        &format!("key-other-{i}"),
                        &keys.label(act),
                        act,
                        size,
                        false,
                        ink,
                        page,
                    );
                }
            });
        }
        let mut place = 0;
        for (i, row) in rows.iter().enumerate() {
            // All letters are as wide as in the longest row.
            let count = |row: &[Key]| row.iter().map(|k| k.0).sum::<f64>();
            let most = rows.iter().map(|r| count(r)).fold(10.0, f64::max);
            let (unit, high) = match (is_pad, is_low) {
                (true, true) => LOW_PAD,
                (true, false) => PAD,
                (false, true) => ((width - 6.0) / most, LOW_ROW),
                (false, false) => ((width - 6.0) / most, ROW),
            };
            page.view(&format!("key-row-{i}"), "flex-row justify-center", |page| {
                for (wide, act) in row {
                    let name = format!("key-{}-{layout}-{place}", board.code());
                    let size = (unit * wide, high);
                    key(&name, &keys.label(*act), *act, size, is_pad, ink, page);
                    place += 1;
                }
            });
        }
        if is_pad {
            // It has no key for that.
            let class =
                "mt-2 h-11 w-64 flex-row items-center justify-center rounded-full bg-accent";
            page.press("enter", class, |page| {
                let label = match screen.mode {
                    Mode::Greeter => tr!("Log In"),
                    Mode::Lock => tr!("Unlock"),
                };
                page.text(
                    "enter-text",
                    label,
                    "text-[16px] font-medium text-on-accent",
                );
            });
        }
    };
    page.put_with("view", id, &props, has_keys);
}

fn key(
    id: &str,
    label: &str,
    act: Act,
    (wide, high): (f64, f64),
    is_pad: bool,
    ink: &Ink,
    page: &mut Page,
) {
    let props = [
        // What is around it belongs to it as well.
        val(
            "class",
            format!("w-[{wide:.1}px] h-[{high:.0}px] flex-row items-center justify-center"),
        ),
        val("events", "pointerdown, pointerup, pointercancel"),
    ];
    if act == Act::Nothing {
        return page.view(id, &format!("w-[{wide:.1}px] h-[{high:.0}px]"), |_| ());
    }
    let is_plain = matches!(act, Act::Type(_));
    let (color, text) = match act {
        Act::Enter | Act::Instead(_) => ("bg-accent", "text-on-accent"),
        _ if is_plain => (ink.key, ink.text),
        _ => (ink.other, ink.text),
    };
    let look = match is_pad {
        true => {
            let round = high - 10.0;
            format!("w-[{round:.0}px] h-[{round:.0}px] rounded-full")
        }
        false => format!(
            "w-[{:.1}px] h-[{:.0}px] rounded-lg",
            (wide - 6.0).max(1.0),
            high - 8.0
        ),
    };
    let size = match act {
        Act::Type(' ') => "text-[13px]",
        Act::Type(_) if is_pad => "text-[32px]",
        Act::Type(_) | Act::Instead(_) => "text-[22px]",
        Act::To(_) => "text-[15px]",
        _ => "text-[20px]",
    };
    page.put_with("view", id, &props, |page| {
        let class =
            format!("{look} {color} flex-row items-center justify-center pointer-events-none");
        page.view(&format!("{id}-in"), &class, |page| {
            let class = format!("{size} {text} whitespace-nowrap");
            page.text(&format!("{id}-text"), label, &class);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_can_be_found() {
        let mut keys = Keys::default();
        keys.set_layouts("de\nsv");
        for board in [Board::Letters, Board::Signs, Board::Digits] {
            for layout in 0..2 {
                let rows = keys.rows(board, layout).unwrap();
                let all: Vec<Act> = rows.into_iter().flatten().map(|k| k.1).collect();
                for (i, act) in all.iter().enumerate() {
                    let id = format!("key-{}-{layout}-{i}", board.code());
                    assert_eq!(keys.find(&id), Some(*act));
                }
                assert_eq!(
                    keys.find(&format!("key-{}-{layout}-99", board.code())),
                    None
                );
            }
        }
        assert_eq!(keys.find("key-other-0"), None);
        assert_eq!(keys.find("key-l-7-0"), None);
        assert_eq!(keys.find("key-"), None);
        assert_eq!(keys.find("key-row-0"), None);
    }

    #[test]
    fn all_of_ascii_can_be_typed() {
        let keys = Keys::default();
        let boards = [Board::Letters, Board::Signs].map(|b| keys.rows(b, 0).unwrap());
        let all: Vec<Act> = boards
            .into_iter()
            .flatten()
            .flatten()
            .map(|k| k.1)
            .collect();
        for c in ' '..='~' {
            let small = c.to_ascii_lowercase();
            assert!(all.contains(&Act::Type(small)), "{c}");
        }
    }

    #[test]
    fn typing() {
        let mut keys = Keys::default();
        let acts = [
            Act::Shift,
            Act::Type('a'),
            Act::Type('b'),
            Act::Type('c'),
            Act::Backspace,
            Act::To(Board::Digits),
            Act::Type('1'),
        ];
        acts.into_iter().for_each(|a| keys.act(a));
        assert_eq!(*keys.typed, "Ab1");
        assert_eq!(*keys.take(), "Ab1");
        assert!(keys.typed.is_empty());
        keys.insert(&"x".repeat(LONGEST + 1));
        assert_eq!(keys.typed.len(), LONGEST);
    }
}
