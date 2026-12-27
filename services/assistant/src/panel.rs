//! What is next to the text while it is worked on. It isn't modal: one can go on with everything else.

use byo::Prop;
use byo_kit::diff::{self, Kind};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts};

use crate::prompts::Action;

const WIDTH: f64 = 500.0;
const HIGHEST: f64 = 420.0;

/// If there is that much space below the text, it is there.
const ENOUGH: f64 = 300.0;

/// How close to the edges of the screen it may be, and to the text
const EDGE: f64 = 8.0;
const GAP: f64 = 6.0;

/// What is above and below the text in it
const AROUND: f64 = 104.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub height: f64,
}

/// What it shows now
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    /// Someone says what should be different, and has written this so far.
    Wish(String),
    /// The answer isn't complete, or hasn't begun yet.
    Working(String),
    Done(String),
    Failed(String),
}

pub struct Look<'a> {
    pub action: Action,
    /// Who does it, and where
    pub who: &'a str,
    /// The text that it is about
    pub text: &'a str,
    pub shown: &'a Shown,
    pub can_replace: bool,
    pub can_insert: bool,
}

/// The name, the label, and whether it is the default one
pub type Button = (&'static str, &'static str, bool);

impl Look<'_> {
    /// Nothing was wrong.
    fn is_same(&self) -> bool {
        self.action.shows_changes()
            && matches!(self.shown, Shown::Done(new) if new.trim() == self.text.trim())
    }

    /// Those at the left, and at the right, where the default one is the last
    pub fn buttons(&self) -> (Vec<Button>, Vec<Button>) {
        let cancel = ("cancel", "Cancel", false);
        let again = ("again", "Try Again", false);
        match self.shown {
            Shown::Wish(_) => (vec![], vec![cancel, ("go", "Continue", true)]),
            Shown::Working(_) => (vec![], vec![cancel]),
            Shown::Failed(_) => (vec![], vec![cancel, ("again", "Try Again", true)]),
            Shown::Done(_) if self.is_same() => (vec![again], vec![("cancel", "Close", true)]),
            Shown::Done(_) => {
                let insert = ("insert", "Insert Below", false);
                let replace = ("replace", "Replace", false);
                let copy = ("copy", "Copy", false);
                let mut right = vec![cancel];
                let mut left = vec![again];
                // A summary usually isn't for replacing what it is about.
                let mut can = match self.action.replaces() {
                    true => vec![(insert, self.can_insert), (replace, self.can_replace)],
                    false => vec![(replace, self.can_replace), (insert, self.can_insert)],
                };
                can.retain(|(_, can)| *can);
                match can.is_empty() {
                    true => right.push(copy),
                    false => left.insert(0, copy),
                }
                right.extend(can.into_iter().map(|(button, _)| button));
                if let Some(last) = right.last_mut() {
                    last.2 = true;
                }
                (left, right)
            }
        }
    }

    /// What Enter does
    pub fn default(&self) -> Option<&'static str> {
        let (_, right) = self.buttons();
        right.into_iter().find(|b| b.2).map(|b| b.0)
    }
}

/// The classes for where it is, and how high the text in it can be
fn place(anchor: Option<Rect>, (width, height): (f64, f64)) -> (String, f64) {
    let own = WIDTH.min(width - 2.0 * EDGE);
    let x = anchor.map_or((width - own) / 2.0, |a| a.x);
    let x = x.min(width - EDGE - own).max(EDGE);
    let (side, space) = match anchor {
        None => (format!("top-[{:.0}px]", height / 4.0), height * 0.75 - EDGE),
        Some(anchor) => {
            // The end of a long text can be outside.
            let y = anchor.y.clamp(0.0, (height - anchor.height).max(0.0));
            let anchor = Rect { y, ..anchor };
            let top = anchor.y + anchor.height + GAP;
            let below = height - EDGE - top;
            let above = anchor.y - GAP - EDGE;
            match below >= ENOUGH || below >= above {
                true => (format!("top-[{:.0}px]", top.max(EDGE)), below),
                false => (format!("bottom-[{:.0}px]", height - anchor.y + GAP), above),
            }
        }
    };
    let most = (space.min(HIGHEST) - AROUND).max(80.0);
    (format!("left-[{x:.0}px] w-[{own:.0}px] {side}"), most)
}

/// What was there and what is there now, with styles for both
fn changes(old: &str, new: &str) -> [Prop; 2] {
    let mut content = String::new();
    let mut spans = Vec::new();
    let mut at = 0;
    let mut was_old = false;
    for (kind, text) in diff::by_word(old, new) {
        if was_old && kind == Kind::New {
            // So that both can be read
            content.push('\u{2009}');
            at += 1;
        }
        was_old = kind == Kind::Old;
        let end = at + text.chars().count();
        match kind {
            Kind::Same => {}
            Kind::Old => spans.push(format!("{at}-{end} line-through text-fg-muted")),
            Kind::New => spans.push(format!("{at}-{end} underline text-accent")),
        }
        content += &text;
        at = end;
    }
    [val("content", content), val("spans", spans.join(", "))]
}

const TEXT: &str = "text-sm text-fg break-words w-full";
const NOTE: &str = "text-sm text-fg-muted break-words w-full";

pub struct Panel {
    /// The start of all its IDs
    id: String,
    seat: String,
    anchor: Option<Rect>,
    parts: Parts,
    pub is_open: bool,
}

impl Panel {
    pub fn new(id: String, seat: String, anchor: Option<Rect>) -> Self {
        Self {
            id,
            seat,
            anchor,
            parts: Parts::default(),
            is_open: false,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("{}-{part}", self.id)
    }

    fn props(&self, screen: (f64, f64)) -> [Prop; 3] {
        let (place, _) = place(self.anchor, screen);
        let class = format!(
            "absolute {place} flex-col gap-2 p-3 rounded-menu border border-line-faint bg-raised shadow-xl \
             pointer-events-auto"
        );
        // It takes the keys if there is no field in it. What is below it shouldn't get clicks.
        [
            val("class", class),
            flag("focusable"),
            val("events", "pointerdown"),
        ]
    }

    /// Where the focus belongs
    pub fn focus(&self, shown: &Shown, page: &mut Page) {
        let part = match shown {
            Shown::Wish(_) => "wish",
            _ => "panel",
        };
        page.focus(&self.id(part), &self.seat);
    }

    pub fn draw(&mut self, look: &Look, screen: (f64, f64), page: &mut Page) {
        if !self.is_open {
            let root = [
                // Only the panel itself is in the way.
                val(
                    "class",
                    "absolute left-0 top-0 w-full h-full pointer-events-none",
                ),
                val("events", "keydown capture"),
                flag("focus-over"),
            ];
            page.patch_with("view", "all", |page| {
                page.put_with("view", &self.id, &root, |page| {
                    page.put("view", &self.id("panel"), &self.props(screen));
                });
            });
        }
        let parts = self.content(look, place(self.anchor, screen).1);
        let panel = self.id("panel");
        self.parts.update(&panel, parts, page);
        if !std::mem::replace(&mut self.is_open, true) {
            self.focus(look.shown, page);
        }
    }

    pub fn move_to(&self, screen: (f64, f64), page: &mut Page) {
        page.patch("view", &self.id("panel"), &self.props(screen));
    }

    pub fn close(&mut self, page: &mut Page) {
        if std::mem::take(&mut self.is_open) {
            page.remove("view", &self.id);
            self.parts.clear();
        }
    }

    fn content(&self, look: &Look, most: f64) -> Vec<Part> {
        let head = Part::new("view", self.id("head"), |id, page| {
            page.view(id, "w-full flex-row items-center gap-2 shrink-0", |page| {
                let icon = [
                    val("name", "sf:text.badge.checkmark fd:tools-check-spelling"),
                    val("size", "16"),
                ];
                page.put("icon", &self.id("icon"), &icon);
                let class = "text-sm font-semibold text-fg shrink-0";
                page.text(&self.id("title"), look.action.label(), class);
                page.view(&self.id("space"), "flex-1 min-w-0", |_| ());
                page.text(
                    &self.id("who"),
                    look.who,
                    "text-xs text-fg-muted truncate min-w-0",
                );
            });
        });
        vec![head, self.body(look, most), self.foot(look)]
    }

    fn body(&self, look: &Look, most: f64) -> Part {
        if let Shown::Wish(wish) = look.shown {
            return Part::new("view", self.id("asks"), |id, page| {
                page.view(id, "w-full flex-col", |page| {
                    let props = [
                        val("value", &**wish),
                        val("placeholder", "Describe your change"),
                        val("events", "input"),
                        val("class", "w-full"),
                    ];
                    page.put("text-field", &self.id("wish"), &props);
                });
            });
        }
        let plain = |text: &str, class: &str| vec![val("content", text), val("class", class)];
        let props = match look.shown {
            Shown::Working(text) if text.is_empty() => plain("Working…", NOTE),
            Shown::Done(_) if look.is_same() => plain("No mistakes found", NOTE),
            Shown::Done(text) if text.is_empty() => plain("The answer is empty", NOTE),
            Shown::Done(text) if look.action.shows_changes() => {
                let mut props = changes(look.text.trim(), text).to_vec();
                props.push(val("class", TEXT));
                props
            }
            Shown::Working(text) | Shown::Done(text) | Shown::Wish(text) => plain(text, TEXT),
            Shown::Failed(why) => plain(why, "text-sm text-danger break-words w-full"),
        };
        Part::new("scroll-view", self.id("text-scroll"), |_, page| {
            let outside = format!("w-full max-h-[{most:.0}px]");
            page.scroll(&self.id("text"), &outside, "w-full flex-col", |page| {
                // Its lines are kept, so it isn't `Page::text`.
                page.put("text", &self.id("answer"), &props);
            });
        })
    }

    fn foot(&self, look: &Look) -> Part {
        let (left, right) = look.buttons();
        let put = |buttons: &[Button], page: &mut Page| {
            for (name, label, is_default) in buttons {
                let mut props = vec![val("label", *label)];
                if *is_default {
                    props.push(val("variant", "primary"));
                }
                page.put("button", &self.id(&format!("do-{name}")), &props);
            }
        };
        Part::new("view", self.id("foot"), |id, page| {
            page.view(
                id,
                "w-full flex-row items-center gap-buttons shrink-0",
                |page| {
                    put(&left, page);
                    page.view(&self.id("between"), "flex-1", |_| ());
                    put(&right, page);
                },
            );
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(action: Action, shown: &Shown, can: bool) -> (Vec<&'static str>, Vec<&'static str>) {
        let look = Look {
            action,
            who: "",
            text: "This are it",
            shown,
            can_replace: can,
            can_insert: can,
        };
        let (left, right) = look.buttons();
        // The last one is the default one, if there is one.
        assert!(right.iter().rev().skip(1).all(|b| !b.2) && left.iter().all(|b| !b.2));
        let names = |all: Vec<Button>| all.into_iter().map(|b| b.0).collect();
        (names(left), names(right))
    }

    #[test]
    fn what_can_be_done() {
        let done = Shown::Done("This is it".into());
        let all = names(Action::Proofread, &done, true);
        assert_eq!(
            all,
            (vec!["copy", "again"], vec!["cancel", "insert", "replace"])
        );
        let all = names(Action::Summarize, &done, true);
        assert_eq!(all.1, ["cancel", "replace", "insert"]);
        // It can't be changed.
        let all = names(Action::Summarize, &done, false);
        assert_eq!(all, (vec!["again"], vec!["cancel", "copy"]));
        let same = Shown::Done("This are it\n".into());
        assert_eq!(names(Action::Proofread, &same, true).1, ["cancel"]);
        // Nothing can be accepted before it is complete.
        assert_eq!(
            names(Action::Rewrite, &Shown::Working("Th".into()), true).1,
            ["cancel"]
        );
    }

    #[test]
    fn where_it_is() {
        let screen = (1280.0, 800.0);
        let at = |x, y| Some(Rect { x, y, height: 20.0 });
        assert_eq!(
            place(at(100.0, 100.0), screen),
            ("left-[100px] w-[500px] top-[126px]".into(), 316.0)
        );
        assert_eq!(
            place(at(1200.0, 700.0), screen).0,
            "left-[772px] w-[500px] bottom-[106px]"
        );
        assert_eq!(
            place(at(100.0, 5000.0), screen).0,
            "left-[100px] w-[500px] bottom-[26px]"
        );
        assert_eq!(place(None, screen).0, "left-[390px] w-[500px] top-[200px]");
        assert_eq!(
            place(at(0.0, 0.0), (300.0, 200.0)).0,
            "left-[8px] w-[284px] top-[26px]"
        );
    }

    #[test]
    fn what_was_changed() {
        let [content, spans] = changes("This are it", "This is it");
        assert_eq!(content, val("content", "This are\u{2009}is it"));
        let expected = "5-8 line-through text-fg-muted, 9-11 underline text-accent";
        assert_eq!(spans, val("spans", expected));
    }
}
