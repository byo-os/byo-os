//! What a question looks like.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, cut, flag_if};

/// Nothing else can be there: the orchestrator doesn't let apps have it.
const ON_TOP: &str = "2147483647";

const TITLE: &str = "text-base font-semibold text-fg text-center";
const NOTE: &str = "text-sm text-fg-muted text-center";
const PROGRAM: &str = "text-xs text-fg-faint text-center break-words";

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
    pub program: &'a str,
    /// It is asked again anyway, so there is no answer for ever.
    pub is_once: bool,
    /// It was there for long enough to be read.
    pub is_ready: bool,
    /// How many others wait
    pub more: usize,
}

pub fn root(number: u32) -> String {
    format!("ask-{number}")
}

pub fn question(of: &Question, page: &mut Page) {
    let number = of.number;
    let props = [
        val(
            "class",
            "absolute left-0 top-0 w-full h-full flex items-center justify-center p-4 \
             bg-black/40 pointer-events-auto",
        ),
        val("order", ON_TOP),
        // Nobody but the person in front of it can do anything here, or put something into it.
        flag("only-people"),
        val("events", "keydown, pointerdown"),
        flag("focusable"),
        flag("focus-over"),
    ];
    page.put_with("view", &root(number), &props, |page| {
        let class = "w-[380px] max-w-full max-h-full flex flex-col items-center gap-3 p-6 \
                     rounded-window bg-raised border border-line shadow-2xl overflow-y-scroll";
        page.view(&format!("card-{number}"), class, |page| {
            picture(of, page);
            let title = format!("“{}” would like to {}.", cut(&of.name, 60), of.question);
            page.text(&format!("title-{number}"), &title, TITLE);
            page.text(&format!("note-{number}"), of.note, NOTE);
            page.text(&format!("program-{number}"), &cut(of.program, 200), PROGRAM);
            page.view(
                &format!("buttons-{number}"),
                "w-full flex flex-col gap-2 pt-2",
                |page| buttons(of, page),
            );
            let more = match of.more {
                0 => String::new(),
                1 => "There is one more question.".to_owned(),
                n => format!("There are {n} more questions."),
            };
            page.text(&format!("more-{number}"), &more, PROGRAM);
        });
    });
}

fn picture(of: &Question, page: &mut Page) {
    let id = format!("icon-{}", of.number);
    match of.picture {
        Some(picture) => {
            let props = [
                val("class", "w-16 h-16 shrink-0"),
                val("background-image", picture),
            ];
            page.put("view", &id, &props);
        }
        None => {
            let props = [val("name", of.icon), val("size", "48")];
            page.put("icon", &id, &props);
        }
    }
}

fn buttons(of: &Question, page: &mut Page) {
    // None of them is the one that Enter means, as someone may be writing just now.
    let answers = [
        ("allow", "Allow", !of.is_once),
        ("once", "Allow once", true),
        ("deny", "Don't allow", true),
    ];
    for (name, label, _) in answers.into_iter().filter(|a| a.2) {
        let mut props = vec![val("label", label), val("class", "w-full")];
        flag_if(&mut props, "disabled", !of.is_ready);
        page.put("button", &format!("{name}-{}", of.number), &props);
    }
}
