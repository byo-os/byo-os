//! What a question looks like.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, cut, flag_if};
use byo_kit::{tr, trn};

use crate::words;

/// Nothing else can be there: the orchestrator doesn't let apps have it.
const ON_TOP: &str = "2147483647";

pub const TITLE: &str = "text-base font-semibold text-fg text-center";
pub const NOTE: &str = "text-sm text-fg-muted text-center";
pub const PROGRAM: &str = "text-xs text-fg-faint text-center break-words";

/// How wide the card is if there is space, and what of that is beside the buttons
const CARD: f32 = 380.0;
const AROUND_BUTTONS: f32 = 42.0;
/// What there is beside the card on each screen, on both sides together
const AROUND_CARD: f32 = 32.0;
const GAP: f32 = 8.0;
/// About how wide a character of a label is, and what is around the label in its button
const CHARACTER: f32 = 7.0;
const AROUND_LABEL: f32 = 28.0;

/// How wide the screen has to be for the buttons to be next to each other. The compositor has
/// names for some widths, see “Classes for some sizes only” in `THEME.md`.
const STEPS: [(f32, &str, &str); 3] = [
    (320.0, "@xs:flex-row", "@xs:flex-1"),
    (384.0, "@sm:flex-row", "@sm:flex-1"),
    (448.0, "@md:flex-row", "@md:flex-1"),
];

/// A question, with what is known about the app
pub struct Question<'a> {
    /// Ours, for IDs
    pub number: u32,
    pub name: String,
    /// Its picture, if there is one, or else the name of that of the permission
    pub picture: Option<&'a str>,
    pub icon: &'a str,
    pub question: &'a str,
    pub note: &'a str,
    /// A number that the other device has to show, too
    pub code: &'a str,
    pub program: &'a str,
    /// It is asked again anyway, so there is no answer for ever.
    pub is_once: bool,
    /// If it is about the rules of the orchestrator, instead of a permission
    pub change: Option<Change<'a>>,
    /// It was there for long enough to be read.
    pub is_ready: bool,
    /// How much larger text is than usual
    pub text_scale: f32,
    /// How many others wait
    pub more: usize,
}

/// Rules that would be others, each with what it is for, as the orchestrator says
pub struct Change<'a> {
    pub added: Vec<&'a str>,
    pub removed: Vec<&'a str>,
    /// Some would have another order.
    pub is_moved: bool,
    /// What can happen with it
    pub warnings: Vec<&'a str>,
}

pub fn root(number: u32) -> String {
    format!("ask-{number}")
}

/// A card above everything, with what is `inside`.
pub fn overlay(root: &str, card: &str, page: &mut Page, inside: impl FnOnce(&mut Page)) {
    let props = [
        val(
            "class",
            "@container dir-auto absolute left-0 top-0 w-full h-full flex items-center justify-center p-4 \
             bg-black/40 pointer-events-auto",
        ),
        val("order", ON_TOP),
        // Nobody but the person in front of it can do anything here, or put something into it.
        flag("only-people"),
        val("events", "keydown, pointerdown"),
        flag("focusable"),
        flag("focus-over"),
    ];
    page.put_with("view", root, &props, |page| {
        let class = format!(
            "w-[{CARD}px] max-w-full min-w-0 max-h-full min-h-0 rounded-window bg-raised \
             border border-line shadow-2xl"
        );
        let content = "flex-col items-center gap-3 p-dialog";
        page.scroll(card, &class, content, inside);
    });
}

pub fn question(of: &Question, page: &mut Page) {
    let number = of.number;
    overlay(&root(number), &format!("card-{number}"), page, |page| {
        picture(of, page);
        let title = match of.change {
            Some(_) => tr!(
                "Allow “{name}” to change your firewall rules?",
                name = cut(&of.name, 60)
            ),
            None => words::title(&cut(&of.name, 60), of.question),
        };
        page.text(&format!("title-{number}"), &title, TITLE);
        page.text(&format!("note-{number}"), words::known(of.note), NOTE);
        if !of.code.is_empty() {
            page.text(
                &format!("code-{number}"),
                &cut(of.code, 20),
                byo_kit::alert::NUMBER,
            );
        }
        // Devices have none, and an empty text would still be as high as a line.
        if !of.program.is_empty() {
            page.text(&format!("program-{number}"), &cut(of.program, 200), PROGRAM);
        }
        if let Some(change) = &of.change {
            rules(number, change, page);
        }
        buttons(of, page);
        let more = match of.more {
            0 => String::new(),
            n => trn!("{count} more request", "{count} more requests", n),
        };
        // An empty text would still be as high as a line.
        let class = if of.more == 0 { "hidden" } else { "" };
        page.view(&format!("more-box-{number}"), class, |page| {
            page.text(&format!("more-{number}"), &more, PROGRAM);
        });
    });
}

/// All that would change, as nobody can agree to what they don't see. What it leads to comes first.
fn rules(number: u32, of: &Change, page: &mut Page) {
    for (i, warning) in of.warnings.iter().enumerate() {
        let class = "w-full text-sm text-warning text-center";
        page.text(
            &format!("warning-{number}-{i}"),
            words::known(warning),
            class,
        );
    }
    // There can be many, and the buttons have to stay on the screen.
    let outside = "w-full max-h-56 shrink-0 rounded-card bg-surface border border-line";
    let inside = "flex-col gap-1 p-3";
    page.scroll(&format!("rules-{number}"), outside, inside, |page| {
        let titles = [
            trn!("Add {count} rule", "Add {count} rules", of.added.len()),
            trn!(
                "Remove {count} rule",
                "Remove {count} rules",
                of.removed.len()
            ),
        ];
        let all = [("added", &of.added), ("removed", &of.removed)];
        for ((name, lines), title) in all.into_iter().zip(titles) {
            if !lines.is_empty() {
                let class = "w-full text-xs font-semibold text-fg-muted";

                page.text(&format!("{name}-{number}"), &title, class);
            }
            for (i, line) in lines.iter().enumerate() {
                let class = "w-full text-xs font-mono text-fg break-words";
                page.text(&format!("{name}-{number}-{i}"), line, class);
            }
        }
        if of.is_moved {
            let class = "w-full text-xs text-fg";
            page.text(
                &format!("moved-{number}"),
                tr!("Change the order of rules"),
                class,
            );
        }
    });
}

fn picture(of: &Question, page: &mut Page) {
    let id = format!("icon-{}", of.number);
    match of.picture {
        Some(picture) => page.any_icon(&id, picture, 64.0, ""),
        None => {
            let props = [val("name", of.icon), val("size", "48")];
            page.put("icon", &id, &props);
        }
    }
}

/// The classes that put equally wide buttons into one row, for all screens that are wide enough.
/// Without any, they wouldn't fit even with the whole width of the card.
pub fn row(labels: &[&str], text_scale: f32) -> Option<(&'static str, &'static str)> {
    let longest = labels.iter().map(|l| l.chars().count()).max()?;
    let widest = longest as f32 * CHARACTER * text_scale + AROUND_LABEL;
    let count = labels.len() as f32;
    let needed = count * widest + (count - 1.0) * GAP + AROUND_BUTTONS;
    let step = STEPS.iter().find(|s| s.0 >= needed + AROUND_CARD)?;
    (needed <= CARD).then_some((step.1, step.2))
}

fn buttons(of: &Question, page: &mut Page) {
    // None of them is the one that Enter means, as someone may be writing just now.
    let answers = [
        ("deny", tr!("Don’t Allow"), true),
        ("once", tr!("Allow Once"), of.change.is_none()),
        ("allow", tr!("Allow"), !of.is_once),
    ];
    let answers: Vec<_> = answers.into_iter().filter(|a| a.2).collect();
    let labels: Vec<_> = answers.iter().map(|a| a.1).collect();
    let (row, equal) = row(&labels, of.text_scale).unwrap_or_default();
    // Below each other, what allows the most is at the top, as elsewhere.
    let class = format!("w-full flex flex-col-reverse gap-2 pt-2 {row}");
    page.view(
        &format!("buttons-{}", of.number),
        class.trim_end(),
        |page| {
            for (name, label, _) in answers {
                let class = format!("w-full {equal}");
                let mut props = vec![val("label", label), val("class", class.trim_end())];
                flag_if(&mut props, "disabled", !of.is_ready);
                page.put("button", &format!("{name}-{}", of.number), &props);
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_are_in_a_row_if_they_fit() {
        let all = ["Don’t Allow", "Allow Once", "Allow"];
        assert_eq!(row(&all, 1.0), Some(("@md:flex-row", "@md:flex-1")));
        // Fewer fit on narrower screens, and with larger text.
        assert_eq!(row(&all[..2], 1.0), Some(("@xs:flex-row", "@xs:flex-1")));
        assert!(row(&all[..2], 1.5).is_some());
        assert_eq!(row(&all, 1.5), None);
        assert_eq!(
            row(&["Don’t Allow", "Allow for this folder only"], 1.0),
            None
        );
    }
}
