//! Two questions about sources: whether one may be asked at all, and which key it gets.
//!
//! What someone has shares of is nobody's business. So nobody is asked online before this was answered, for each
//! source by itself. The answer is only for the computer that was named in the question.

use byo_kit::consent::{self, Question};
use byo_kit::dialog::Actions;
use byo_kit::out::val;
use byo_kit::page::{self, Page};
use byo_kit::{tr, tr_later, tr_now};

use super::APP;
use crate::item::Kind;
use crate::sources;

/// The sheet for the key, and the start of all IDs in it. The question has those of the kit.
pub const SHEET: &str = "ask";
pub const BODY: &str = "ask-body";
pub const YES: &str = "ask-yes";
pub const NO: &str = "ask-no";
pub const FIELD: &str = "ask-key";
pub const GET: &str = "ask-get";
pub const REMOVE: &str = "ask-remove";

/// Where people get a key
pub const KEYS: &str = "https://www.alphavantage.co/support/#api-key";

#[derive(Debug, Clone, PartialEq)]
pub enum Sheet {
    Consent { kind: Kind, shows_more: bool },
    Key { has_one: bool, note: &'static str },
}

const KEY_TITLE: &str = tr_later!("Enter your Alpha Vantage key");
const KEY_TEXT: &str = tr_later!(
    "Alpha Vantage requires a free key for personal, non-commercial use. It allows 25 requests a day."
);
const KEY_NOTE: &str =
    tr_later!("The key is stored in a file on this computer that only you can read.");

fn text_about(kind: Kind) -> String {
    sources::of(kind).hears()
}

/// The question whether the source of a kind may be asked
fn question(kind: Kind, text: &str, shows_more: bool) -> Question<'_> {
    let (title, more, yes) = match kind {
        Kind::Shares => (
            tr!("Get share prices online?"),
            tr!(
                "If you agree, prices are requested from this server while Stocks is open, at most once a day for \
             each symbol. Requests include the name of this app. How many shares you own is never asked or \
             sent."
            ),
            tr!("Get Prices"),
        ),
        Kind::Currencies => (
            tr!("Get exchange rates online?"),
            tr!(
                "If you agree, a file with the rates of all currencies is downloaded from this server while \
             Stocks is open, usually once a day. Requests include the name of this app."
            ),
            tr!("Get Rates"),
        ),
        Kind::Crypto => (
            tr!("Get crypto prices online?"),
            tr!(
                "If you agree, prices are requested from this server when you open or use Stocks, at most every \
             few minutes. Requests include the name of this app and the currency you chose."
            ),
            tr!("Get Prices"),
        ),
    };
    Question {
        app: APP,
        title,
        text,
        more,
        shows_more,
        yes,
    }
}

impl Sheet {
    /// The ID of its window
    pub fn window(&self) -> &'static str {
        match self {
            Self::Consent { .. } => consent::SHEET,
            Self::Key { .. } => SHEET,
        }
    }

    pub fn open(&self, page: &mut Page, seat: &str) {
        match self {
            Self::Consent { kind, shows_more } => {
                question(*kind, &text_about(*kind), *shows_more).open(page, seat);
            }
            Self::Key { .. } => {
                self.draw(page);
                page.focus(FIELD, seat);
            }
        }
    }

    pub fn draw(&self, page: &mut Page) {
        match self {
            Self::Consent { kind, shows_more } => {
                question(*kind, &text_about(*kind), *shows_more).draw(page);
            }
            Self::Key { has_one, note } => draw_key(page, *has_one, note),
        }
    }
}

fn draw_key(page: &mut Page, has_one: bool, note: &str) {
    let sheet = page::Sheet {
        id: SHEET,
        is_fixed: true,
        ..page::Sheet::new(APP, tr_now!(KEY_TITLE), 440)
    };
    let content = |page: &mut Page| {
        page.text("ask-text", tr_now!(KEY_TEXT), "text-sm text-fg w-full");
        let field = [
            // Translators: Something like a password for a server
            val("placeholder", tr!("Key")),
            val("aria-label", tr!("Alpha Vantage key")),
            val("purpose", "password"),
            val("events", "input,change"),
            val("class", "w-full"),
        ];
        page.put("text-field", FIELD, &field);
        if !note.is_empty() {
            page.text("ask-note", note, "text-xs text-danger w-full");
        }
        page.text(
            "ask-where",
            tr_now!(KEY_NOTE),
            "text-xs text-fg-muted w-full",
        );
    };
    let actions = Actions::new()
        .when(has_one, |all| all.extra(REMOVE, tr!("Remove Key")))
        .extra(GET, tr!("Get Free Key"))
        .variant("ghost")
        .cancel(NO, tr!("Cancel"))
        .confirm(YES, tr!("Save"));
    sheet.draw(page, content, actions);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_says() {
        let text = text_about(Kind::Currencies);
        let start = "Your IP address, but not which currencies you follow, is sent to www.ecb";
        assert!(text.starts_with(start), "{text}");
        let text = text_about(Kind::Shares);
        assert!(text.contains("your key and your IP address are sent to www.alphavantage.co, a"));
    }
}
