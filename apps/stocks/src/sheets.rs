//! Two questions about sources: whether one may be asked at all, and which key it gets.
//!
//! What someone has shares of is nobody's business. So nobody is asked online before this was answered, for each
//! source by itself. The answer is only for the computer that was named in the question.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, flag_if};

use super::APP;
use crate::item::Kind;
use crate::sources;

/// The start of all IDs in a sheet, which is also that of its window
pub const SHEET: &str = "ask";
pub const BODY: &str = "ask-body";
pub const YES: &str = "ask-yes";
pub const NO: &str = "ask-no";
pub const MORE: &str = "ask-more";
/// Only for the key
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

/// About as many letters fit into a line.
fn lines(text: &str, most: usize) -> usize {
    text.chars().count().div_ceil(most)
}

const KEY_TEXT: &str = "Alpha Vantage requires a free key for personal, non-commercial use. It allows 25 requests a day.";
const KEY_NOTE: &str = "The key is stored in a file on this computer that only you can read.";

impl Sheet {
    fn title(&self) -> &'static str {
        match self {
            Self::Consent { kind, .. } => match kind {
                Kind::Shares => "Get share prices online?",
                Kind::Currencies => "Get exchange rates online?",
                Kind::Crypto => "Get crypto prices online?",
            },
            Self::Key { .. } => "Enter your Alpha Vantage key",
        }
    }

    fn text(&self) -> String {
        match self {
            Self::Consent { kind, .. } => {
                let source = sources::of(*kind);
                let (hears, host) = (source.hears(), source.host());
                let who = match kind {
                    Kind::Shares => "a server of Alpha Vantage",
                    Kind::Currencies => "a server of the European Central Bank",
                    Kind::Crypto => "a server of CoinGecko",
                };
                format!("{hears} sent to {host}, {who}. Nothing is sent until you agree.")
            }
            Self::Key { .. } => KEY_TEXT.to_owned(),
        }
    }

    fn more(&self) -> &'static str {
        match self {
            Self::Consent { kind, shows_more } if *shows_more => match kind {
                Kind::Shares => {
                    "If you agree, prices are requested from this server while Stocks is open, at most once a day for \
                     each symbol. Requests include the name of this app. How many shares you own is never asked or \
                     sent."
                }
                Kind::Currencies => {
                    "If you agree, a file with the rates of all currencies is downloaded from this server while \
                     Stocks is open, usually once a day. Requests include the name of this app."
                }
                Kind::Crypto => {
                    "If you agree, prices are requested from this server when you open or use Stocks, at most every \
                     few minutes. Requests include the name of this app and the currency you chose."
                }
            },
            _ => "",
        }
    }

    fn height(&self) -> usize {
        match self {
            Self::Consent { .. } => {
                let more = match self.more() {
                    "" => 0,
                    more => 8 + 16 * lines(more, 58),
                };
                136 + 20 * lines(&self.text(), 52) + more
            }
            Self::Key { note, .. } => 224 + if note.is_empty() { 0 } else { 24 },
        }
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
        let class = "w-full h-full flex-col gap-2 p-4 bg-surface rounded-concentric overflow-clip";
        let mut body = vec![
            val("class", class),
            val("events", "keydown"),
            flag("focusable"),
        ];
        // Another program can't answer for them.
        flag_if(
            &mut body,
            "only-people",
            matches!(self, Self::Consent { .. }),
        );
        page.put_with("app-window", SHEET, &window, |page| {
            page.put_with("view", BODY, &body, |page| {
                let class = "text-base font-semibold text-fg w-full";
                page.text("ask-title", self.title(), class);
                page.text("ask-text", &self.text(), "text-sm text-fg w-full");
                let small = "text-xs text-fg-muted w-full";
                match self {
                    Self::Consent { .. } => {
                        let once = "You’re only asked once. You can change this in Settings.";
                        page.text("ask-once", once, small);
                        if !self.more().is_empty() {
                            page.text("ask-all", self.more(), small);
                        }
                    }
                    Self::Key { note, .. } => {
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
                        page.text("ask-where", KEY_NOTE, small);
                    }
                }
                page.view("ask-space", "flex-1", |_| ());
                self.buttons(page);
            });
        });
    }

    fn buttons(&self, page: &mut Page) {
        let button = |id: &str, label: &str, variant: &str, page: &mut Page| {
            let mut props = vec![val("label", label)];
            props.extend((!variant.is_empty()).then(|| val("variant", variant)));
            page.put("button", id, &props);
        };
        let class = "w-full shrink-0 flex-row items-center gap-2";
        page.view("ask-row", class, |page| {
            let yes = match self {
                Self::Consent { kind, shows_more } => {
                    let label = match shows_more {
                        true => "Show Less",
                        false => "Show Details",
                    };
                    button(MORE, label, "ghost", page);
                    match kind {
                        Kind::Currencies => "Get Rates",
                        _ => "Get Prices",
                    }
                }
                Self::Key { has_one, .. } => {
                    if *has_one {
                        button(REMOVE, "Remove Key", "", page);
                    }
                    button(GET, "Get Free Key", "ghost", page);
                    "Save"
                }
            };
            page.view("ask-between", "flex-1", |_| ());
            button(NO, "Cancel", "", page);
            button(YES, yes, "primary", page);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_says() {
        let of = |kind, shows_more| Sheet::Consent { kind, shows_more };
        let text = of(Kind::Currencies, false).text();
        assert!(
            text.starts_with(
                "Your IP address, but not which currencies you follow, is sent to www.ecb"
            ),
            "{text}"
        );
        let text = of(Kind::Shares, false).text();
        assert!(text.contains("your key and your IP address are sent to www.alphavantage.co, a"));
        for kind in Kind::ALL {
            assert!(of(kind, true).height() > of(kind, false).height());
        }
    }
}
