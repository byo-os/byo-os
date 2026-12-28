//! Whether a server may hear what is said, and which key it gets. Nothing is sent to one before someone has agreed to exactly
//! that one.

use byo::Prop;
use byo_kit::address::Address;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, SHEET, SHEET_TITLE, flag_if};
use byo_kit::props::get;

use crate::online::{is_key, is_model};

pub const WINDOW: &str = "online";
const APP: &str = "byo-dictation";
const SIZE: (&str, &str) = ("460", "420");

/// What someone has typed
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub address: String,
    pub model: String,
    /// A new one. If it is empty, the one that there is stays.
    pub key: String,
    pub has_key: bool,
    /// It may be used already.
    pub is_allowed: bool,
    pub note: String,
    /// Who wants to dictate right after
    pub seat: Option<String>,
    /// What was in the fields for the address and the model at first
    start: [String; 2],
}

/// What someone has agreed to
#[derive(Debug, PartialEq)]
pub struct Agreed {
    pub address: Address,
    pub model: String,
    pub key: String,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// It wasn't about this.
    Other,
    GoesOn,
    Agreed(Agreed),
    /// It may not hear anything any more, and its key has to go.
    Revoked,
    Closed,
}

impl Form {
    pub fn new(address: &str, model: &str, seat: Option<String>) -> Self {
        Self {
            address: address.to_owned(),
            model: model.to_owned(),
            key: String::new(),
            has_key: false,
            is_allowed: false,
            note: String::new(),
            seat,
            start: [address.to_owned(), model.to_owned()],
        }
    }

    fn address(&self) -> Option<Address> {
        Address::parse(&self.address)
    }

    fn title(&self) -> String {
        match self.address() {
            Some(address) if address.is_here() => "Use a server on this computer?".to_owned(),
            Some(address) => format!("Send what you say to {}?", address.name()),
            None => "Use an online service for dictation?".to_owned(),
        }
    }

    fn text(&self) -> String {
        let Some(address) = self.address() else {
            return "Enter the address of a server that supports the OpenAI transcription API."
                .to_owned();
        };
        let name = address.name();
        if address.is_here() {
            return "What you say is sent to this server. It runs on this computer, but could send recordings on to others."
                .to_owned();
        }
        let how = match address.is_secure {
            true => "over an encrypted connection",
            false => "without encryption, so others in the network can listen",
        };
        format!(
            "While you dictate, recordings of your voice are sent to {name} {how}. Its terms apply to them, and it may charge \
             you. Nothing is sent when you aren’t dictating."
        )
    }

    fn agree(&mut self) -> Outcome {
        let (model, key) = (self.model.trim(), self.key.trim());
        self.note = match self.address() {
            None => "Enter the address of a server, such as api.openai.com.",
            _ if !is_model(model) => "Enter the name of a model.",
            _ if !is_key(key) => {
                "The key can only have letters, digits and symbols, without spaces."
            }
            Some(address) => {
                return Outcome::Agreed(Agreed {
                    address,
                    model: model.to_owned(),
                    key: key.to_owned(),
                });
            }
        }
        .to_owned();
        Outcome::GoesOn
    }

    /// `id` is without the name of the program.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Outcome {
        let value = || get(props, "value").unwrap_or_default().to_owned();
        match (kind, id) {
            ("input" | "change", "online-address") => {
                if self.address != value() {
                    self.address = value();
                    // The key is for the other one.
                    (self.has_key, self.is_allowed) = (false, false);
                }
            }
            ("input" | "change", "online-model") => self.model = value(),
            ("input" | "change", "online-key") => self.key = value(),
            ("press", "online-yes") => return self.agree(),
            ("press", "online-revoke") => return Outcome::Revoked,
            ("press", "online-no") | ("close", WINDOW) => return Outcome::Closed,
            ("keydown", "online-body") if get(props, "key") == Some("Escape") => {
                return Outcome::Closed;
            }
            ("configure" | "activate", WINDOW) => {}
            _ => return Outcome::Other,
        }
        Outcome::GoesOn
    }

    pub fn open(&self, page: &mut Page) {
        let mut window = vec![
            val("title", "Online Dictation"),
            val("app-id", APP),
            val("width", SIZE.0),
            val("height", SIZE.1),
            flag("fixed"),
        ];
        let seat = self.seat.as_deref().filter(|s| !s.is_empty());
        window.extend(seat.map(|s| val("seat", s)));
        let body = [
            val("class", SHEET),
            val("events", "keydown"),
            flag("focusable"),
            flag("autofocus"),
            // Another program can't agree to it.
            flag("only-people"),
        ];
        page.put_with("app-window", WINDOW, &window, |page| {
            page.put_with("view", "online-body", &body, |_| ());
        });
    }

    pub fn draw(&self, parts: &mut Parts, page: &mut Page) {
        let head = Part::new("view", "online-head", |id, page| {
            page.view(id, "w-full flex-col gap-2 shrink-0", |page| {
                page.text("online-title", &self.title(), SHEET_TITLE);
                page.text("online-text", &self.text(), "text-sm text-fg w-full");
            });
        });
        // It never changes, so nothing that is typed is lost.
        let fields = Part::new("view", "online-fields", |id, page| {
            page.view(id, "w-full flex-col gap-2 shrink-0", |page| {
                field(
                    "address",
                    "Server",
                    val("default-value", &*self.start[0]),
                    page,
                );
                field(
                    "model",
                    "Model",
                    val("default-value", &*self.start[1]),
                    page,
                );
                field("key", "Key", val("purpose", "password"), page);
            });
        });
        let note = Part::new("view", "online-notes", |id, page| {
            page.view(id, "w-full flex-col gap-1 shrink-0", |page| {
                let small = "text-xs text-fg-muted w-full";
                let where_it_is = match self.has_key {
                    true => "A key is stored. Leave the field empty to keep it.",
                    false => "The key is stored in a file on this computer that only you can read.",
                };
                page.text("online-where", where_it_is, small);
                if !self.note.is_empty() {
                    page.text("online-note", &self.note, "text-xs text-danger w-full");
                }
            });
        });
        let space = Part::new("view", "online-space", |id, page| {
            page.view(id, "flex-1", |_| ());
        });
        let foot = Part::new("view", "online-foot", |id, page| {
            page.view(
                id,
                "w-full shrink-0 flex-row items-center gap-buttons",
                |page| {
                    if self.is_allowed {
                        page.put(
                            "button",
                            "online-revoke",
                            &[val("label", "Don’t Allow Anymore")],
                        );
                    }
                    page.view("online-between", "flex-1", |_| ());
                    page.put("button", "online-no", &[val("label", "Cancel")]);
                    let mut yes = vec![val("label", "Allow"), val("variant", "primary")];
                    flag_if(&mut yes, "disabled", self.address().is_none());
                    page.put("button", "online-yes", &yes);
                },
            );
        });
        parts.update("online-body", vec![head, fields, note, space, foot], page);
    }
}

fn field(name: &str, label: &str, more: Prop, page: &mut Page) {
    page.view(
        &format!("online-{name}-row"),
        "w-full flex-row items-center gap-3",
        |page| {
            page.text(
                &format!("online-{name}-label"),
                label,
                "w-16 shrink-0 text-sm text-fg text-right",
            );
            let props = [
                val("aria-label", label),
                val("events", "input,change"),
                val("spelling", "off"),
                val("class", "flex-1 min-w-0"),
                more,
            ];
            page.put("text-field", &format!("online-{name}"), &props);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> Form {
        let mut form = Form::new("api.openai.com", "gpt-transcribe", None);
        (form.has_key, form.is_allowed) = (true, true);
        form
    }

    #[test]
    fn it_says_who_hears_it() {
        let mut form = form();
        assert_eq!(form.title(), "Send what you say to api.openai.com?");
        assert!(
            form.text()
                .contains("recordings of your voice are sent to api.openai.com over an encrypted")
        );
        let input =
            |form: &mut Form, id: &str, text: &str| form.event("input", id, &[val("value", text)]);
        assert_eq!(
            input(&mut form, "online-address", "http://asr.example.org"),
            Outcome::GoesOn
        );
        assert!(form.text().contains("without encryption"));
        // A key and a yes for one don't count for another.
        assert!(!form.has_key && !form.is_allowed);
        input(&mut form, "online-key", " k1 ");
        let Outcome::Agreed(agreed) = form.event("press", "online-yes", &[]) else {
            panic!("all is there");
        };
        assert_eq!(agreed.address.origin(), "http://asr.example.org");
        assert_eq!(
            (agreed.model.as_str(), agreed.key.as_str()),
            ("gpt-transcribe", "k1")
        );
    }

    #[test]
    fn what_is_missing() {
        let mut form = form();
        form.key = "a b".to_owned();
        assert_eq!(form.event("press", "online-yes", &[]), Outcome::GoesOn);
        assert!(form.note.contains("key"));
        form.model.clear();
        form.agree();
        assert!(form.note.contains("model"));
        form.address = "a b".to_owned();
        form.agree();
        assert!(form.note.contains("address"));
        assert_eq!(form.event("press", "online-no", &[]), Outcome::Closed);
        assert_eq!(form.event("press", "done", &[]), Outcome::Other);
    }
}
