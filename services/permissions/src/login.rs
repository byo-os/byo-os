//! Asks for a password when polkit wants to know that it is really them, such as before packages are installed.
//!
//! What was typed goes to the program of polkit, and nowhere else. It is gone as soon as that has it.

use std::collections::VecDeque;
use std::io;
use std::sync::mpsc::Sender;
use std::time::Instant;

use byo::Prop;
use byo_kit::out::{clean, val};
use byo_kit::page::{Page, cut, flag_if};
use byo_kit::props::{get, has};
use byo_kit::tr;
use zeroize::Zeroizing;

use crate::draw::{self, NOTE, PROGRAM, TITLE};
use crate::helper::{End, Say, Secret, Talk};
use crate::polkit::{About, News, Person, Request};
use crate::{Input, TIME_TO_READ};

/// Nobody needs more at once. Others are refused.
const MOST: usize = 8;

/// Starts a conversation about a user and a cookie, with a number for what is said in it.
type Begin = Box<dyn Fn(&str, &Secret, u64) -> io::Result<Talk>>;

/// The one that is there now
struct Open {
    request: Request,
    number: u32,
    since: Instant,
    /// Which of the people it is
    person: usize,
    typed: Secret,
    /// Another field for each answer, so that nothing of the last one is left in it
    field: u32,
    /// There is one if someone has pressed the button, and `run` says which.
    talk: Option<Talk>,
    run: u64,
    /// What it asks for, and whether nobody should see the answer. The first is known before there is a conversation.
    ask: Option<(String, bool)>,
    has_answered: bool,
    message: (String, bool),
    /// What was drawn of it, and which field had the focus already
    commands: Vec<u8>,
    focused: Option<u32>,
}

pub struct Login {
    begin: Begin,
    waiting: VecDeque<Request>,
    open: Option<Open>,
    /// Those that have to go
    old: Vec<u32>,
    last: u32,
    run: u64,
}

fn root(number: u32) -> String {
    format!("login-{number}")
}

impl Login {
    pub fn new(begin: Begin) -> Self {
        Self {
            begin,
            waiting: VecDeque::new(),
            open: None,
            old: Vec::new(),
            last: 0,
            run: 0,
        }
    }

    /// With the program of polkit, which says things to the loop.
    pub fn with_helper(inputs: Sender<Input>) -> Self {
        Self::new(Box::new(move |user, cookie, run| {
            let inputs = inputs.clone();
            let say = move |say| drop(inputs.send(Input::Said(run, say)));
            Talk::start(user, cookie, say)
        }))
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn ready_at(&self) -> Option<Instant> {
        self.open.as_ref().map(|o| o.since + TIME_TO_READ)
    }

    pub fn news(&mut self, news: News) {
        match news {
            // Whoever is refused gets that as the answer, as `done` is dropped.
            News::Asks(request) => {
                if self.waiting.len() < MOST {
                    self.waiting.push_back(request);
                }
            }
            News::Cancelled(cookie) => {
                self.waiting.retain(|r| r.cookie != cookie);
                if self
                    .open
                    .as_ref()
                    .is_some_and(|o| o.request.cookie == cookie)
                {
                    self.close(false);
                }
            }
            News::Gone => {
                self.waiting.clear();
                self.close(false);
            }
        }
    }

    fn close(&mut self, was_them: bool) {
        if let Some(open) = self.open.take() {
            self.old.push(open.number);
            // polkit may have ended.
            let _ = open.request.done.send(was_them);
        }
    }

    /// Something that the program of polkit says
    pub fn said(&mut self, run: u64, say: Say) {
        let Some(open) = &mut self.open else {
            return;
        };
        // Those of one that was stopped don't count any more.
        if open.run != run || open.talk.is_none() {
            return;
        }
        match say {
            Say::Ask { text, is_secret } => {
                // That is what was typed before the button was pressed.
                if is_secret && !open.has_answered && !open.typed.is_empty() {
                    return open.answer();
                }
                open.ask = Some((text, is_secret));
                open.next_field();
            }
            Say::Tell { text, is_wrong } => open.message = (text, is_wrong),
            Say::End(End::Right) => self.close(true),
            Say::End(End::Wrong) => {
                let message = match &open.message {
                    // Such as that there were too many wrong ones
                    (text, true) if !text.trim().is_empty() => text.clone(),
                    _ if open.has_answered => tr!("Incorrect password").to_owned(),
                    _ => tr!("Authentication failed").to_owned(),
                };
                open.again(message);
            }
            Say::End(End::Broken(why)) => open.again(why),
        }
    }

    /// An event of something here. Returns whether it was for this, and what to do is done.
    pub fn event(
        &mut self,
        kind: &str,
        name: &str,
        number: &str,
        props: &[Prop],
        now: Instant,
    ) -> bool {
        let known = ["login", "cancel", "authenticate", "person"];
        let field = name.strip_prefix("password");
        if field.is_none() && !known.contains(&name) {
            return false;
        }
        let is_ready = self.ready_at().is_some_and(|at| at <= now);
        let Some(open) = &mut self.open else {
            return true;
        };
        if open.number.to_string() != number {
            return true;
        }
        let value = get(props, "value").unwrap_or_default();
        match (kind, name) {
            ("press", "cancel") if is_ready => self.close(false),
            ("keydown", "login") if is_ready && get(props, "key") == Some("Escape") => {
                self.close(false);
            }
            ("press", "authenticate") if is_ready => self.go_on(),
            ("change", "person") => {
                let mut people = open.request.about.people.iter();
                let found = people.position(|p| p.id.to_string() == value);
                if let Some(at) = found.filter(|_| open.is_waiting()) {
                    open.person = at;
                    open.again(String::new());
                }
            }
            ("input" | "change", _) if field == Some(open.field.to_string().as_str()) => {
                if !open.is_waiting() {
                    return true;
                }
                open.typed = Zeroizing::new(value.to_owned());
                // Without anything, it may be meant for what someone was writing in.
                if kind == "change" && has(props, "entered") && is_ready && !value.is_empty() {
                    self.go_on();
                }
            }
            _ => {}
        }
        true
    }

    /// Someone wants to try what they have typed.
    fn go_on(&mut self) {
        let Some(open) = self.open.as_mut().filter(|o| o.is_waiting()) else {
            return;
        };
        open.message = Default::default();
        if open.talk.is_some() {
            return open.answer();
        }
        self.run += 1;
        open.run = self.run;
        let user = &open.request.about.people[open.person].user;
        match (self.begin)(user, &open.request.cookie, self.run) {
            Ok(talk) => {
                open.talk = Some(talk);
                open.ask = None;
            }
            Err(e) => {
                tracing::error!("can't ask whether a password is right: {e}");
                open.again(e.to_string());
            }
        }
    }

    /// Draw what has changed. A new one only comes if `is_free`.
    pub fn draw(&mut self, is_free: bool, text_scale: f32, now: Instant, page: &mut Page) {
        for number in self.old.drain(..) {
            page.remove("view", &root(number));
        }
        if self.open.is_none() && is_free {
            self.open = self.waiting.pop_front().map(|request| {
                self.last += 1;
                Open::new(request, self.last, now)
            });
        }
        if let Some(open) = &mut self.open {
            open.update(text_scale, now, page);
        }
    }
}

impl Open {
    fn new(request: Request, number: u32, now: Instant) -> Self {
        Self {
            request,
            number,
            since: now,
            person: 0,
            typed: Secret::default(),
            field: 0,
            talk: None,
            run: 0,
            ask: Some((String::new(), true)),
            has_answered: false,
            message: Default::default(),
            commands: Vec::new(),
            focused: None,
        }
    }

    /// Whether it is their turn, and not that of the program
    fn is_waiting(&self) -> bool {
        self.ask.is_some()
    }

    fn next_field(&mut self) {
        self.typed = Secret::default();
        self.field += 1;
    }

    /// Give what was typed to the program.
    fn answer(&mut self) {
        let typed = std::mem::take(&mut self.typed);
        if let Some(talk) = &self.talk {
            talk.answer(typed);
        }
        (self.has_answered, self.ask) = (true, None);
    }

    /// It didn't work, or it is about someone else now.
    fn again(&mut self, message: String) {
        self.talk = None;
        self.has_answered = false;
        self.ask = Some((String::new(), true));
        self.message = (message, true);
        self.next_field();
    }

    fn update(&mut self, text_scale: f32, now: Instant, page: &mut Page) {
        let is_ready = now.saturating_duration_since(self.since) >= TIME_TO_READ;
        let mut content = Page::new(());
        self.draw(text_scale, is_ready, &mut content);
        if content.commands == self.commands {
            return;
        }
        page.commands.extend_from_slice(&content.commands);
        self.commands = content.commands;
        if self.is_waiting() && self.focused != Some(self.field) {
            page.focus(&self.field_id(), "");
            self.focused = Some(self.field);
        }
    }

    fn field_id(&self) -> String {
        format!("password{}-{}", self.field, self.number)
    }

    fn draw(&self, text_scale: f32, is_ready: bool, page: &mut Page) {
        let n = self.number;
        let about = &self.request.about;
        draw::overlay(&root(n), &format!("login-card-{n}"), page, |page| {
            let icon = [
                val("name", "sf:lock.fill fd:dialog-password"),
                val("size", "48"),
            ];
            page.put("icon", &format!("login-icon-{n}"), &icon);
            let message = match clean(&about.message, 300) {
                text if text.trim().is_empty() => tr!("Authentication is required").to_owned(),
                text => text,
            };
            page.text(&format!("login-title-{n}"), &message, TITLE);
            facts(about, n, page);
            self.who(page);
            self.answer_field(page);
            let (text, is_wrong) = match self.is_waiting() {
                true => (cut(self.message.0.trim(), 300), self.message.1),
                // Such as that a finger is needed instead
                false if !self.message.0.trim().is_empty() => {
                    (cut(self.message.0.trim(), 300), false)
                }
                false => (tr!("Authenticating…").to_owned(), false),
            };
            let ink = if is_wrong {
                "text-danger"
            } else {
                "text-fg-muted"
            };
            let class = format!(
                "w-full min-h-5 {}",
                if text.is_empty() { "hidden" } else { "" }
            );
            page.view(
                &format!("login-message-box-{n}"),
                class.trim_end(),
                |page| {
                    let class = format!("w-full text-sm text-center {ink}");
                    page.text(&format!("login-message-{n}"), &text, &class);
                },
            );
            self.buttons(text_scale, is_ready, page);
        });
    }

    /// Whose password it is
    fn who(&self, page: &mut Page) {
        let n = self.number;
        let people = &self.request.about.people;
        if let [person] = &people[..] {
            let text = tr!("Enter the password for {name}.", name = called(person));
            page.text(&format!("login-who-{n}"), &text, NOTE);
            return;
        }
        let options = people.iter().map(|p| format!("{}={}", p.id, called(p)));
        let mut props = vec![
            val("options", options.collect::<Vec<_>>().join("\n")),
            val("value", people[self.person].id.to_string()),
            val("class", "w-full"),
        ];
        flag_if(&mut props, "disabled", !self.is_waiting());
        page.text(
            &format!("login-who-{n}"),
            tr!("Choose a user and enter their password."),
            NOTE,
        );
        page.put("radio-group", &format!("person-{n}"), &props);
    }

    fn answer_field(&self, page: &mut Page) {
        let (text, is_secret) = match &self.ask {
            Some((text, is_secret)) => (text.trim().trim_end_matches(':'), *is_secret),
            None => ("", true),
        };
        let hint = if text.is_empty() {
            tr!("Password")
        } else {
            text
        };
        let mut props = vec![
            val("placeholder", clean(hint, 100)),
            val("events", "input,change"),
            val("spelling", "off"),
            val("class", "w-full"),
        ];
        props.extend(is_secret.then(|| val("purpose", "password")));
        flag_if(&mut props, "disabled", !self.is_waiting());
        page.put("text-field", &self.field_id(), &props);
    }

    fn buttons(&self, text_scale: f32, is_ready: bool, page: &mut Page) {
        let n = self.number;
        let labels = [tr!("Cancel"), tr!("Authenticate")];
        let (row, equal) = draw::row(&labels, text_scale).unwrap_or_default();
        let class = format!("w-full flex flex-col-reverse gap-2 pt-2 {row}");
        page.view(&format!("login-buttons-{n}"), class.trim_end(), |page| {
            let is_enabled = [is_ready, is_ready && self.is_waiting()];
            let names = ["cancel", "authenticate"];
            for ((name, label), is_enabled) in names.into_iter().zip(labels).zip(is_enabled) {
                let class = format!("w-full {equal}");
                let mut props = vec![val("label", label), val("class", class.trim_end())];
                if name == "authenticate" {
                    props.push(val("variant", "primary"));
                }
                flag_if(&mut props, "disabled", !is_enabled);
                page.put("button", &format!("{name}-{n}"), &props);
            }
        });
    }
}

/// Such as `Ana Example (ana)`
fn called(person: &Person) -> String {
    // It is on a line of its own in the options.
    let name = person.name.replace(char::is_control, " ");
    match person.name == person.user {
        true => cut(&name, 60),
        false => format!("{} ({})", cut(&name, 60), person.user),
    }
}

/// Who asks, and for what
fn facts(about: &About, n: u32, page: &mut Page) {
    let program = match about.program.as_str() {
        "" => tr!("Requested by an unknown program").to_owned(),
        program => tr!("Requested by {program}", program = cut(program, 200)),
    };
    let command = match about.command.as_str() {
        "" => String::new(),
        command => tr!("Command: {command}", command = cut(command, 400)),
    };
    let action = cut(&about.action, 120);
    let action = match about.vendor.trim() {
        "" => action,
        vendor => tr!("{action}, from {vendor}", action, vendor = cut(vendor, 80)),
    };
    let all = [
        ("command", command),
        ("program", program),
        ("action", action),
    ];
    for (name, text) in all.iter().filter(|(_, text)| !text.is_empty()) {
        page.text(&format!("login-{name}-{n}"), text, PROGRAM);
    }
}
