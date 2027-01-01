//! What only people can answer. Whether another device may use something here is asked by `byo-permissions`, like what apps want.
//! The rest is in alerts of our own that nobody from afar can press, see “Only people” in `PERMISSIONS.md`. What is about our own
//! devices also asks for the password of this computer.

use std::time::{Duration, Instant};

use byo::Prop;
use byo::tree::PropValue;
use byo_kit::alert::{Alert, Answer};
use byo_kit::out::{clean, flag, val};
use byo_kit::props::{get, has};
use byo_kit::{tr, trn};
use byo_link::frame::Class;
use byo_link::grants::{Answer as Answers, Decision, Feature};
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
/// Settings shows the same questions as that one.
const SETTINGS: &str = "org.byo.Preferences";
/// How many wrong passwords of this computer end a question
const TRIES: u32 = 3;
/// What `byo-permissions` asks for us, and what the IDs of those begin with
const PERMISSION: &str = "permission-question";
const PERMISSION_ID: &str = "question";
/// What can be allowed together with adding a device of one's own. These are asked about once.
const WITH_SETUP: [Feature; 5] = [
    Feature::Shell,
    Feature::Screen,
    Feature::Control,
    Feature::Search,
    Feature::Agents,
];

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
    /// `byo-permissions` shows it, and answers with `?decide`.
    is_permission: bool,
}

/// What someone has said to a question about a feature
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decided {
    /// Also from now on, if that is possible for the feature
    Allow,
    /// Only this stream, and nothing is remembered.
    Once,
    Deny,
    /// Not now, but it may be asked again.
    Later,
}

impl Decided {
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "allow" => Self::Allow,
            "once" => Self::Once,
            "deny" => Self::Deny,
            "later" => Self::Later,
            _ => return None,
        })
    }

    pub fn is_yes(self) -> bool {
        matches!(self, Self::Allow | Self::Once)
    }
}

/// What `allow` in a request says can be used without asking. Anything that doesn't belong there is an error.
pub(super) fn allowed_with_setup(props: &[Prop]) -> Result<Vec<Feature>, &'static str> {
    if !has(props, "allow") {
        return Ok(Vec::new());
    }
    let mut all = Vec::new();
    let words = get(props, "allow").ok_or("wrong")?;
    for word in words
        .split([',', ' '])
        .map(str::trim)
        .filter(|w| !w.is_empty())
    {
        let feature = Feature::parse(word)
            .filter(|f| WITH_SETUP.contains(f))
            .ok_or("wrong")?;
        if !all.contains(&feature) {
            all.push(feature);
        }
    }
    Ok(all)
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
    /// The new device of our recovered account wants to read the backups that this one stores.
    Reading(DeviceId),
    /// The passphrase for remote access, to manage other devices
    Manage,
    /// Someone asks for help: their device and their number for it.
    Help {
        key: TransportId,
        number: u64,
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
        /// What it can use without asking from then on
        allows: Vec<Feature>,
    },
    Kit {
        seq: u64,
    },
    Rejoin {
        allows: Vec<Feature>,
    },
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

/// As much of a name as the title of a question has space for
fn cut_name(name: &str) -> String {
    let name = clean(name, 200);
    match name.chars().count() > 60 {
        true => name.chars().take(59).chain(['…']).collect(),
        false => name,
    }
}

/// How a feature is asked about
fn wish(name: &str, feature: Feature) -> String {
    match feature.name() {
        "clipboard" => tr!("Allow “{name}” to use your clipboard?", name),
        "send" => tr!("Allow “{name}” to send you something?", name),
        "continue" => tr!("Allow “{name}” to continue what you’re doing?", name),
        "notifications" => tr!("Allow “{name}” to see your notifications?", name),
        "settings" => tr!("Allow “{name}” to use the same settings?", name),
        "print" => tr!("Allow “{name}” to print here?", name),
        "shares" => tr!("Allow “{name}” to use your shared folders?", name),
        "sync" => tr!("Allow “{name}” to sync a folder with this device?", name),
        "media" => tr!("Allow “{name}” to control what is playing?", name),
        "play" => tr!("Allow “{name}” to play something here?", name),
        "screen" => tr!("Allow “{name}” to see your screen?", name),
        "control" => tr!("Allow “{name}” to control this device?", name),
        "app" => tr!("Allow “{name}” to use an app together?", name),
        "shell" => tr!("Allow “{name}” to use your files, apps and terminal?", name),
        "agents" => tr!("Allow “{name}” to use your agents?", name),
        "search" => tr!("Allow “{name}” to search your files?", name),
        "store" => tr!("Allow “{name}” to store backups here?", name),
        "chat" => tr!("Allow “{name}” to send you messages?", name),
        "presence" => tr!("Allow “{name}” to see when you’re online?", name),
        _ => tr!("Allow “{name}” to use this device?", name),
    }
}

#[cfg(test)]
impl Question {
    pub fn is_wrong_once(&self) -> bool {
        self.tries == 1 && !self.is_busy
    }

    pub fn is_permission(&self) -> bool {
        self.is_permission
    }

    pub fn is_busy(&self) -> bool {
        self.is_busy
    }

    /// As if nobody had answered for that long
    pub fn run_out(&mut self) {
        self.until = Instant::now();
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
        !self.apps.is_empty()
    }

    pub(super) fn follow_apps(&mut self) {
        let is_app =
            |id: &PropValue| matches!(id, PropValue::Str(id) if id == APP || id == SETTINGS);
        let apps = self.tree.objects_of_type("app").into_iter();
        let apps = apps
            .filter(|a| a.props.get("app-id").is_some_and(is_app))
            .map(|a| a.id.clone())
            .collect();
        if apps != self.apps {
            self.apps = apps;
            self.leave_invites();
        }
    }

    pub(super) fn is_asked_in_person(&self) -> bool {
        let is = |q: &Question| match &q.about {
            About::InPerson(_) | About::Rejoin | About::NewPassphrase { .. } => true,
            // Whoever helps here already doesn't decide who else can.
            About::Pair(_) => q.is_permission,
            _ => false,
        };
        self.questions.values().any(is)
    }

    pub(super) fn ask(&mut self, about: About) -> u64 {
        let number = self.number();
        let time = match about {
            About::Stream(_) | About::Elevate(_) => STREAM,
            _ => LONG,
        };
        let is_long = matches!(about, About::Rejoin | About::Return(_) | About::Reading(_));
        let is_permission = match &about {
            About::Stream(_) => true,
            About::Pair(invite) => self.invites.get(invite).is_some_and(|i| i.is_for_help()),
            _ => false,
        };
        let question = Question {
            about,
            until: Instant::now() + if is_long { time * 144 } else { time },
            note: String::new(),
            tries: 0,
            is_plain: false,
            is_once: false,
            is_busy: false,
            is_permission,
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
            question.note = tr!("Screen sharing was stopped for this question.").into();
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
        self.out.page(|page| match question.is_permission {
            true => page.remove(PERMISSION, &format!("{PERMISSION_ID}{number}")),
            false => page.remove("alert", &format!("q{number}")),
        });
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
            .unwrap_or_else(|| tr!("Unnamed Device").into())
    }

    pub(super) fn draw_question(&self, number: u64) {
        let Some(question) = self.questions.get(&number) else {
            return;
        };
        if question.is_permission {
            if let Some(props) = self.permission(question) {
                let id = format!("{PERMISSION_ID}{number}");
                self.out.page(|page| page.put(PERMISSION, &id, &props));
            }
            return;
        }
        let Some(alert) = self.alert(question) else {
            return;
        };
        // `here` can't be pressed from afar either while someone is helped, see “Help and management”.
        let alert = alert.with("app-id", APP).with("only-people", "here");
        self.out.page(|page| alert.put(&format!("q{number}"), page));
    }

    /// What `byo-permissions` needs to know to ask whether another device can use something here
    fn permission(&self, question: &Question) -> Option<Vec<Prop>> {
        const LONGEST: usize = 200;
        let mut code = String::new();
        let (key, name, wish, note, is_once) = match &question.about {
            About::Stream(stream) => {
                let there = self.streams.get(stream)?;
                let What::Waiting { feature, header } = &there.what else {
                    return None;
                };
                let who = self.who_is(&there.peer)?;
                let shown = self.shown_peer(&who, Some(*feature));
                let (name, mut note) = match shown.own {
                    true => (shown.name, tr!("This is one of your devices.").to_owned()),
                    false => (
                        shown.person_name,
                        tr!("From the device “{device}”.", device = shown.name),
                    ),
                };
                if header.class == Class::Bulk && self.is_metered() {
                    note.push(' ');
                    note.push_str(tr!("This network may charge for data."));
                }
                let is_once = self.decision(&who, *feature) == Decision::Ask { once: false };
                let wish = wish(&cut_name(&name), *feature);
                (Some(there.peer), name, wish, note, is_once)
            }
            About::Pair(invite) => {
                let invite = self.invites.get(invite)?;
                let wish = tr!(
                    "Allow “{name}” to see your screen?",
                    name = cut_name(&invite.name)
                );
                code = super::pair::spaced(&invite.digits);
                let note = match code.is_empty() {
                    true => tr!("They have entered your code. Only allow this if you know them."),
                    false => tr!("Only allow this if both devices show the same number."),
                }
                .to_owned();
                let key = invite.peer(&self.streams);
                (key, invite.name.clone(), wish, note, true)
            }
            _ => return None,
        };
        // The device of someone who helps with a code may be one that we don't know.
        let device = key.as_ref().and_then(|k| self.device(k));
        let mut props: Vec<Prop> = device
            .map(|d| {
                vec![
                    val("device", d.id.to_string()),
                    val("kind", clean(&d.kind, LONGEST)),
                ]
            })
            .unwrap_or_default();
        props.extend([
            val("name", clean(&name, LONGEST)),
            val("question", wish),
            val("note", note),
        ]);
        props.extend((!code.is_empty()).then(|| val("code", code)));
        props.extend(is_once.then(|| flag("once")));
        Some(props)
    }

    fn alert(&self, question: &Question) -> Option<Alert> {
        let note = |text: &str| match &*question.note {
            "" => text.to_owned(),
            note => format!("{note}\n\n{text}"),
        };
        let password = |alert: Alert, hint: &str| alert.field("", hint).with("purpose", "password");
        Some(match &question.about {
            About::Stream(_) => return None,
            About::Passphrase(wanted) => {
                let name = self.name_of(&self.wanted_device(*wanted)?);
                let text = tr!(
                    "Enter your passphrase for remote access. It isn’t sent to the other device. You can also allow this on that one."
                );
                let alert = Alert::new(&tr!("Use “{name}” from here?", name)).text(&note(text));
                password(alert, tr!("Passphrase"))
                    .button("yes", tr!("Continue"))
                    .button("there", tr!("Ask on the Other Device"))
                    .cancel()
            }
            About::NewPassphrase { first: None, .. } => {
                let text = tr!(
                    "It is asked for when one of your devices wants to control another one from afar. Don’t use the password of your account."
                );
                let alert =
                    Alert::new(tr!("Choose a Passphrase for Remote Access")).text(&note(text));
                password(alert, tr!("Passphrase"))
                    .button("yes", tr!("Continue"))
                    .cancel()
            }
            About::NewPassphrase { .. } => {
                let alert = Alert::new(tr!("Enter the Passphrase Again")).text(&question.note);
                password(alert, tr!("Passphrase"))
                    .button("yes", tr!("Set Passphrase"))
                    .cancel()
            }
            About::Pair(invite) => {
                let invite = self.invites.get(invite)?;
                let digits = super::pair::spaced(&invite.digits);
                let (title, button) = match invite.is_for_person() {
                    true if invite.child_name().is_some_and(|n| !n.is_empty()) => {
                        let name = invite.child_name().unwrap_or_default();
                        (
                            tr!(
                                "Set up “{device}” for “{name}”?",
                                device = &*invite.name,
                                name
                            ),
                            tr!("Set Up"),
                        )
                    }
                    true if invite.child_name().is_some() => (
                        tr!(
                            "Set up this device for a child of “{name}”?",
                            name = &*invite.name
                        ),
                        tr!("Set Up"),
                    ),
                    true => (
                        tr!("Connect with “{name}”?", name = &*invite.name),
                        tr!("Connect"),
                    ),
                    false => (
                        tr!("Add “{device}” to your devices?", device = &*invite.name),
                        tr!("Add Device"),
                    ),
                };
                let text = match (&*digits, invite.is_for_person()) {
                    ("", _) => "",
                    (_, true) => tr!("Both devices have to show the same number."),
                    (_, false) => {
                        tr!(
                            "It has to show the same number. If you aren’t adding a device, someone else may know your password."
                        )
                    }
                };
                // With numbers, the yes is about them.
                let (yes, no) = match digits.is_empty() {
                    true => (button, tr!("Don’t Allow")),
                    // Translators: A sentence on a button: both devices show the same numbers
                    false => (tr!("Numbers Match"), tr!("Numbers Don’t Match")),
                };
                Alert::new(&title)
                    .text(&note(text))
                    .number(&digits)
                    .button("yes", yes)
                    .button("cancel", no)
            }
            About::Manage => {
                let title = self.what_to_manage()?;
                let text = tr!(
                    "Enter your passphrase for remote access. What you do is written to a log there."
                );
                let alert = Alert::new(&title).text(&note(text));
                password(alert, tr!("Passphrase"))
                    .button("yes", tr!("Continue"))
                    .cancel()
            }
            About::Help { key, .. } => {
                let who = self.who_is(key)?;
                let name = self.name_of_person(&who.person)?;
                let text = tr!(
                    "You can see the screen of their device until one of you ends this. If you need to control it as well, they are asked first."
                );
                Alert::new(&tr!("Help “{name}”?", name))
                    .text(&note(text))
                    // Translators: The verb: the button that helps a person by seeing their screen
                    .button("yes", tr!("Help"))
                    .button("cancel", tr!("Not Now"))
            }
            About::Elevate(number) => {
                let name = self.who_wants_access(*number)?;
                let title = tr!("Allow “{name}” to make administrator changes?", name);
                let text = tr!(
                    "They can then press everything that is usually only for people at this device, except who can get in to it."
                );
                let alert = match question.is_plain {
                    true => Alert::new(&title).text(&note(text)),
                    false => {
                        let text = tr!(
                            "{text} Enter the password of this computer to continue.",
                            text
                        );
                        password(Alert::new(&title).text(&note(&text)), tr!("Password"))
                    }
                };
                alert
                    .button("once", tr!("Only This Once"))
                    .button("yes", tr!("For This Session"))
                    .button("cancel", tr!("Don’t Allow"))
            }
            About::InPerson(what) => {
                let (title, text, button) = match what {
                    InPerson::Team { number } => (
                        tr!(
                            "Let “{name}” manage this device?",
                            name = self.offered_team(*number)?
                        ),
                        tr!(
                            "Also when nobody is here, its administrators can install apps and updates, read the logs and restart this device."
                        ),
                        tr!("Allow"),
                    ),
                    InPerson::Raised { adult } => (
                        tr!(
                            "Let “{name}” manage this device?",
                            name = self.name_of_person(adult)?
                        ),
                        tr!(
                            "Also when nobody is here, they can control it, install apps and updates, read its logs and restart it. This is recommended for a child’s device."
                        ),
                        tr!("Allow"),
                    ),
                    InPerson::Confirm { device, .. } => (
                        tr!("Is “{device}” yours?", device = self.name_of(device)),
                        tr!("It can then use everything here that your own devices may use."),
                        tr!("Confirm"),
                    ),
                    InPerson::Kit { .. } => (
                        tr!("Create a Recovery Kit?").into(),
                        tr!("Whoever has it can get in to your account."),
                        tr!("Create"),
                    ),
                    InPerson::Do { kind, props, .. } => self.about_request(kind, props)?,
                    InPerson::Rejoin { .. } => (
                        tr!("Rejoin Your Account?").into(),
                        tr!(
                            "This device and the one with which the account was recovered can use each other again."
                        ),
                        tr!("Rejoin"),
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
                let text = tr!(
                    "{text} Enter the password of this computer to continue.",
                    text
                );
                let alert = Alert::new(&title).text(&note(&text));
                password(alert, tr!("Password"))
                    .button("yes", button)
                    .cancel()
            }
            About::Rejoin => {
                let name = self.recovered_with()?;
                let account = self.log.as_ref().map(|l| l.state().name.clone());
                let title = tr!(
                    "{name}’s account was recovered on “{device}”",
                    name = account.unwrap_or_default(),
                    device = name
                );
                let text = tr!(
                    "Until this device rejoins, it gives the other one nothing. If you didn’t do this, someone else may have got in to your account."
                );
                Alert::new(&title)
                    .text(text)
                    .button("yes", tr!("Rejoin…"))
                    .button("cancel", tr!("Not Now"))
                    .danger("no", tr!("This Wasn’t Me"))
            }
            About::Return(device) => {
                let name = self.returning_name(device)?;
                Alert::new(&tr!("Let “{name}” rejoin your account?", name))
                    .text(tr!("It was in the account before you recovered it. Don’t allow this if you have lost that device."))
                    .button("yes", tr!("Allow"))
                    .button("cancel", tr!("Don’t Allow"))
            }
            About::Reading(holder) => {
                let (name, there, left) = self.reading_of(holder)?;
                let text = match left.div_ceil(86_400) {
                    0 => tr!(
                        "Your account was recovered on “{name}”. It can read your backups now, but not change them. If this wasn’t you, don’t allow it.",
                        name
                    ),
                    days => trn!(
                        "Your account was recovered on “{name}”. It can read your backups in {count} day, but not change them. If this wasn’t you, don’t allow it.",
                        "Your account was recovered on “{name}”. It can read your backups in {count} days, but not change them. If this wasn’t you, don’t allow it.",
                        days,
                        name
                    ),
                };
                Alert::new(&tr!(
                    "“{name}” wants to read your backups on “{there}”",
                    name,
                    there
                ))
                .text(&text)
                .button("cancel", tr!("OK"))
                .danger("no", tr!("Don’t Allow"))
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
                tr!("Lock “{device}” as a lost device?", device = device()?),
                tr!(
                    "It is locked as soon as it is online, and your other devices give it nothing until you say that you found it."
                ),
                // Translators: The verb, such as on a button
                tr!("Lock"),
            ),
            "lost" if get(props, "do") == Some("found") => (
                tr!("Did you find “{device}”?", device = device()?),
                tr!("It can use your other devices again."),
                tr!("Mark as Found"),
            ),
            "delete-account" => (
                tr!("Delete your account?").into(),
                tr!(
                    "All your devices are signed out, and what is synced to them from your other devices is deleted there. This can’t be undone."
                ),
                tr!("Delete Account"),
            ),
            "remove" | "lost" => (
                tr!("Remove “{device}” from your account?", device = device()?),
                tr!(
                    "It gets nothing from your other devices anymore, and what is synced there is deleted."
                ),
                tr!("Remove"),
            ),
            "trust" => {
                let name = self.people.notes.person(&self.person(props)?)?.name;
                (
                    tr!("Let “{name}” help you get back in?", name),
                    tr!(
                        "Together with your server or another person you trust, they could get in to your account."
                    ),
                    tr!("Allow"),
                )
            }
            "set-password" => (
                tr!("Set a password for getting back in?").into(),
                tr!(
                    "Whoever knows it and can read your email can get in to your account if none of your devices refuses."
                ),
                tr!("Set Password"),
            ),
            "backup-recovery" => (
                tr!("Allow reading backups after account recovery?").into(),
                tr!(
                    "If you lose all your devices, someone who gets in to your account can read these backups when the time is over and none of your devices refuses."
                ),
                tr!("Allow"),
            ),
            "recovery-wait" => (
                tr!("Change how long recovering your account takes?").into(),
                tr!(
                    "Until then, your devices can refuse. A shorter time only counts after the current one, and your other devices are told."
                ),
                tr!("Change"),
            ),
            "set-passphrase" => (
                tr!("Choose a passphrase for remote access?").into(),
                tr!("With it, your other devices can control this one from afar."),
                tr!("Continue"),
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
                let number = id.strip_prefix('n').and_then(|n| n.parse().ok());
                let place = number.and_then(|n: u64| self.told.remove(&n));
                if kind == "activate" {
                    let place = place.unwrap_or_else(|| "byo-devices:".into());
                    self.open_app(id, place, get(props, "from"));
                }
            }
            _ => {}
        }
    }

    fn answered(&mut self, number: u64, props: &[Prop]) {
        let answer = Answer::of(props);
        let is_ours = |q: &&mut Question| !q.is_busy && !q.is_permission;
        let Some(question) = self.questions.get_mut(&number).filter(is_ours) else {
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
                    self.note(next, tr!("The passphrases weren’t the same."));
                }
            },
            About::Pair(invite) => match is_yes {
                true => self.confirm_invite(invite),
                false => self.cancel_invite(invite),
            },
            About::Rejoin => match &*button {
                "yes" => self.ask_in_person(InPerson::Rejoin { allows: Vec::new() }),
                "no" => self.refuse_elsewhere(),
                _ => {}
            },
            About::Return(device) => self.let_return(&device, is_yes),
            About::Reading(holder) => {
                if button == "no" {
                    self.refuse_reading(&holder);
                }
            }
            About::InPerson(what) if is_yes => self.done_in_person(what),
            About::Manage if is_yes => self.session_typed(text),
            About::Help { key, number } => self.answer_help(&key, number, is_yes),
            About::Elevate(number) if is_yes => self.give_access(number, is_once),
            other => self.refuse(other, "cancelled"),
        }
    }

    /// `byo-permissions` says what someone has answered. The firewall lets nobody else do that.
    pub(super) fn decided(&mut self, seq: u64, id: &str, props: &[Prop]) {
        const KIND: &str = "decide";
        let id = id.rsplit(':').next().unwrap_or_default();
        let number = id.strip_prefix(PERMISSION_ID).and_then(|n| n.parse().ok());
        let is_open = |q: &Question| {
            q.is_permission
                && q.until > Instant::now()
                && match &q.about {
                    About::Stream(stream) => self.streams.contains_key(stream),
                    About::Pair(invite) => self.invites.contains_key(invite),
                    _ => false,
                }
        };
        let number = number.filter(|n| self.questions.get(n).is_some_and(is_open));
        let Some(number) = number else {
            return self.fail(KIND, seq, "not-found");
        };
        let Some(answer) = get(props, "answer").and_then(Decided::parse) else {
            return self.fail(KIND, seq, "wrong");
        };
        match self.end_question(number).map(|q| q.about) {
            Some(About::Stream(stream)) => self.answer_stream(stream, answer),
            Some(About::Pair(invite)) if answer.is_yes() => self.confirm_invite(invite),
            Some(About::Pair(invite)) => self.cancel_invite(invite),
            _ => {}
        }
        self.respond(KIND, seq, &[]);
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
            Ok(false) => tr!("The password is incorrect.").to_owned(),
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
            InPerson::Confirm {
                seq,
                device,
                allows,
            } => {
                let error = self.confirm_device(&device).err();
                if error.is_none() {
                    self.allow_with_setup(&device, &allows);
                }
                match error {
                    None => self.respond("confirm-device", seq, &[]),
                    Some(error) => self.fail("confirm-device", seq, error),
                }
            }
            InPerson::Kit { seq } => self.give_kit(seq),
            InPerson::Rejoin { allows } => self.rejoin(allows),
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

    /// Someone here has agreed to this together with the device itself, so it isn't asked later. A stricter answer in `devices.toml`
    /// still counts, and so does the passphrase, if it is asked for every time.
    pub(super) fn allow_with_setup(&mut self, device: &DeviceId, features: &[Feature]) {
        let who = self.peer_by_id(device).and_then(|p| self.who(&p));
        let Some(who) = who.filter(|w| w.can_use_passphrase()) else {
            return;
        };
        let mut is_any = false;
        for feature in features {
            if self.answer(&who, *feature) == Answers::Once {
                self.remember(&who, *feature);
                is_any = true;
            }
        }
        if is_any {
            self.greet_all();
        }
    }

    /// Nobody has said yes.
    fn refuse(&mut self, about: About, why: &'static str) {
        match about {
            About::Stream(stream) => match why {
                "unanswered" => self.nobody_answered(stream),
                _ => self.answer_stream(stream, Decided::Deny),
            },
            About::Passphrase(wanted) => self.drop_wanted(wanted),
            About::NewPassphrase { seq, .. } => self.fail("set-passphrase", seq, why),
            About::Pair(invite) => self.cancel_invite(invite),
            About::InPerson(InPerson::Confirm { seq, .. }) => self.fail("confirm-device", seq, why),
            About::InPerson(InPerson::Kit { seq }) => self.fail("recovery-kit", seq, why),
            About::InPerson(InPerson::Do { kind, seq, .. }) => self.fail(&kind, seq, why),
            About::Manage => self.no_session(why),
            About::Help { key, number } => self.answer_help(&key, number, false),
            About::Elevate(number) => self.refuse_access(number),
            About::InPerson(InPerson::Team { number }) => self.setup_failed(number, why),
            About::InPerson(InPerson::Rejoin { .. } | InPerson::Raised { .. })
            | About::Rejoin
            | About::Return(_)
            | About::Reading(_) => {}
        }
    }

    // -- Notifications ---------------------------------------------------------------------------------------

    pub(super) fn notify(&mut self, summary: &str, body: &str) {
        self.notify_about("byo-devices:", summary, body);
    }

    /// `place` is the address of where someone can do something about it. It opens with the notification.
    pub(super) fn notify_about(&mut self, place: &str, summary: &str, body: &str) {
        const MOST: usize = 100;
        let number = self.number();
        if self.told.len() >= MOST {
            self.told.pop_first();
        }
        self.told.insert(number, place.to_owned());
        let props = notification(summary, body);
        self.out
            .page(|page| page.put("notification", &format!("n{number}"), &props));
        tracing::info!("told someone at {}: {summary}", now());
    }

    pub(super) fn ring_here(&mut self, from: &str) {
        let mut props = notification(
            tr!("Someone is looking for this device"),
            &tr!("From “{from}”", from),
        );
        props.push(val("urgency", "critical"));
        props.push(val("timeout", "0"));
        self.out
            .page(|page| page.put("notification", "ring", &props));
        let text = [val(
            "text",
            tr!(
                "This is the device that you are looking for. {from} is calling.",
                from
            ),
        )];
        // Loud enough to be found, also by those who don't know the sound of a notification
        self.out
            .page(|page| page.message("speak", "speech:main", &text));
    }

    pub(super) fn show_lost(&self, from: &str, message: &str) {
        let body = match message {
            "" => tr!("From “{from}”", from),
            message => message.to_owned(),
        };
        let mut props = notification(tr!("This device was reported as lost"), &body);
        props.push(val("urgency", "critical"));
        props.push(val("timeout", "0"));
        self.out
            .page(|page| page.put("notification", "lost", &props));
    }

    fn open_app(&mut self, id: &str, place: String, from: Option<&str>) {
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
        let mut props = vec![val("url", place)];
        props.extend(from.map(|f| val("from", f)));
        self.out
            .batch(|em| em.request("open", seq, &opener, &props));
    }
}

/// The address of a page in the settings, such as `people`
pub(super) fn settings(page: &str) -> String {
    format!("byo-settings:{page}")
}

/// The same for a person or a group there, with `person` or `group`
pub(super) fn settings_of(kind: &str, id: &impl ToString) -> String {
    let id = byo_kit::uri::encode_part(&format!("{kind}:{}", id.to_string()));
    settings(&format!("people?id={id}"))
}

fn notification(summary: &str, body: &str) -> Vec<Prop> {
    vec![
        val("app", tr!("Devices")),
        val("app-id", APP),
        val("icon", "fd:computer-laptop"),
        val("summary", summary),
        val("body", body),
        val("default", "true"),
    ]
}
