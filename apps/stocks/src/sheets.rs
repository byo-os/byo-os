//! Two questions about sources: whether one may be asked at all, and which key it gets.
//!
//! What someone has shares of is nobody's business. So nobody is asked online before this was answered, for each
//! source by itself. The answer is only for the computer that was named in the question.

use byo_kit::consent::{self, Question};
use byo_kit::out::{flag, val};
use byo_kit::page::{self, Page};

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

const WIDTH: usize = 440;

#[derive(Debug, Clone, PartialEq)]
pub enum Sheet {
    Consent { kind: Kind, shows_more: bool },
    Key { has_one: bool, note: &'static str },
}

const KEY_TITLE: &str = "Enter your Alpha Vantage key";
const KEY_TEXT: &str = "Alpha Vantage requires a free key for personal, non-commercial use. It allows 25 requests a day.";
const KEY_NOTE: &str = "The key is stored in a file on this computer that only you can read.";

fn text_about(kind: Kind) -> String {
    let source = sources::of(kind);
    let (hears, host) = (source.hears(), source.host());
    let who = match kind {
        Kind::Shares => "a server of Alpha Vantage",
        Kind::Currencies => "a server of the European Central Bank",
        Kind::Crypto => "a server of CoinGecko",
    };
    format!("{hears} sent to {host}, {who}. Nothing is sent until you agree.")
}

/// The question whether the source of a kind may be asked
fn question(kind: Kind, text: &str, shows_more: bool) -> Question<'_> {
    let (title, more, yes) = match kind {
        Kind::Shares => (
            "Get share prices online?",
            "If you agree, prices are requested from this server while Stocks is open, at most once a day for \
             each symbol. Requests include the name of this app. How many shares you own is never asked or \
             sent.",
            "Get Prices",
        ),
        Kind::Currencies => (
            "Get exchange rates online?",
            "If you agree, a file with the rates of all currencies is downloaded from this server while \
             Stocks is open, usually once a day. Requests include the name of this app.",
            "Get Rates",
        ),
        Kind::Crypto => (
            "Get crypto prices online?",
            "If you agree, prices are requested from this server when you open or use Stocks, at most every \
             few minutes. Requests include the name of this app and the currency you chose.",
            "Get Prices",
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
    let height = 236 + if note.is_empty() { 0 } else { 24 };
    let window = [
        val("title", KEY_TITLE),
        val("app-id", APP),
        val("parent", "w"),
        val("width", WIDTH.to_string()),
        val("height", height.to_string()),
        flag("fixed"),
        flag("sheet"),
        flag("modal"),
    ];
    let body = [
        val("class", page::SHEET),
        val("events", "keydown"),
        flag("focusable"),
    ];
    page.put_with("app-window", SHEET, &window, |page| {
        page.put_with("view", BODY, &body, |page| {
            page.text("ask-title", KEY_TITLE, page::SHEET_TITLE);
            page.text("ask-text", KEY_TEXT, "text-sm text-fg w-full");
            let field = [
                val("placeholder", "Key"),
                val("aria-label", "Alpha Vantage key"),
                val("purpose", "password"),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            page.put("text-field", FIELD, &field);
            if !note.is_empty() {
                page.text("ask-note", note, "text-xs text-danger w-full");
            }
            page.text("ask-where", KEY_NOTE, "text-xs text-fg-muted w-full");
            page.view("ask-space", "flex-1", |_| ());
            let class = "w-full shrink-0 flex-row items-center gap-buttons";
            page.view("ask-row", class, |page| {
                if has_one {
                    page.put("button", REMOVE, &[val("label", "Remove Key")]);
                }
                let get = [val("label", "Get Free Key"), val("variant", "ghost")];
                page.put("button", GET, &get);
                page.view("ask-between", "flex-1", |_| ());
                page.put("button", NO, &[val("label", "Cancel")]);
                let save = [val("label", "Save"), val("variant", "primary")];
                page.put("button", YES, &save);
            });
        });
    });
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
