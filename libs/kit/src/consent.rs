//! The question before something about a person is sent to a server for the first time.
//!
//! Apps say what would be sent to whom, and remember the answer, which should only be for exactly the server that was
//! named in the question. It looks the same everywhere: a sheet of the window `w`, with Cancel, and more details for
//! those who want them.

use byo::Prop;

use crate::out::{flag, val};
use crate::page::{self, Page};
use crate::props::get;

/// The window, and the start of all IDs in it
pub const SHEET: &str = "consent";
const BODY: &str = "consent-body";
const YES: &str = "consent-yes";
const NO: &str = "consent-no";
const MORE: &str = "consent-more";

const WIDTH: usize = 440;

pub struct Question<'a> {
    pub app: &'a str,
    pub title: &'a str,
    /// What is sent to whom now
    pub text: &'a str,
    /// What is sent later, and what isn't
    pub more: &'a str,
    pub shows_more: bool,
    /// The button that agrees, such as “Search”
    pub yes: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// They want to see `more`, or not any longer.
    More,
}

/// What an event in the sheet means. The app closes it for `Yes` and `No`.
pub fn answer(kind: &str, id: &str, props: &[Prop]) -> Option<Answer> {
    match (id, kind) {
        (YES, "press") => Some(Answer::Yes),
        (NO, "press") | (SHEET, "close") => Some(Answer::No),
        (MORE, "press") => Some(Answer::More),
        // Enter does nothing, as it was often just pressed for a search.
        (BODY, "keydown") if get(props, "key") == Some("Escape") => Some(Answer::No),
        _ => None,
    }
}

impl Question<'_> {
    /// Show it, with the focus of `seat`, or of all if that is empty.
    pub fn open<I>(&self, page: &mut Page<I>, seat: &str) {
        self.draw(page);
        page.focus(BODY, seat);
    }

    pub fn draw<I>(&self, page: &mut Page<I>) {
        let window = [
            val("title", self.title),
            val("app-id", self.app),
            val("parent", "w"),
            val("width", WIDTH.to_string()),
            val("height", self.height().to_string()),
            flag("fixed"),
            flag("sheet"),
            flag("modal"),
        ];
        let body = [
            val("class", page::SHEET),
            val("events", "keydown"),
            flag("focusable"),
            // Another program can't answer for them.
            flag("only-people"),
        ];
        page.put_with("app-window", SHEET, &window, |page| {
            page.put_with("view", BODY, &body, |page| {
                page.text("consent-title", self.title, page::SHEET_TITLE);
                page.text("consent-text", self.text, "text-sm text-fg w-full");
                let class = "text-xs text-fg-muted w-full";
                let once = "You’re only asked once. You can change this in Settings.";
                page.text("consent-once", once, class);
                if self.shows_more {
                    page.text("consent-all", self.more, class);
                }
                page.view("consent-space", "flex-1", |_| ());
                self.buttons(page);
            });
        });
    }

    fn buttons<I>(&self, page: &mut Page<I>) {
        let class = "w-full shrink-0 flex-row items-center gap-buttons";
        page.view("consent-row", class, |page| {
            let label = match self.shows_more {
                true => "Hide Details",
                false => "Show Details",
            };
            let props = [val("label", label), val("variant", "ghost")];
            page.put("button", MORE, &props);
            page.view("consent-between", "flex-1", |_| ());
            page.put("button", NO, &[val("label", "Cancel")]);
            let props = [val("label", self.yes), val("variant", "primary")];
            page.put("button", YES, &props);
        });
    }

    fn height(&self) -> usize {
        // About as many letters fit into a line.
        let lines = |text: &str, most: usize| text.chars().count().div_ceil(most);
        let more = match self.shows_more {
            true => 8 + 16 * lines(self.more, 58),
            false => 0,
        };
        148 + 20 * lines(self.text, 52) + more
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_people_answer() {
        let mut question = Question {
            app: "byo-maps",
            title: "Search online?",
            text: "“Lisboa” is sent to maps.example.org.",
            more: "Later searches, too.",
            shows_more: false,
            yes: "Search",
        };
        let mut page = Page::new(());
        question.open(&mut page, "s");
        let text = String::from_utf8(page.commands).unwrap();
        assert!(text.contains("only-people"), "{text}");
        assert!(!text.contains("Later searches"), "{text}");
        let low = question.height();
        question.shows_more = true;
        assert!(question.height() > low);
        let mut page = Page::new(());
        question.draw(&mut page);
        let text = String::from_utf8(page.commands).unwrap();
        assert!(text.contains("Later searches"), "{text}");
        assert!(text.contains("Hide Details"), "{text}");
    }

    #[test]
    fn answers() {
        assert_eq!(answer("press", YES, &[]), Some(Answer::Yes));
        assert_eq!(answer("close", SHEET, &[]), Some(Answer::No));
        let key = |key| answer("keydown", BODY, &[val("key", key)]);
        assert_eq!(key("Escape"), Some(Answer::No));
        assert_eq!(key("Enter"), None);
        assert_eq!(answer("press", "consent-other", &[]), None);
    }
}
