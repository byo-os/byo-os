//! What a page wants to know from someone. It is shown in front of that page only, so that other tabs still work.

use byo_kit::uri;

use crate::address;
use crate::record;
use crate::wire::Value;

#[derive(Debug, Clone)]
pub enum Ask {
    Alert(String),
    Confirm(String),
    Prompt(String, String),
    /// A website wants a name and a password, without a page for it.
    Login {
        request: u64,
        url: String,
    },
    /// Something would be lost.
    Leave(u64),
    /// Another app would open an address.
    Outside {
        answer: u64,
        url: String,
    },
    Permission {
        answer: u64,
        request: Value,
    },
    Paste(u64),
    Color(String),
    Date {
        kind: String,
        value: String,
    },
    /// The process for the page has ended.
    Crashed,
    /// Something that we have to say
    Note(String),
}

/// A field: its placeholder, what is in it, and whether it is secret
pub type Field = (&'static str, String, bool);

/// The name of a button, its label, and its variant
pub type Button = (&'static str, &'static str, &'static str);

/// What a page may want to use
fn wish(name: &str) -> &'static str {
    match name {
        "Camera" => "use your camera",
        "Microphone" => "use your microphone",
        "Geolocation" => "know where you are",
        "Notifications" => "show notifications",
        _ => "do something that it has to ask for",
    }
}

impl Ask {
    pub fn title(&self, url: &str) -> String {
        let site = address::site(url);
        match self {
            Self::Alert(_) | Self::Confirm(_) | Self::Prompt(..) => format!("{site} says"),
            Self::Login { url, .. } => {
                format!("{} wants a name and a password", address::site(url))
            }
            Self::Leave(_) => "Leave this page?".into(),
            Self::Outside { .. } => format!("{site} wants to open another app"),
            Self::Permission { request, .. } => {
                let origin = request.get("top_level_origin").get("host").text();
                let who = if origin.is_empty() { site } else { &origin };
                format!("{who} wants to {}", wish(&request.get("name").text()))
            }
            Self::Paste(_) => format!("{site} wants to see what you have copied"),
            Self::Color(_) => "A color".into(),
            Self::Date { kind, .. } => match kind.as_str() {
                "time" => "A time".into(),
                "month" => "A month".into(),
                "week" => "A week".into(),
                _ => "A date".into(),
            },
            Self::Crashed => "This page has crashed".into(),
            Self::Note(_) => "Passwords".into(),
        }
    }

    pub fn body(&self) -> String {
        match self {
            Self::Alert(text) | Self::Confirm(text) | Self::Prompt(text, _) | Self::Note(text) => {
                text.clone()
            }
            Self::Login { url, .. } if address::parts(url).0 != "https" => {
                "What you type isn’t encrypted. Others in the network can read it.".into()
            }
            Self::Leave(_) => "What you have typed there may not be saved.".into(),
            Self::Outside { url, .. } => uri::decode(url).chars().take(200).collect(),
            Self::Crashed => "The others still work.".into(),
            _ => String::new(),
        }
    }

    pub fn fields(&self) -> Vec<Field> {
        match self {
            Self::Prompt(_, value) => vec![("", value.clone(), false)],
            Self::Login { .. } => vec![
                ("Name", String::new(), false),
                ("Password", String::new(), true),
            ],
            Self::Color(value) => vec![("#rrggbb", value.clone(), false)],
            Self::Date { kind, value } => {
                let hint = match kind.as_str() {
                    "time" => "14:30",
                    "month" => "2027-01",
                    "week" => "2027-W01",
                    "datetime-local" => "2027-01-31T14:30",
                    _ => "2027-01-31",
                };
                vec![(hint, value.clone(), false)]
            }
            _ => Vec::new(),
        }
    }

    /// The last one is what Enter does, and the first what Escape does.
    pub fn buttons(&self) -> Vec<Button> {
        match self {
            Self::Alert(_) | Self::Note(_) => vec![("yes", "OK", "primary")],
            Self::Leave(_) => vec![("no", "Stay", "default"), ("yes", "Leave", "primary")],
            Self::Outside { .. } => vec![("no", "Cancel", "default"), ("yes", "Open", "primary")],
            Self::Permission { request, .. } if request.get("name").is("Notifications") => {
                vec![
                    ("no", "Not now", "ghost"),
                    ("never", "Never", "default"),
                    ("yes", "Allow", "primary"),
                ]
            }
            Self::Permission { .. } => vec![
                ("no", "Not now", "ghost"),
                ("never", "Never", "default"),
                ("always", "Always", "default"),
                ("yes", "Allow", "primary"),
            ],
            Self::Paste(_) => vec![
                ("no", "Don’t allow", "default"),
                ("yes", "Paste", "primary"),
            ],
            Self::Login { .. } => vec![("no", "Cancel", "default"), ("yes", "Log in", "primary")],
            Self::Crashed => vec![
                ("no", "Close tab", "default"),
                ("yes", "Load again", "primary"),
            ],
            _ => vec![("no", "Cancel", "default"), ("yes", "OK", "primary")],
        }
    }

    /// What the engine gets to know: the message, and what is in it besides the view
    pub fn answer(&self, button: &str, fields: &[String]) -> Option<(&'static str, Value)> {
        let is_yes = button == "yes";
        let field = |at: usize| fields.get(at).cloned().unwrap_or_default();
        Some(match self {
            Self::Alert(_) => ("view_alert_closed", record! {}),
            Self::Confirm(_) => ("view_confirm_closed", record! { accepted: is_yes }),
            Self::Prompt(..) => (
                "view_prompt_closed",
                record! { response: is_yes.then(|| field(0)) },
            ),
            Self::Login { request, .. } => {
                let password = if is_yes { field(1) } else { String::new() };
                let name = is_yes.then(|| field(0));
                (
                    "view_authentication_closed",
                    record! { request_id: *request, username: name, password: password },
                )
            }
            Self::Leave(id) | Self::Paste(id) | Self::Outside { answer: id, .. } => {
                ("view_answer", record! { answer_id: *id, answer: is_yes })
            }
            Self::Permission { answer, request } => {
                let is_for_good =
                    button == "always" || is_yes && request.get("name").is("Notifications");
                let outcome = match button {
                    "never" => "Block",
                    _ if is_for_good => "AllowAlways",
                    "yes" => "AllowOnce",
                    _ => "Dismissed",
                };
                (
                    "view_answer_permission_request",
                    record! { answer_id: *answer, outcome: outcome },
                )
            }
            Self::Color(_) => {
                let color = is_yes.then(|| color(&field(0))).flatten();
                (
                    "view_color_picker_update",
                    record! { picked_color: color, state: "Closed" },
                )
            }
            Self::Date { .. } => (
                "view_date_picker_closed",
                record! { picked_value: is_yes.then(|| field(0)) },
            ),
            Self::Crashed | Self::Note(_) => return None,
        })
    }
}

/// `#rrggbb`, as the engine has it
fn color(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    let is_right = digits.len() == 6 && digits.is_ascii();
    is_right
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
        .map(|c| 0xff00_0000 | c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{Schema, Writer};

    #[test]
    fn the_engine_understands_all_answers() {
        let schema = Schema::parse(crate::hub::SCHEMA);
        let request = |name: &str| record! { name: Value::Choice(name.into(), 0) };
        let all = [
            Ask::Alert("x".into()),
            Ask::Confirm("x".into()),
            Ask::Prompt("x".into(), "y".into()),
            Ask::Login {
                request: 1,
                url: "http://a.org/".into(),
            },
            Ask::Leave(1),
            Ask::Outside {
                answer: 1,
                url: "mailto:a@b".into(),
            },
            Ask::Permission {
                answer: 1,
                request: request("Camera"),
            },
            Ask::Permission {
                answer: 1,
                request: request("Notifications"),
            },
            Ask::Paste(1),
            Ask::Color("#ff0000".into()),
            Ask::Date {
                kind: "date".into(),
                value: String::new(),
            },
        ];
        for ask in all {
            assert!(!ask.title("https://a.org").is_empty());
            for (button, ..) in ask.buttons() {
                let fields = ["#00ff00".to_owned(), "secret".to_owned()];
                let (name, value) = ask.answer(button, &fields).unwrap();
                let message = schema.server.message(name).expect(name);
                Writer::message(&schema, &schema.server, message, &value).unwrap();
                let is_told = format!("{value:?}").contains("secret");
                assert_eq!(is_told, matches!(ask, Ask::Login { .. }) && button == "yes");
            }
        }
        let camera = Ask::Permission {
            answer: 1,
            request: request("Camera"),
        };
        assert_eq!(
            camera.answer("yes", &[]).unwrap().1.get("outcome").text(),
            "AllowOnce"
        );
        assert_eq!(
            camera.answer("no", &[]).unwrap().1.get("outcome").text(),
            "Dismissed"
        );
        assert_eq!(
            (color("#0000ff"), color("blue"), color("#12")),
            (Some(0xff00_00ff), None, None)
        );
    }
}
