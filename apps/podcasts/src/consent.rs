//! The question before one of the two servers is asked where one can search. The answer is only for that one.
//!
//! Following a podcast needs no question, as people name its server themselves.

use byo_kit::consent::Question;
use byo_kit::page::{Page, cut};
use byo_kit::{tr, trc};

use crate::APP;
use crate::online::{DIRECTORY, LIBRIVOX};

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
            Who::Directory => tr!("Search for podcasts online?"),
            Who::Librivox => tr!("Search for free audiobooks online?"),
        }
    }

    fn text(&self) -> String {
        let text = cut(&self.text, 60);
        match self.who {
            Who::Directory => tr!(
                "Your search text “{text}” and your IP address are sent to api.podcastindex.org, a server of Podcast Index LLC, a \
                 free directory of podcasts. Nothing is sent until you agree.",
                text
            ),
            Who::Librivox => tr!(
                "Your search text “{text}” and your IP address are sent to librivox.org, where volunteers read books that are in \
                 the public domain in the USA. Nothing is sent until you agree.",
                text
            ),
        }
    }

    fn more(&self) -> &'static str {
        match self.who {
            Who::Directory => {
                tr!(
                    "If you agree, this server also receives your later searches. Requests include the name of this app. \
                 Nothing is sent while you type. Which podcasts you follow and what you listen to isn’t sent."
                )
            }
            Who::Librivox => {
                tr!(
                    "If you agree, this server also receives your later searches. Requests include the name of this app. \
                 Nothing is sent while you type. When you download a book, its files come from servers of the \
                 Internet Archive (archive.org), which receive your IP address, too."
                )
            }
        }
    }

    fn yes(&self) -> &'static str {
        trc!("button", "Search")
    }

    /// Show it, or show it again.
    pub fn ask(&self, page: &mut Page, is_new: bool) {
        let question = Question {
            app: APP,
            title: self.title(),
            text: &self.text(),
            more: self.more(),
            shows_more: self.shows_more,
            yes: self.yes(),
        };
        match is_new {
            true => question.open(page, ""),
            false => question.draw(page),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_says() {
        for who in [Who::Directory, Who::Librivox] {
            let consent = Consent {
                who,
                text: "history".into(),
                shows_more: false,
            };
            let text = consent.text();
            assert!(text.starts_with("Your search text “history” and your IP address"));
            assert!(text.contains(who.host()), "{text}");
        }
    }
}
