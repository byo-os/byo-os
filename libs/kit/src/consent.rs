//! The question before something about a person is sent to a server for the first time.
//!
//! Apps say what would be sent to whom, and remember the answer, which should only be for exactly the server that was
//! named in the question. It looks the same everywhere: a sheet of the window `w`, with Cancel, and more details for
//! those who want them.

use byo::Prop;

use crate::dialog::Actions;
use crate::page::{self, Page};
use crate::props::get;
use crate::tr;

/// The window, and the start of all IDs in it
pub const SHEET: &str = "consent";
const BODY: &str = "consent-body";
const YES: &str = "consent-yes";
const NO: &str = "consent-no";
const MORE: &str = "consent-more";

const WIDTH: u32 = 440;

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
        self.open_in("w", page, seat);
    }

    pub fn draw<I>(&self, page: &mut Page<I>) {
        self.draw_in("w", page);
    }

    /// The same for another window than `w`, such as a panel of a service
    pub fn open_in<I>(&self, window: &str, page: &mut Page<I>, seat: &str) {
        self.draw_in(window, page);
        page.focus(BODY, seat);
    }

    pub fn draw_in<I>(&self, window: &str, page: &mut Page<I>) {
        let sheet = page::Sheet {
            id: SHEET,
            parent: window,
            is_fixed: true,
            // Another program can't answer for them.
            only_people: true,
            ..page::Sheet::new(self.app, self.title, WIDTH)
        };
        let content = |page: &mut Page<I>| {
            page.text("consent-text", self.text, "text-sm text-fg w-full");
            let class = "text-xs text-fg-muted w-full";
            let once = tr!("You’re only asked once. You can change this in Settings.");
            page.text("consent-once", once, class);
            // It stays there, as what isn't mentioned when it is drawn again would.
            let (more, class) = match self.shows_more {
                true => (self.more, class),
                false => ("", "hidden"),
            };
            page.text("consent-all", more, class);
        };
        let label = match self.shows_more {
            true => tr!("Hide Details"),
            false => tr!("Show Details"),
        };
        let actions = Actions::new()
            .extra(MORE, label)
            .variant("ghost")
            .cancel(NO, tr!("Cancel"))
            .confirm(YES, self.yes);
        sheet.draw(page, content, actions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::val;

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
        question.shows_more = true;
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
