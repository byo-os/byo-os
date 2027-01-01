//! What is next to the text while it is worked on. It isn't modal: one can go on with everything else.

use byo::Prop;
use byo_kit::diff::{self, Kind};
use byo_kit::floating::{self, Floating, Rect};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::tr;

use crate::prompts::Action;

const WIDTH: f64 = 500.0;
const HIGHEST: f64 = 420.0;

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
        let cancel = ("cancel", tr!("Cancel"), false);
        let again = ("again", tr!("Try Again"), false);
        match self.shown {
            Shown::Wish(_) => (vec![], vec![cancel, ("go", tr!("Continue"), true)]),
            Shown::Working(_) => (vec![], vec![cancel]),
            Shown::Failed(_) => (vec![], vec![cancel, ("again", tr!("Try Again"), true)]),
            Shown::Done(_) if self.is_same() => (vec![again], vec![("cancel", tr!("Close"), true)]),
            Shown::Done(_) => {
                let insert = ("insert", tr!("Insert Below"), false);
                let replace = ("replace", tr!("Replace"), false);
                let copy = ("copy", tr!("Copy"), false);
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

    /// Where the focus belongs
    pub fn focus(&self, shown: &Shown, page: &mut Page) {
        let part = match shown {
            Shown::Wish(_) => "wish",
            _ => "panel",
        };
        page.focus(&self.id(part), &self.seat);
    }

    pub fn draw(&mut self, look: &Look, page: &mut Page) {
        if !self.is_open {
            let place = Floating {
                title: look.action.label(),
                width: WIDTH,
                max_height: Some(HIGHEST),
                anchor: self.anchor,
                ..Floating::default()
            };
            // It takes the keys if there is no field in it.
            let content = [
                val(
                    "class",
                    format!("{} gap-2 px-3 pt-1 pb-3", floating::CONTENT),
                ),
                flag("focusable"),
                val("events", "keydown capture, pointerdown"),
            ];
            page.put_with(floating::KIND, &self.id, &place.props(), |page| {
                page.put("view", &self.id("panel"), &content);
            });
        }
        let parts = self.content(look);
        let panel = self.id("panel");
        self.parts.update(&panel, parts, page);
        if !std::mem::replace(&mut self.is_open, true) {
            self.focus(look.shown, page);
        }
    }

    pub fn close(&mut self, page: &mut Page) {
        if std::mem::take(&mut self.is_open) {
            page.remove(floating::KIND, &self.id);
            self.parts.clear();
        }
    }

    fn content(&self, look: &Look) -> Vec<Part> {
        // It has to be clear at any time who gets the text.
        let who = Part::new("text", self.id("who"), |id, page| {
            let hidden = if look.who.is_empty() { "hidden" } else { "" };
            let class = format!("w-full shrink-0 text-xs text-fg-muted truncate {hidden}");
            page.text(id, look.who, &class);
        });
        vec![who, self.body(look), self.foot(look)]
    }

    fn body(&self, look: &Look) -> Part {
        if let Shown::Wish(wish) = look.shown {
            return Part::new("view", self.id("asks"), |id, page| {
                page.view(id, "w-full flex-col", |page| {
                    let props = [
                        val("value", &**wish),
                        val("placeholder", tr!("Describe your change")),
                        val("events", "input"),
                        val("class", "w-full"),
                    ];
                    page.put("text-field", &self.id("wish"), &props);
                });
            });
        }
        let plain = |text: &str, class: &str| vec![val("content", text), val("class", class)];
        let props = match look.shown {
            Shown::Working(text) if text.is_empty() => plain(tr!("Working…"), NOTE),
            Shown::Done(_) if look.is_same() => plain(tr!("No mistakes found"), NOTE),
            Shown::Done(text) if text.is_empty() => plain(tr!("The answer is empty"), NOTE),
            Shown::Done(text) if look.action.shows_changes() => {
                let mut props = changes(look.text.trim(), text).to_vec();
                props.push(val("class", TEXT));
                props
            }
            Shown::Working(text) | Shown::Done(text) | Shown::Wish(text) => plain(text, TEXT),
            Shown::Failed(why) => plain(why, "text-sm text-danger break-words w-full"),
        };
        Part::new("scroll-view", self.id("text-scroll"), |_, page| {
            let outside = "w-full min-h-0 shrink";
            page.scroll(&self.id("text"), outside, "w-full flex-col", |page| {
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
    fn what_was_changed() {
        let [content, spans] = changes("This are it", "This is it");
        assert_eq!(content, val("content", "This are\u{2009}is it"));
        let expected = "5-8 line-through text-fg-muted, 9-11 underline text-accent";
        assert_eq!(spans, val("spans", expected));
    }
}
