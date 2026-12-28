//! The question before one of the two servers is asked where one can search. The answer is only for that one.
//!
//! Following a podcast needs no question, as people name its server themselves.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, cut};

use crate::APP;
use crate::online::{DIRECTORY, LIBRIVOX};

pub const SHEET: &str = "consent";
pub const BODY: &str = "consent-body";
pub const YES: &str = "consent-yes";
pub const NO: &str = "consent-no";
pub const MORE: &str = "consent-more";

const WIDTH: usize = 440;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// Podcast Index
    Directory,
    Librivox,
}

impl Who {
    pub fn host(self) -> &'static str {
        match self {
            Self::Directory => DIRECTORY,
            Self::Librivox => LIBRIVOX,
        }
    }

    /// The setting that says whether it may be asked
    pub fn setting(self) -> &'static str {
        match self {
            Self::Directory => "search-allowed",
            Self::Librivox => "librivox-allowed",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Consent {
    pub who: Who,
    /// What would be sent now
    pub text: String,
    pub shows_more: bool,
}

impl Consent {
    fn title(&self) -> &'static str {
        match self.who {
            Who::Directory => "Search for podcasts online?",
            Who::Librivox => "Search for free audiobooks online?",
        }
    }

    fn text(&self) -> String {
        let text = cut(&self.text, 60);
        let what = format!("Your search text “{text}” and your IP address are sent to");
        let who = match self.who {
            Who::Directory => {
                "api.podcastindex.org, a server of Podcast Index LLC, a free directory of podcasts."
            }
            Who::Librivox => {
                "librivox.org, where volunteers read books that are in the public domain in the USA."
            }
        };
        format!("{what} {who} Nothing is sent until you agree.")
    }

    fn more(&self) -> &'static str {
        match self.who {
            Who::Directory => {
                "If you agree, this server also receives your later searches. Requests include the name of this app. \
                 Nothing is sent while you type. Which podcasts you follow and what you listen to isn’t sent."
            }
            Who::Librivox => {
                "If you agree, this server also receives your later searches. Requests include the name of this app. \
                 Nothing is sent while you type. When you download a book, its files come from servers of the \
                 Internet Archive (archive.org), which receive your IP address, too."
            }
        }
    }

    fn height(&self) -> usize {
        // About as many letters fit into a line.
        let lines = |text: &str, most: usize| text.chars().count().div_ceil(most);
        let more = match self.shows_more {
            true => 8 + 16 * lines(self.more(), 58),
            false => 0,
        };
        148 + 20 * lines(&self.text(), 52) + more
    }

    pub fn draw(&self, page: &mut Page) {
        let window = [
            val("title", self.title()),
            val("app-id", APP),
            val("parent", "w"),
            val("width", WIDTH.to_string()),
            val("height", self.height().to_string()),
            flag("fixed"),
            flag("sheet"),
            flag("modal"),
        ];
        let body = [
            val("class", byo_kit::page::SHEET),
            val("events", "keydown"),
            flag("focusable"),
            // Another program can't answer for them.
            flag("only-people"),
        ];
        page.put_with("app-window", SHEET, &window, |page| {
            page.put_with("view", BODY, &body, |page| {
                let class = byo_kit::page::SHEET_TITLE;
                page.text("consent-title", self.title(), class);
                page.text("consent-text", &self.text(), "text-sm text-fg w-full");
                let class = "text-xs text-fg-muted w-full";
                let once = "You’re only asked once. You can change this in Settings.";
                page.text("consent-once", once, class);
                if self.shows_more {
                    page.text("consent-all", self.more(), class);
                }
                page.view("consent-space", "flex-1", |_| ());
                self.buttons(page);
            });
        });
    }

    fn buttons(&self, page: &mut Page) {
        let class = "w-full shrink-0 flex-row items-center gap-buttons";
        page.view("consent-row", class, |page| {
            let label = match self.shows_more {
                true => "Show Less",
                false => "Show Details",
            };
            let props = [val("label", label), val("variant", "ghost")];
            page.put("button", MORE, &props);
            page.view("consent-between", "flex-1", |_| ());
            page.put("button", NO, &[val("label", "Cancel")]);
            let props = [val("label", "Search"), val("variant", "primary")];
            page.put("button", YES, &props);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_says() {
        for who in [Who::Directory, Who::Librivox] {
            let mut consent = Consent {
                who,
                text: "history".into(),
                shows_more: false,
            };
            let text = consent.text();
            assert!(text.starts_with("Your search text “history” and your IP address"));
            assert!(text.contains(who.host()), "{text}");
            let low = consent.height();
            consent.shows_more = true;
            assert!(consent.height() > low);
        }
    }
}
