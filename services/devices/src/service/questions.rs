//! What only people can answer. All of it is in alerts that nobody from afar can press, see “Only people” in
//! `PERMISSIONS.md`. What is about our own devices also asks for the password of this computer.

use std::time::{Duration, Instant};

use byo::Prop;
use byo::tree::PropValue;
use byo_kit::alert::{Alert, Answer};
use byo_kit::out::val;
use byo_kit::props::get;
use byo_link::frame::Class;
use byo_link::grants::Feature;
use byo_link::{AccountId, DeviceId, TransportId};
use zeroize::Zeroizing;

use super::streams::What;
use super::{Service, now};

/// How many questions there can be, and how many about the same device
const MOST: usize = 4;
const MOST_EACH: usize = 2;
/// How long a stream waits for someone, and how long everything else does
const STREAM: Duration = Duration::from_secs(120);
const LONG: Duration = Duration::from_secs(600);
const APP: &str = "org.byo.Devices";
/// How many wrong passwords of this computer end a question
const TRIES: u32 = 3;

pub(super) struct Question {
    pub about: About,
    until: Instant,
    /// Shown above the rest, such as after a wrong password
    note: String,
    tries: u32,
    /// This computer has no password, or none that anyone can check, so a button has to be enough.
    is_plain: bool,
    /// What they have agreed to is only for one thing.
    is_once: bool,
    /// Someone has answered, and it takes a moment to know whether that was right.
    is_busy: bool,
}

pub(super) enum About {
    Stream(u64),
    /// Someone wants to use another device, which asks for the passphrase.
    Passphrase(u64),
    /// Choose one: what was typed the first time
    NewPassphrase {
        seq: u64,
        first: Option<Zeroizing<String>>,
    },
    /// One with digits that has begun elsewhere
    Pair(u64),
    InPerson(InPerson),
    /// Our account was recovered on another device.
    Rejoin,
    /// A device that was in the account before it was recovered here wants to be in it again.
    Return(DeviceId),
    /// The passphrase for remote access, to manage other devices
    Manage,
    /// Someone asks for help: their device and their number for it.
    Help {
        key: TransportId,
        number: u64,
        control: bool,
    },
    /// Whoever helps here wants to change something that takes an administrator.
    Elevate(u64),
}

/// What needs the password of this computer
pub(super) enum InPerson {
    /// This other device is really ours.
    Confirm {
        seq: u64,
        device: DeviceId,
    },
    Kit {
        seq: u64,
    },
    Rejoin,
    /// A team whose code was entered here wants to manage this device.
    Team {
        number: u64,
    },
    /// The adult who has set up this device for a child wants to manage it.
    Raised {
        adult: AccountId,
    },
    /// A request that changes who can get at the account
    Do {
        kind: String,
        seq: u64,
        props: Vec<Prop>,
    },
}

/// How a feature is asked about, after the name of whoever wants it
fn wish(feature: Feature) -> &'static str {
    match feature.name() {
        "clipboard" => "use your clipboard",
        "send" => "send you something",
        "continue" => "continue what you’re doing",
        "notifications" => "see your notifications",
        "settings" => "use the same settings",
        "print" => "print here",
        "shares" => "use your shared folders",
        "sync" => "sync a folder with this device",
        "media" => "control what is playing",
        "play" => "play something here",
        "screen" => "see your screen",
        "control" => "control this device",
        "app" => "use an app together",
        "shell" => "use your files, apps and terminal",
        "agents" => "use your agents",
        "search" => "search your files",
        "store" => "store backups here",
        "chat" => "send you messages",
        "presence" => "see when you’re online",
        _ => "use this device",
    }
}

#[cfg(test)]
impl Question {
    pub fn is_wrong_once(&self) -> bool {
        self.tries == 1 && !self.is_busy
    }
}

impl Service {
    pub(super) fn can_ask(&self, device: &DeviceId) -> bool {
        let about = |q: &&Question| match &q.about {
            About::Stream(stream) => {
                let peer = self.streams.get(stream).map(|s| s.peer);
                peer.and_then(|p| self.peer(&p))
                    .is_some_and(|p| p.device == *device)
            }
            _ => false,
        };
        let streams = self
            .questions
            .values()
            .filter(|q| matches!(q.about, About::Stream(_)));
        streams.count() < MOST && self.questions.values().filter(about).count() < MOST_EACH
    }

    /// The app itself asks about what someone has begun there.
    pub(super) fn is_app_open(&self) -> bool {
        let apps = self.tree.objects_of_type("app");
        apps.iter()
            .any(|a| matches!(a.props.get("app-id"), Some(PropValue::Str(id)) if id == APP))
    }

    pub(super) fn is_asked_in_person(&self) -> bool {
        let is = |q: &Question| {
            matches!(
                q.about,
                About::InPerson(_) | About::Rejoin | About::NewPassphrase { .. }
            )
        };
        self.questions.values().any(is)
    }

    pub(super) fn ask(&mut self, about: About) -> u64 {
        let number = self.number();
        let time = match about {
            About::Stream(_) | About::Elevate(_) => STREAM,
            _ => LONG,
        };
        let is_long = matches!(about, About::Rejoin | About::Return(_));
        let question = Question {
            about,
            until: Instant::now() + if is_long { time * 144 } else { time },
            note: String::new(),
            tries: 0,
            is_plain: false,
            is_once: false,
            is_busy: false,
        };
        self.questions.insert(number, question);
        self.draw_question(number);
        number
    }

    /// Ask in person: whoever controls this device from afar loses it first.
    pub(super) fn ask_in_person(&mut self, about: InPerson) {
        let number = self.ask(About::InPerson(about));
        if self.end_remote_hands()
            && let Some(question) = self.questions.get_mut(&number)
        {
            question.note = "Screen sharing was stopped for this question.".into();
            self.draw_question(number);
        }
    }

    pub(super) fn tick_questions(&mut self) {
        let time = Instant::now();
        let is_gone = |q: &Question| match &q.about {
            About::Stream(stream) => !self.streams.contains_key(stream),
            About::Pair(invite) => !self.invites.contains_key(invite),
            _ => false,
        };
        let over = self
            .questions
            .iter()
            .filter(|(_, q)| q.until <= time || is_gone(q));
        for number in over.map(|(n, _)| *n).collect::<Vec<_>>() {
            if let Some(question) = self.end_question(number) {
                self.refuse(question.about, "unanswered");
            }
        }
    }

    /// It isn't shown any more.
    pub(super) fn end_question(&mut self, number: u64) -> Option<Question> {
        let question = self.questions.remove(&number)?;
        self.out
            .page(|page| page.remove("alert", &format!("q{number}")));
        Some(question)
    }

    pub(super) fn end_questions(&mut self, is_over: impl Fn(&About) -> bool) {
        let over = self.questions.iter().filter(|(_, q)| is_over(&q.about));
        for number in over.map(|(n, _)| *n).collect::<Vec<_>>() {
            self.end_question(number);
        }
    }

    fn name_of(&self, device: &DeviceId) -> String {
        self.name_of_device(device)
            .unwrap_or_else(|| "Unnamed Device".into())
    }

    fn draw_question(&self, number: u64) {
        let Some(question) = self.questions.get(&number) else {
            return;
        };
        let Some(alert) = self.alert(question) else {
            return;
        };
        // `here` can't be pressed from afar either while someone is helped, see “Help and management”.
        let is_here = !matches!(question.about, About::Stream(_));
        let people = if is_here { "here" } else { "true" };
        let alert = alert.with("app-id", APP).with("only-people", people);
        self.out.page(|page| alert.put(&format!("q{number}"), page));
    }

    fn alert(&self, question: &Question) -> Option<Alert> {
        let note = |text: &str| match &*question.note {
            "" => text.to_owned(),
            note => format!("{note}\n\n{text}"),
        };
        let password = |alert: Alert, hint: &str| alert.field("", hint).with("purpose", "password");
        Some(match &question.about {
            About::Stream(stream) => {
                let there = self.streams.get(stream)?;
                let What::Waiting { feature, header } = &there.what else {
                    return None;
                };
                let who = self.who_is(&there.peer)?;
                let shown = self.shown_peer(&who, Some(*feature));
                let name = match shown.own {
                    true => shown.name.clone(),
                    false => shown.person_name.clone(),
                };
                let mut text = match shown.own {
                    true => "This is one of your devices.".to_owned(),
                    false => format!("From the device “{}”.", shown.name),
                };
                if header.class == Class::Bulk && self.is_metered() {
                    text.push_str(" This network may charge for data.");
                }
                Alert::new(&format!("Let “{name}” {}?", wish(*feature)))
                    .text(&note(&text))
                    .button("yes", "Allow")
                    .button("cancel", "Don’t Allow")
            }
            About::Passphrase(wanted) => {
                let name = self.name_of(&self.wanted_device(*wanted)?);
                let text = "Enter your passphrase for remote access. It isn’t sent to the other device. You can also allow this on that one.";
                let alert = Alert::new(&format!("Use “{name}” from here?")).text(&note(text));
                password(alert, "Passphrase")
                    .button("yes", "Continue")
                    .button("there", "Ask on the Other Device")
                    .cancel()
            }
            About::NewPassphrase { first: None, .. } => {
                let text = "It is asked for when one of your devices wants to control another one from afar. Don’t use the password of your account.";
                let alert = Alert::new("Choose a Passphrase for Remote Access").text(&note(text));
                password(alert, "Passphrase")
                    .button("yes", "Continue")
                    .cancel()
            }
            About::NewPassphrase { .. } => {
                let alert = Alert::new("Enter the Passphrase Again").text(&question.note);
                password(alert, "Passphrase")
                    .button("yes", "Set Passphrase")
                    .cancel()
            }
            About::Pair(invite) => {
                let invite = self.invites.get(invite)?;
                let digits = super::pair::spaced(&invite.digits);
                let (title, button) = match invite.is_for_person() {
                    true if invite.is_for_help() && invite.wants_control() => (
                        format!("Let “{}” see and control this device?", invite.name),
                        "Allow",
                    ),
                    true if invite.is_for_help() => {
                        (format!("Let “{}” see your screen?", invite.name), "Allow")
                    }
                    true if invite.child_name().is_some_and(|n| !n.is_empty()) => {
                        let name = invite.child_name().unwrap_or_default();
                        (format!("Set up “{}” for “{name}”?", invite.name), "Set Up")
                    }
                    true if invite.child_name().is_some() => (
                        format!("Set up this device for a child of “{}”?", invite.name),
                        "Set Up",
                    ),
                    true => (format!("Connect with “{}”?", invite.name), "Connect"),
                    false => (
                        format!("Add “{}” to your devices?", invite.name),
                        "Add Device",
                    ),
                };
                let text = match (&*digits, invite.is_for_person()) {
                    ("", _) if invite.is_for_help() => {
                        "They have entered your code. Only allow this if you know them.".into()
                    }
                    ("", _) => String::new(),
                    (digits, true) => {
                        format!("Both devices have to show the same number: {digits}")
                    }
                    (digits, false) => format!(
                        "It has to show the same number: {digits}. If you aren’t adding a device, someone else may know your password."
                    ),
                };
                let no = match invite.is_for_help() {
                    true => "Don’t Allow",
                    false => "Don’t Add",
                };
                Alert::new(&title)
                    .text(&note(&text))
                    .button("yes", button)
                    .button("cancel", no)
            }
            About::Manage => {
                let whom = self.whom_to_manage()?;
                let text = "Enter your passphrase for remote access. What you do is written to a log there.";
                let alert = Alert::new(&format!("Manage {whom}?")).text(&note(text));
                password(alert, "Passphrase")
                    .button("yes", "Continue")
                    .cancel()
            }
            About::Help { key, control, .. } => {
                let who = self.who_is(key)?;
                let name = self.name_of_person(&who.person)?;
                let text = match control {
                    true => {
                        "You can see and control the screen of their device until one of you ends this."
                    }
                    false => "You can see the screen of their device until one of you ends this.",
                };
                Alert::new(&format!("Help “{name}”?"))
                    .text(&note(text))
                    .button("yes", "Help")
                    .button("cancel", "Not Now")
            }
            About::Elevate(number) => {
                let name = self.who_wants_access(*number)?;
                let title = format!("Allow “{name}” to make administrator changes?");
                let text = "They can then press everything that is usually only for people at this device, except who can get in to it.";
                let alert = match question.is_plain {
                    true => Alert::new(&title).text(&note(text)),
                    false => {
                        let text =
                            format!("{text} Enter the password of this computer to continue.");
                        password(Alert::new(&title).text(&note(&text)), "Password")
                    }
                };
                alert
                    .button("once", "Only This Once")
                    .button("yes", "For This Session")
                    .button("cancel", "Don’t Allow")
            }
            About::InPerson(what) => {
                let (title, text, button) = match what {
                    InPerson::Team { number } => (
                        format!("Let “{}” manage this device?", self.offered_team(*number)?),
                        "Also when nobody is here, its administrators can install apps and updates, read the logs and restart this device.",
                        "Allow",
                    ),
                    InPerson::Raised { adult } => (
                        format!("Let “{}” manage this device?", self.name_of_person(adult)?),
                        "Also when nobody is here, they can control it, install apps and updates, read its logs and restart it. This is recommended for a child’s device.",
                        "Allow",
                    ),
                    InPerson::Confirm { device, .. } => (
                        format!("Is “{}” yours?", self.name_of(device)),
                        "It can then use everything here that your own devices may use.",
                        "Confirm",
                    ),
                    InPerson::Kit { .. } => (
                        "Create a Recovery Kit?".into(),
                        "Whoever has it can get in to your account.",
                        "Create",
                    ),
                    InPerson::Do { kind, props, .. } => self.about_request(kind, props)?,
                    InPerson::Rejoin => (
                        "Rejoin Your Account?".into(),
                        "This device and the one with which the account was recovered can use each other again.",
                        "Rejoin",
                    ),
                };
                if question.is_plain {
                    return Some(
                        Alert::new(&title)
                            .text(&note(text))
                            .button("yes", button)
                            .cancel(),
                    );
                }
                let text = format!("{text} Enter the password of this computer to continue.");
                let alert = Alert::new(&title).text(&note(&text));
                password(alert, "Password").button("yes", button).cancel()
            }
            About::Rejoin => {
                let name = self.recovered_with()?;
                let account = self.log.as_ref().map(|l| l.state().name.clone());
                let title = format!(
                    "{}’s account was recovered on “{name}”",
                    account.unwrap_or_default()
                );
                let text = "Until this device rejoins, it gives the other one nothing. If you didn’t do this, someone else may have got in to your account.";
                Alert::new(&title)
                    .text(text)
                    .button("yes", "Rejoin…")
                    .button("cancel", "Not Now")
                    .danger("no", "This Wasn’t Me")
            }
            About::Return(device) => {
                let name = self.returning_name(device)?;
                Alert::new(&format!("Let “{name}” rejoin your account?"))
                    .text("It was in the account before you recovered it. Don’t allow this if you have lost that device.")
                    .button("yes", "Allow")
                    .button("cancel", "Don’t Allow")
            }
        })
    }

    /// Title, text and button
    fn about_request(
        &self,
        kind: &str,
        props: &[Prop],
    ) -> Option<(String, &'static str, &'static str)> {
        let device = || {
            let id = get(props, "device")?.rsplit(':').next()?.parse().ok()?;
            Some(self.name_of(&id))
        };
        Some(match kind {
            "allow-management" | "forbid-management" => self.about_managers(kind, props)?,
            "lost" if get(props, "do") == Some("lock") => (
                format!("Lock “{}” as a lost device?", device()?),
                "It is locked as soon as it is online, and your other devices give it nothing until you say that you found it.",
                "Lock",
            ),
            "lost" if get(props, "do") == Some("found") => (
                format!("Did you find “{}”?", device()?),
                "It can use your other devices again.",
                "Mark as Found",
            ),
            "delete-account" => (
                "Delete your account?".into(),
                "All your devices are signed out, and what is synced to them from your other devices is deleted there. This can’t be undone.",
                "Delete Account",
            ),
            "remove" | "lost" => (
                format!("Remove “{}” from your account?", device()?),
                "It gets nothing from your other devices anymore, and what is synced there is deleted.",
                "Remove",
            ),
            "trust" => {
                let name = self.people.notes.person(&self.person(props)?)?.name;
                (
                    format!("Let “{name}” help you get back in?"),
                    "Together with your server or another person you trust, they could get in to your account.",
                    "Allow",
                )
            }
            "set-password" => (
                "Set a password for getting back in?".into(),
                "Whoever knows it and can read your email can get in to your account if none of your devices refuses.",
                "Set Password",
            ),
            "set-passphrase" => (
                "Choose a passphrase for remote access?".into(),
                "With it, your other devices can control this one from afar.",
                "Continue",
            ),
            "role" | "remove-member" | "invite-member" | "join-group" | "limit" => {
                self.about_group(kind, props)?
            }
            _ => return None,
        })
    }

    // -- Answers -------------------------------------------------------------------------------------------

    pub(super) fn pressed(&mut self, kind: &str, seq: u64, id: &str, props: &[Prop]) {
        let is_known = matches!(kind, "press" | "close" | "activate" | "ping" | "change");
        let handled = [val("handled", is_known.to_string())];
        self.out.batch(|em| em.ack(kind, seq, &handled));
        let id = id.rsplit(':').next().unwrap_or_default();
        match kind {
            "press" => {
                let number = id.strip_prefix('q').and_then(|n| n.parse().ok());
                if let Some(number) = number {
                    self.answered(number, props);
                }
            }
            "change" if id == "gives-notifications" => {
                self.gives_notifications = get(props, "value") == Some("true");
                self.dirty.shown = true;
                // Streams that are open end at once.
                self.review();
                self.greet_all();
            }
            "activate" | "close" if matches!(id, "ring" | "lost") || id.starts_with("n") => {
                self.out.page(|page| page.remove("notification", id));
                if kind == "activate" {
                    self.open_app(id, get(props, "from"));
                }
            }
            _ => {}
        }
    }

    fn answered(&mut self, number: u64, props: &[Prop]) {
        let answer = Answer::of(props);
        let Some(question) = self.questions.get_mut(&number).filter(|q| !q.is_busy) else {
            return;
        };
        let text = Zeroizing::new(answer.text.to_owned());
        let is_access = matches!(question.about, About::Elevate(_));
        let is_once = is_access && answer.button == "once";
        let is_yes = answer.button == "yes" || is_once;
        let is_checked =
            (is_access || matches!(question.about, About::InPerson(_))) && !question.is_plain;
        if is_yes && is_checked {
            question.is_once = is_once;
            question.is_busy = true;
            let check = self.outside.password.clone();
            return self.work(move || {
                let result = check(&text);
                move |service: &mut Self| service.password_checked(number, result)
            });
        }
        let button = answer.button.to_owned();
        let Some(question) = self.end_question(number) else {
            return;
        };
        match question.about {
            About::Stream(stream) => self.answer_stream(stream, is_yes),
            About::Passphrase(wanted) => match &*button {
                "yes" => self.passphrase_typed(wanted, text),
                "there" => self.open_wanted(wanted),
                _ => self.refuse(question.about, "cancelled"),
            },
            About::NewPassphrase { seq, first } if is_yes => match first {
                None => self.first_passphrase(seq, text),
                Some(first) if first == text => self.set_passphrase(seq, first),
                Some(_) => {
                    let first = None;
                    let next = self.ask(About::NewPassphrase { seq, first });
                    self.note(next, "The passphrases weren’t the same.");
                }
            },
            About::Pair(invite) => match is_yes {
                true => self.confirm_invite(invite),
                false => self.cancel_invite(invite),
            },
            About::Rejoin => match &*button {
                "yes" => self.ask_in_person(InPerson::Rejoin),
                "no" => self.refuse_elsewhere(),
                _ => {}
            },
            About::Return(device) => self.let_return(&device, is_yes),
            About::InPerson(what) if is_yes => self.done_in_person(what),
            About::Manage if is_yes => self.session_typed(text),
            About::Help {
                key,
                number,
                control,
            } => self.answer_help(&key, number, control, is_yes),
            About::Elevate(number) if is_yes => self.give_access(number, is_once),
            other => self.refuse(other, "cancelled"),
        }
    }

    pub(super) fn note(&mut self, number: u64, note: &str) {
        if let Some(question) = self.questions.get_mut(&number) {
            question.note = note.to_owned();
        }
        self.draw_question(number);
    }

    fn password_checked(&mut self, number: u64, result: Result<bool, String>) {
        let Some(question) = self.questions.get_mut(&number) else {
            return;
        };
        question.is_busy = false;
        question.tries += 1;
        let why = match result {
            Ok(true) => {
                let question = self.end_question(number);
                match question.map(|q| (q.about, q.is_once)) {
                    Some((About::InPerson(what), _)) => self.done_in_person(what),
                    Some((About::Elevate(number), is_once)) => self.give_access(number, is_once),
                    _ => {}
                }
                return;
            }
            Ok(false) => "The password is incorrect.".to_owned(),
            Err(why) => {
                tracing::warn!("nobody can check the password of this computer: {why}");
                question.is_plain = true;
                String::new()
            }
        };
        if question.tries >= TRIES {
            if let Some(question) = self.end_question(number) {
                self.refuse(question.about, "denied");
            }
            return;
        }
        // The field has to be empty again, so it is a new alert.
        self.out
            .page(|page| page.remove("alert", &format!("q{number}")));
        self.note(number, &why);
    }

    fn done_in_person(&mut self, what: InPerson) {
        match what {
            InPerson::Confirm { seq, device } => {
                let error = self.confirm_device(&device).err();
                match error {
                    None => self.respond("confirm-device", seq, &[]),
                    Some(error) => self.fail("confirm-device", seq, error),
                }
            }
            InPerson::Kit { seq } => self.give_kit(seq),
            InPerson::Rejoin => self.rejoin(),
            InPerson::Team { number } => self.team_agreed(number),
            InPerson::Raised { adult } => self.child_agreed(&adult),
            InPerson::Do { kind, seq, props } => self.request_agreed(&kind, seq, &props),
        }
    }

    /// From now on, that device is really ours.
    pub(super) fn confirm_device(&mut self, device: &DeviceId) -> Result<(), &'static str> {
        let log = self.log.as_ref().ok_or("not-ready")?;
        let there = log.state().devices.get(device).ok_or("unknown")?;
        self.kept.confirmed.confirm(there);
        self.dirty.kept = true;
        self.dirty.shown = true;
        self.dirty.network = true;
        self.greet_all();
        self.send_notes();
        self.send_ways();
        self.send_remote();
        for peer in self.talking() {
            self.greet_groups(&peer);
        }
        Ok(())
    }

    /// Nobody has said yes.
    fn refuse(&mut self, about: About, why: &'static str) {
        match about {
            About::Stream(stream) => match why {
                "unanswered" => self.nobody_answered(stream),
                _ => self.answer_stream(stream, false),
            },
            About::Passphrase(wanted) => self.drop_wanted(wanted),
            About::NewPassphrase { seq, .. } => self.fail("set-passphrase", seq, why),
            About::Pair(invite) => self.cancel_invite(invite),
            About::InPerson(InPerson::Confirm { seq, .. }) => self.fail("confirm-device", seq, why),
            About::InPerson(InPerson::Kit { seq }) => self.fail("recovery-kit", seq, why),
            About::InPerson(InPerson::Do { kind, seq, .. }) => self.fail(&kind, seq, why),
            About::Manage => self.no_session(why),
            About::Help {
                key,
                number,
                control,
            } => self.answer_help(&key, number, control, false),
            About::Elevate(number) => self.refuse_access(number),
            About::InPerson(InPerson::Team { number }) => self.setup_failed(number, why),
            About::InPerson(InPerson::Rejoin | InPerson::Raised { .. })
            | About::Rejoin
            | About::Return(_) => {}
        }
    }

    // -- Notifications ---------------------------------------------------------------------------------------

    pub(super) fn notify(&mut self, summary: &str, body: &str) {
        let number = self.number();
        let props = notification(summary, body);
        self.out
            .page(|page| page.put("notification", &format!("n{number}"), &props));
        tracing::info!("told someone at {}: {summary}", now());
    }

    pub(super) fn ring_here(&mut self, from: &str) {
        let mut props = notification(
            "Someone is looking for this device",
            &format!("From “{from}”"),
        );
        props.push(val("urgency", "critical"));
        props.push(val("timeout", "0"));
        self.out
            .page(|page| page.put("notification", "ring", &props));
        let text = [val(
            "text",
            format!("This is the device that you are looking for. {from} is calling."),
        )];
        // Loud enough to be found, also by those who don't know the sound of a notification
        self.out
            .page(|page| page.message("speak", "speech:main", &text));
    }

    pub(super) fn show_lost(&self, from: &str, message: &str) {
        let body = match message {
            "" => format!("From “{from}”"),
            message => message.to_owned(),
        };
        let mut props = notification("This device was reported as lost", &body);
        props.push(val("urgency", "critical"));
        props.push(val("timeout", "0"));
        self.out
            .page(|page| page.put("notification", "lost", &props));
    }

    fn open_app(&mut self, id: &str, from: Option<&str>) {
        if id == "ring" {
            return self
                .out
                .page(|page| page.message("stop", "speech:main", &[]));
        }
        let opener = self
            .tree
            .objects_of_type("opener")
            .first()
            .map(|o| o.id.clone());
        let Some(opener) = opener else {
            return;
        };
        self.seq += 1;
        let seq = self.seq;
        let mut props = vec![val("url", "byo-devices:")];
        props.extend(from.map(|f| val("from", f)));
        self.out
            .batch(|em| em.request("open", seq, &opener, &props));
    }
}

fn notification(summary: &str, body: &str) -> Vec<Prop> {
    vec![
        val("app", "Devices"),
        val("app-id", APP),
        val("icon", "fd:computer-laptop"),
        val("summary", summary),
        val("body", body),
        val("default", "true"),
    ]
}
