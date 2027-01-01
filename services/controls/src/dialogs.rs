//! `dialog`: a title, what is in it, and buttons in slots that say what each is for. On a computer they are in a row at the end,
//! and on a phone in a bar at the top, with the others below the content. See `DIALOGS.md`.
//!
//! Nothing is remembered about them, as they say all that is needed with each `?expand`.

use std::collections::HashMap;
use std::io;

use byo::emitter::Emitter;
use byo_kit::dialog::{ALSO, CANCEL, CONFIRM, DANGER, EXTRA, NOTE};
use byo_kit::page::{BUTTONS, Page, SHEET_TITLE};

use crate::bars::Out;
use crate::phone;
use crate::state::expansion_prefix;

/// How many letters both buttons in a bar can have together, so that there is still space for a title
const MOST_LETTERS: usize = 20;
/// The same for the title, and twice the longer one of the buttons, as the title is in the middle
const MOST_WITH_TITLE: usize = 32;

struct Dialog<'a> {
    prefix: String,
    props: &'a HashMap<String, String>,
    /// The slot and the label of each button. `None` if the app doesn't say them.
    actions: Option<Vec<(&'a str, &'a str)>>,
    look: Look,
}

/// Where the theme wants the buttons
#[derive(Clone, Copy, Default)]
pub struct Look {
    /// `confirm` is before `cancel`, as on Windows.
    pub confirms_first: bool,
    /// They are at the top on a computer, too, as in GNOME.
    pub has_bar: bool,
}

pub fn is_ours(kind: &str) -> bool {
    kind == "dialog"
}

pub fn expand(
    out: Out,
    (seq, source): (u64, &str),
    props: &HashMap<String, String>,
    look: Look,
) -> io::Result<()> {
    let actions = props.get("actions").map(|all| {
        let lines = all.lines().filter(|l| !l.is_empty());
        lines
            .map(|l| l.split_once('=').unwrap_or((l, "")))
            .collect()
    });
    let dialog = Dialog {
        prefix: expansion_prefix(source),
        props,
        actions,
        look,
    };
    let mut page = Page::new(());
    match dialog.has_bar() {
        true => dialog.draw_with_bar(&mut page),
        false => dialog.draw(&mut page),
    }
    let mut answer = format!("\n.expand {seq} {{").into_bytes();
    answer.extend(page.commands);
    answer.extend(b"\n}");
    Emitter::new(out).frame(|em| em.raw(&answer))
}

impl Dialog<'_> {
    fn is(&self, name: &str) -> bool {
        self.props.get(name).is_some_and(|v| v != "false")
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    fn title(&self) -> &str {
        self.props.get("title").map_or("", String::as_str)
    }

    /// The labels of what is in a slot, as far as that is known
    fn labels(&self, slot: &str) -> Vec<&str> {
        let all = self.actions.iter().flatten();
        all.filter(|a| a.0 == slot).map(|a| a.1).collect()
    }

    /// Whether there may be something in one of these slots
    fn may_have(&self, slots: &[&str]) -> bool {
        let all = self.actions.as_ref();
        all.is_none_or(|all| all.iter().any(|a| slots.contains(&a.0)))
    }

    /// How long the longer one of the buttons in a bar is, and both together
    fn letters(&self) -> (usize, usize) {
        let count = |slot| -> usize { self.labels(slot).iter().map(|l| l.chars().count()).sum() };
        let (cancel, confirm) = (count(CANCEL), count(CONFIRM));
        (cancel.max(confirm), cancel + confirm)
    }

    /// Whether the buttons are at the top. Several for the same, or long ones, don't fit there.
    fn has_bar(&self) -> bool {
        let count = |slot| self.labels(slot).len();
        let (cancel, confirm) = (count(CANCEL), count(CONFIRM));
        (phone::is_on(self.props) || self.look.has_bar)
            && !self.is("question")
            && cancel <= 1
            && confirm <= 1
            && cancel + confirm > 0
            && self.letters().1 <= MOST_LETTERS
    }

    /// The space around the buttons, if the dialog has none
    fn around(&self, line: &str) -> String {
        match self.props.get("edge").map(String::as_str) {
            None => String::new(),
            Some("line") => format!(" p-3 {line} border-line-faint"),
            Some(_) => " p-3".to_owned(),
        }
    }

    /// What the app has put into it, and what comes after that
    fn draw_content(&self, page: &mut Page, after: impl FnOnce(&mut Page)) {
        let content = |page: &mut Page| page.slot("_", |_| ());
        match self.is("fills") {
            true => {
                content(page);
                after(page);
            }
            false => page.middle(&self.part("middle"), |page| {
                content(page);
                after(page);
            }),
        }
    }

    // -- On a computer --------------------------------------------------------

    fn draw(&self, page: &mut Page) {
        if !self.title().is_empty() && !self.is("title-in-bar") {
            page.text(&self.part("title"), self.title(), SHEET_TITLE);
        }
        self.draw_content(page, |_| ());
        // An empty row would have a gap above it.
        if self.may_have(&[DANGER, EXTRA, NOTE, ALSO, CANCEL, CONFIRM]) {
            self.draw_row(page);
        }
    }

    fn draw_row(&self, page: &mut Page) {
        let is_apart = self.is("cancel-apart");
        let has_left = self.may_have(&[DANGER, EXTRA, NOTE]) || is_apart;
        let (left, right): (&[&str], &[&str]) = match is_apart {
            true => (&[CANCEL, DANGER, EXTRA], &[ALSO, CONFIRM]),
            false if self.look.confirms_first => (&[DANGER, EXTRA], &[ALSO, CONFIRM, CANCEL]),
            false => (&[DANGER, EXTRA], &[ALSO, CANCEL, CONFIRM]),
        };
        let wraps = if has_left || phone::is_on(self.props) {
            " flex-wrap"
        } else {
            ""
        };
        let class = format!("{BUTTONS}{wraps}{}", self.around("border-t"));
        page.view(&self.part("buttons"), &class, |page| {
            if has_left {
                put_slots(left, page);
                let class = "flex-1 min-w-0 overflow-clip";
                page.view(&self.part("space"), class, |page| put_slots(&[NOTE], page));
            }
            put_slots(right, page);
        });
    }

    // -- On a phone -----------------------------------------------------------

    fn draw_with_bar(&self, page: &mut Page) {
        let title = self.title();
        let fits = self.is("title-in-bar")
            || title.chars().count() + 2 * self.letters().0 <= MOST_WITH_TITLE;
        let class = format!(
            "w-full shrink-0 flex-row items-center gap-buttons{}",
            self.around("border-b")
        );
        page.view(&self.part("bar"), &class, |page| {
            // Both sides are equally wide if there is enough space, so the title is in the middle.
            let side = "flex-1 shrink-0 flex-row items-center";
            page.view(&self.part("start"), side, |page| put_slots(&[CANCEL], page));
            if fits && !title.is_empty() {
                let class = "min-w-0 text-base font-semibold text-fg text-center truncate";
                page.text(&self.part("title"), title, class);
            }
            page.view(&self.part("end"), &format!("{side} justify-end"), |page| {
                put_slots(&[CONFIRM], page);
            });
        });
        if !fits {
            page.text(&self.part("title"), title, SHEET_TITLE);
        }
        self.draw_content(page, |page| self.draw_others(page));
    }

    /// What isn't in the bar is below the content, as wide as that. The dangerous one is the last.
    fn draw_others(&self, page: &mut Page) {
        let slots = [NOTE, ALSO, EXTRA, DANGER];
        if self.may_have(&slots) {
            let space = self.around("border-t");
            let class = format!("w-full shrink-0 flex-col gap-2{space}");
            page.view(&self.part("others"), &class, |page| put_slots(&slots, page));
        }
    }
}

/// Where the buttons of the app go
fn put_slots(slots: &[&str], page: &mut Page) {
    for slot in slots {
        page.slot(slot, |_| ());
    }
}
