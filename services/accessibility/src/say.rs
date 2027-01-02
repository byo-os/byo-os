//! What is read aloud, with `byo-speech`, and how things are said

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use byo_access::rotor::{Element, Role};
use byo_access::speech::{self, Emoji, Options, Punctuation, Words};
use byo_kit::out::{flag, val};
use byo_kit::{tr, trc};

use crate::hub::Hub;

/// The object that hears when something was read
pub const SAID: &str = "said";

/// Nothing takes longer than this to read.
const LONGEST: Duration = Duration::from_secs(90);

#[derive(Default)]
pub struct Say {
    waiting: VecDeque<String>,
    /// How many were sent and not ended yet. Whatever takes the place of another ends that.
    sent: u32,
    sent_at: Option<Instant>,
    has_object: bool,
    names: HashMap<String, String>,
    /// For a program that shows what is said, and for tests
    pub last: String,
}

impl Say {
    /// Read this now, instead of what is read now.
    pub fn now(&mut self, hub: &Hub, text: &str) {
        self.waiting.clear();
        self.send(hub, text);
    }

    /// Read it after what is read now.
    pub fn then(&mut self, hub: &Hub, text: &str) {
        // If there is no voice, nobody says that it was read.
        let is_stuck = self.sent_at.is_none_or(|at| at.elapsed() > LONGEST);
        if self.sent == 0 || is_stuck {
            self.sent = 0;
            self.send(hub, text);
        } else {
            self.waiting.push_back(text.to_owned());
        }
    }

    fn send(&mut self, hub: &Hub, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        if !std::mem::replace(&mut self.has_object, true) {
            hub.out.batch(|em| em.upsert("screen-reader", SAID, &[]));
        }
        text.clone_into(&mut self.last);
        let mut props = vec![
            val("text", text),
            flag("quiet"),
            val(
                "rate",
                hub.number("reader-rate").clamp(0.5, 6.0).to_string(),
            ),
            val("for", format!("{}:{SAID}", own())),
        ];
        let voice = hub.get("reader-voice");
        if !voice.is_empty() {
            props.push(val("voice", voice));
        }
        hub.message("speak", "speech:main", &props);
        self.sent += 1;
        self.sent_at = Some(Instant::now());
    }

    /// `!spoken` came. Returns whether there is nothing more to read.
    pub fn ended(&mut self, hub: &Hub) -> bool {
        self.sent = self.sent.saturating_sub(1);
        if self.sent > 0 {
            return false;
        }
        match self.waiting.pop_front() {
            Some(next) => {
                self.send(hub, &next);
                false
            }
            None => true,
        }
    }

    pub fn stop(&mut self, hub: &Hub) {
        self.waiting.clear();
        if self.sent > 0 {
            hub.message("stop", "speech:main", &[]);
        }
    }

    pub fn end(&mut self, hub: &Hub) {
        self.stop(hub);
        if std::mem::take(&mut self.has_object) {
            hub.out.batch(|em| em.destroy("screen-reader", SAID));
        }
        self.sent = 0;
    }

    /// Text as it is read
    pub fn readable(&mut self, hub: &Hub, text: &str) -> String {
        if self.names.is_empty() {
            self.names = emoji_names();
        }
        let options = Options {
            punctuation: match hub.get("reader-punctuation") {
                "none" => Punctuation::None,
                "all" => Punctuation::All,
                _ => Punctuation::Some,
            },
            emoji: match hub.get("reader-emoji") {
                "all" => Emoji::All,
                "none" => Emoji::None,
                _ => Emoji::Once,
            },
            most: hub.number("reader-longest").max(0.0) as usize,
            clean: hub.is("reader-clean"),
            words: Words {
                link: tr!("link").to_owned(),
                hashtag: tr!("hashtag").to_owned(),
                drawing: tr!("drawing made of characters").to_owned(),
                more: tr!("and more").to_owned(),
                code: tr!("long code").to_owned(),
            },
        };
        let names = &self.names;
        let name = |emoji: &str| {
            let plain = emoji.trim_end_matches('\u{fe0f}');
            names.get(emoji).or_else(|| names.get(plain)).cloned()
        };
        speech::readable(text, &options, &name, &|sign| sign_name(sign).to_owned())
    }

    /// What someone hears about a thing
    pub fn element(&mut self, hub: &Hub, e: &Element, position: Option<(usize, usize)>) -> String {
        let detail = hub.get("reader-detail");
        let mut parts = vec![self.readable(hub, &e.name)];
        if detail != "low" || e.name.is_empty() {
            parts.push(role_name(e).to_owned());
        }
        parts.push(self.readable(hub, &e.value));
        parts.extend(states(e).into_iter().map(str::to_owned));
        if let Some((at, of)) = position.filter(|_| detail != "low") {
            parts.push(tr!("{at} of {of}", at, of).to_string());
        }
        if detail == "high" {
            parts.extend(hint(e).map(str::to_owned));
        }
        parts.retain(|p| !p.trim().is_empty());
        parts.join(", ")
    }

    /// A single character, also if it isn't one that is read otherwise
    pub fn character(&self, c: char) -> String {
        if let Some(name) = self.names.get(c.encode_utf8(&mut [0; 4]) as &str) {
            return name.clone();
        }
        let name = speech::character(c).map(|name| sign_name(name).to_owned());
        name.unwrap_or_else(|| match c.is_uppercase() {
            true => trc!("letter", "capital {letter}", letter = c.to_string()).to_string(),
            false => c.to_string(),
        })
    }
}

/// What a sign is called in the language of the person
pub fn sign_name(name: &'static str) -> &'static str {
    match name {
        "at" => trc!("sign", "at"),
        "number" => trc!("sign", "number"),
        "percent" => trc!("sign", "percent"),
        "and" => trc!("sign", "and"),
        "plus" => trc!("sign", "plus"),
        "equals" => trc!("sign", "equals"),
        "star" => trc!("sign", "star"),
        "slash" => trc!("sign", "slash"),
        "backslash" => trc!("sign", "backslash"),
        "less than" => trc!("sign", "less than"),
        "greater than" => trc!("sign", "greater than"),
        "underscore" => trc!("sign", "underscore"),
        "bar" => trc!("sign", "bar"),
        "tilde" => trc!("sign", "tilde"),
        "caret" => trc!("sign", "caret"),
        "divided by" => trc!("sign", "divided by"),
        "times" => trc!("sign", "times"),
        "minus" => trc!("sign", "minus"),
        "plus or minus" => trc!("sign", "plus or minus"),
        "square root" => trc!("sign", "square root"),
        "pi" => trc!("sign", "pi"),
        "about" => trc!("sign", "about"),
        "not equal to" => trc!("sign", "not equal to"),
        "at most" => trc!("sign", "at most"),
        "at least" => trc!("sign", "at least"),
        "infinity" => trc!("sign", "infinity"),
        "degrees" => trc!("sign", "degrees"),
        "Command" => trc!("sign", "Command"),
        "Option" => trc!("sign", "Option"),
        "Control" => trc!("sign", "Control"),
        "Shift" => trc!("sign", "Shift"),
        "Delete" => trc!("sign", "Delete"),
        "Return" => trc!("sign", "Return"),
        "right arrow" => trc!("sign", "right arrow"),
        "left arrow" => trc!("sign", "left arrow"),
        "up arrow" => trc!("sign", "up arrow"),
        "down arrow" => trc!("sign", "down arrow"),
        "bullet" => trc!("sign", "bullet"),
        "dot" => trc!("sign", "dot"),
        "comma" => trc!("sign", "comma"),
        "semicolon" => trc!("sign", "semicolon"),
        "colon" => trc!("sign", "colon"),
        "exclamation mark" => trc!("sign", "exclamation mark"),
        "question mark" => trc!("sign", "question mark"),
        "left paren" => trc!("sign", "left paren"),
        "right paren" => trc!("sign", "right paren"),
        "left bracket" => trc!("sign", "left bracket"),
        "right bracket" => trc!("sign", "right bracket"),
        "left brace" => trc!("sign", "left brace"),
        "right brace" => trc!("sign", "right brace"),
        "quote" => trc!("sign", "quote"),
        "apostrophe" => trc!("sign", "apostrophe"),
        "dash" => trc!("sign", "dash"),
        "long dash" => trc!("sign", "long dash"),
        "backtick" => trc!("sign", "backtick"),
        "ellipsis" => trc!("sign", "ellipsis"),
        "space" => trc!("sign", "space"),
        "new line" => trc!("sign", "new line"),
        "tab" => trc!("sign", "tab"),
        name => name,
    }
}

/// What others know us as
pub fn own() -> String {
    std::env::var("BYO_CLIENT").unwrap_or_else(|_| "accessibility".to_owned())
}

/// The emoji of `byo-characters`. Their names are in English.
fn emoji_names() -> HashMap<String, String> {
    let data = include_str!("../../characters/data/emoji.txt");
    let all = data.lines().filter_map(|line| {
        let mut parts = line.split('\t');
        let (emoji, _, _) = (parts.next()?, parts.next()?, parts.next()?);
        Some((emoji.to_owned(), parts.next()?.to_owned()))
    });
    all.collect()
}

pub fn role_name(e: &Element) -> &'static str {
    match e.role {
        Role::Text | Role::Item | Role::MenuItem | Role::Group | Role::Window => "",
        Role::Heading => match e.level {
            1 => tr!("heading 1"),
            2 => tr!("heading 2"),
            3 => tr!("heading 3"),
            _ => tr!("heading"),
        },
        Role::Link => tr!("link"),
        Role::Button => tr!("button"),
        Role::PopUp => tr!("pop-up button"),
        Role::Checkbox => tr!("checkbox"),
        Role::Radio => tr!("radio button"),
        Role::Switch => tr!("switch"),
        Role::Slider => tr!("slider"),
        Role::Progress => tr!("progress"),
        Role::Field => tr!("text field"),
        Role::Password => tr!("password field"),
        Role::Tab => tr!("tab"),
        Role::Image => tr!("image"),
        Role::List => tr!("list"),
        Role::Table => tr!("table"),
        Role::Cell => tr!("cell"),
        Role::Toolbar => tr!("toolbar"),
        Role::TabList => tr!("tabs"),
        Role::Menu => tr!("menu"),
        Role::Dialog => tr!("dialog"),
        Role::Alert => tr!("alert"),
        Role::Landmark => tr!("section"),
    }
}

/// What is different about it now
pub fn states(e: &Element) -> Vec<&'static str> {
    let mut all = Vec::new();
    let is_turned = matches!(e.role, Role::Switch | Role::Checkbox | Role::Radio);
    for (name, value) in &e.state {
        let is_on = value != "false";
        let said = match name.as_str() {
            "checked" if value == "mixed" => tr!("mixed"),
            "checked" if e.role == Role::Switch => match is_on {
                true => trc!("state", "on"),
                false => trc!("state", "off"),
            },
            "checked" => match is_on {
                true => tr!("checked"),
                false if is_turned => tr!("not checked"),
                false => continue,
            },
            "selected" | "pressed" if is_on => tr!("selected"),
            "expanded" => match is_on {
                true => tr!("expanded"),
                false => tr!("collapsed"),
            },
            "disabled" if is_on => tr!("dimmed"),
            "invalid" if is_on => tr!("invalid"),
            "required" if is_on => tr!("required"),
            "busy" if is_on => tr!("busy"),
            "visited" if is_on => tr!("visited"),
            _ => continue,
        };
        all.push(said);
    }
    all
}

fn hint(e: &Element) -> Option<&'static str> {
    Some(match e.role {
        Role::Field | Role::Password => tr!("Activate it to edit the text."),
        Role::Slider => tr!("Use Up and Down to change the value."),
        Role::List | Role::Table | Role::Toolbar | Role::TabList => {
            tr!("Go into it to read what is there.")
        }
        role if role.is_control() => tr!("Activate it to use it."),
        _ => return None,
    })
}
