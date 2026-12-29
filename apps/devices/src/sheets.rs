//! The sheets: a new account, getting back in to one, connecting with a device or a person, and so on. Only one is there at a
//! time, and all are made of the same parts, so that one step can follow another in the same window.

use std::fmt;

use byo::Prop;
use byo_kit::form;
use byo_kit::formats;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, Sent, flag_if};

use crate::model::{Device, Invite, Person, State};
use crate::tasks::{Outcome, Task};
use crate::{APP, App, family, words};

const NOTE: &str = "text-sm text-fg-muted w-full";
const TEXT: &str = "text-sm text-fg w-full";
const WIDTH: u32 = 460;

/// How two devices find each other
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// This one shows a code.
    Show,
    /// Someone enters the code of the other one here.
    Enter,
    Nearby,
}

impl Way {
    pub const ALL: [(Self, &str, &str); 3] = [
        (Self::Show, "show", "Show Code"),
        (Self::Enter, "enter", "Enter Code"),
        (Self::Nearby, "nearby", "Nearby"),
    ];

    pub fn read(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|w| w.1 == name).map(|w| w.0)
    }

    fn name(self) -> &'static str {
        Self::ALL.iter().find(|w| w.0 == self).map_or("", |w| w.1)
    }
}

/// Connecting with a device of one's own, or with a person. They never mix.
#[derive(Debug, PartialEq)]
pub struct Pair {
    pub is_for_person: bool,
    pub way: Way,
    /// It is for a child who has no account yet: the group, and what the child is called
    pub child: Option<(String, String)>,
    /// The short code instead of the picture
    pub is_short: bool,
    /// Which question to the service counts. Answers to older ones are for something that nobody wants any more.
    pub turn: u64,
    pub invite: Option<String>,
    /// That is only so that others nearby find this device while someone looks for them.
    pub is_window: bool,
    /// When that began
    pub since: i64,
    /// It got to where both sides have something to do.
    pub was_met: bool,
    /// What was entered is the text of a guest pass.
    pub is_pass: bool,
    /// Someone has opened or scanned that, so nobody has entered anything here.
    pub is_link: bool,
    /// This device had no account when it began, so it gets into that of the other side.
    pub is_new: bool,
    /// The last state of it that was there. It can be gone after that.
    pub seen: String,
    /// Someone enters a name for the new account here, not on the other device.
    pub is_found: bool,
    pub name: String,
    pub typed: String,
    /// It was entered or chosen, and there is no answer yet.
    pub is_busy: bool,
    pub error: String,
    /// It is only about comparing numbers with someone who is known already.
    pub is_check: bool,
    /// Adults may manage the device of the child.
    pub is_managed: bool,
}

impl Pair {
    pub fn new(is_for_person: bool, way: Way) -> Self {
        Self {
            is_for_person,
            child: None,
            is_managed: true,
            way,
            is_short: false,
            turn: 0,
            invite: None,
            is_window: false,
            since: 0,
            was_met: false,
            is_pass: false,
            is_link: false,
            is_new: false,
            seen: String::new(),
            is_found: false,
            name: String::new(),
            typed: String::new(),
            is_busy: false,
            error: String::new(),
            is_check: false,
        }
    }

    /// Whether the invite is in another state than before
    pub fn see(&mut self, invite: &Invite) -> bool {
        if self.seen == invite.state {
            return false;
        }
        self.seen.clone_from(&invite.state);
        self.is_found = invite.state == "name" && invite.is_found;
        self.was_met |= matches!(&*invite.state, "name" | "compare" | "asks" | "done");
        if self.is_found {
            // The other one gets into the account that is made here.
            self.is_new = false;
        }
        true
    }

    /// Nobody has got in touch yet with this device, which others can find nearby.
    pub fn is_looking(&self) -> bool {
        self.is_window && !self.was_met
    }

    /// Both sides have something to do or to read now, instead of looking for each other.
    pub fn is_met(&self) -> bool {
        !matches!(&*self.seen, "" | "waiting")
    }
}

/// Something is done with a device that isn't where it should be.
#[derive(Debug, Default, PartialEq)]
pub struct Lost {
    pub device: String,
    /// What it shows while it is locked
    pub message: String,
    pub error: String,
    pub is_busy: bool,
    /// The last thing has worked.
    pub is_done: bool,
}

/// What a guest can be given: the features, and what they are called
pub const FOR_GUESTS: [(&str, &str, &str); 3] = [
    ("play", "Play videos and music here", "Play"),
    ("print", "Print", "Print"),
    ("send", "Send files to this device", "Send"),
];

/// A code that this device hands out, or that someone has got
#[derive(Debug, PartialEq)]
pub struct Handed {
    /// For help with this device, or else for devices that should be managed by a team
    pub is_help: bool,
    pub code: String,
    pub until: Option<i64>,
}

/// The name of a new shared group, or of a child
#[derive(Debug, Default, PartialEq)]
pub struct Naming {
    /// The kind of the group, or the group that the child gets into
    pub about: String,
    pub name: String,
    pub error: String,
    pub is_busy: bool,
}

/// A password that someone has typed. It is only here while the sheet is open, and never in a log.
#[derive(Default, PartialEq)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Secret")
    }
}

/// Someone in an address book
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub detail: String,
}

#[derive(Debug, PartialEq)]
pub enum Sheet {
    /// Whose devices these are, for a new account, or for the first person that someone connects with
    Name {
        is_for_person: bool,
        name: String,
        error: String,
        is_busy: bool,
    },
    /// The account is there. That is all, except for the next device.
    Ready,
    /// How to get back in to an account whose devices are lost
    BackIn,
    /// The numbers for a trusted person, once they are there
    Digits {
        digits: String,
        error: String,
    },
    /// Get back in with an address and a password
    SignIn {
        address: String,
        password: Secret,
        error: String,
        is_busy: bool,
    },
    /// The password was right. Now another device has to agree, which shows the same numbers.
    Approve {
        digits: String,
        /// What has to be confirmed here, too
        invite: Option<String>,
        is_confirmed: bool,
        error: String,
        is_busy: bool,
    },
    /// The code that comes by email, for someone without other devices
    Code {
        typed: String,
        error: String,
        is_busy: bool,
    },
    /// It was right, but one has to wait until then.
    Wait {
        until: i64,
    },
    /// Have a password for that. It is typed twice.
    Password {
        email: String,
        password: Secret,
        again: Secret,
        error: String,
        is_busy: bool,
    },
    Kit {
        typed: String,
        error: String,
        is_busy: bool,
        is_opening: bool,
    },
    /// Who can help if all devices are lost
    Trust,
    /// Help someone who has lost theirs: who, and the numbers that they have said
    Help {
        person: String,
        typed: String,
        error: String,
        is_busy: bool,
    },
    Pair(Pair),
    /// A new shared group. `true` if someone also chooses its kind.
    Group(Naming, bool),
    /// Someone for a group: which group, and who, once that was chosen
    Invite {
        group: String,
        person: Option<String>,
        error: String,
        is_busy: bool,
    },
    Child(Naming),
    /// Have someone see this screen, or also control it
    GetHelp {
        can_control: bool,
        error: String,
        is_busy: bool,
    },
    /// The code of someone who needs help
    GiveHelp {
        typed: String,
        error: String,
        is_busy: bool,
    },
    Handed(Handed),
    /// Who may manage this device
    Allow {
        error: String,
        is_busy: bool,
    },
    /// The code of a team that should manage it
    Setup {
        typed: String,
        error: String,
        is_busy: bool,
    },
    /// What devices have answered to a task
    Outcomes(&'static Task, Vec<Outcome>),
    /// This device takes the place of an old one.
    Replace {
        error: String,
        is_busy: bool,
    },
    Lost(Lost),
    /// A new pass for a guest: for what, and whether it is also for tomorrow
    Guest {
        features: Vec<&'static str>,
        is_tomorrow: bool,
        error: String,
        is_busy: bool,
    },
    /// The code of a pass
    Pass {
        invite: String,
    },
    Server {
        has_one: bool,
        address: String,
        error: String,
        is_busy: bool,
    },
    Contact {
        person: String,
        typed: String,
        found: Vec<Found>,
    },
}

/// A button of a sheet: its name, label and variant, and whether it can be pressed
type Button = (&'static str, &'static str, &'static str, bool);

/// What a sheet looks like now
struct Look {
    title: String,
    height: u32,
    parts: Vec<Part>,
    /// Alone at the left
    left: Option<Button>,
    /// The last one is what Enter means.
    right: Vec<Button>,
}

/// What the sheet got last
#[derive(Default)]
pub struct Drawn {
    is_there: bool,
    size: (String, u32),
    head: Parts,
    parts: Parts,
    buttons: Parts,
    sent: Sent,
}

/// What nobody can press from another device, whatever they are allowed
pub fn here() -> Prop {
    val("only-people", "here")
}

impl Drawn {
    pub fn update(&mut self, app: &App, page: &mut Page) {
        let Some(sheet) = &app.sheet else {
            if self.is_there {
                page.remove("app-window", "sheet");
                *self = Self::default();
            }
            return;
        };
        let look = look(app, sheet);
        let size = (look.title.clone(), look.height);
        if !self.is_there {
            self.is_there = true;
            open(&size, page);
        } else if self.size != size {
            let props = [val("title", &*size.0), val("height", size.1.to_string())];
            page.patch("app-window", "sheet", &props);
        }
        self.size = size;
        let title = text("sheet-title", &look.title, byo_kit::page::SHEET_TITLE);
        self.head.update("sheet-head", vec![title], page);
        self.parts.update("sheet-main", look.parts, page);
        let people = match sheet {
            Sheet::Allow { .. } | Sheet::Setup { .. } => here(),
            _ => flag("only-people"),
        };
        self.sent.patch("view", "sheet-buttons", &[people], page);
        let buttons = buttons(look.left, look.right);
        self.buttons.update("sheet-buttons", buttons, page);
    }
}

fn open((title, height): &(String, u32), page: &mut Page) {
    let window = [
        val("title", &**title),
        val("app-id", APP),
        val("parent", "w"),
        val("width", WIDTH.to_string()),
        val("height", height.to_string()),
        flag("fixed"),
        flag("sheet"),
        flag("modal"),
    ];
    let body = byo_kit::page::sheet("keydown");
    page.put_with("app-window", "sheet", &window, |page| {
        page.put_with("view", "sheet-body", &body, |page| {
            page.view("sheet-head", "w-full shrink-0 flex-col", |_| ());
            let outside = "flex-1 min-h-0 -mx-dialog";
            page.scroll("sheet-main", outside, "flex-col gap-3 px-dialog", |_| ());
            // No other program may agree to anything here.
            let row = [
                val(
                    "class",
                    "w-full shrink-0 flex-row items-center justify-end gap-buttons",
                ),
                flag("only-people"),
            ];
            page.put_with("view", "sheet-buttons", &row, |_| ());
        });
    });
}

fn buttons(left: Option<Button>, right: Vec<Button>) -> Vec<Part> {
    let button = |(name, label, variant, is_possible): Button| {
        Part::new("button", format!("sheet-{name}"), |id, page| {
            let mut props = vec![val("label", label), val("class", "shrink-0")];
            props.extend((!variant.is_empty()).then(|| val("variant", variant)));
            flag_if(&mut props, "disabled", !is_possible);
            page.put("button", id, &props);
        })
    };
    let mut all: Vec<_> = left.into_iter().map(button).collect();
    if !all.is_empty() {
        all.push(Part::new("view", "sheet-space", |id, page| {
            page.view(id, "flex-1", |_| ());
        }));
    }
    all.extend(right.into_iter().map(button));
    all
}

/// A card with buttons that agree to something. No other program may press them.
fn choices(id: &str, title: &str, people: Prop, rows: impl FnOnce(&mut Page)) -> Part {
    Part::new("form-group", id, |id, page| {
        form::card(id, title, page, rows);
        page.patch("form-group", id, &[people]);
    })
}

fn text(id: &str, content: &str, class: &str) -> Part {
    Part::new("text", id, |id, page| page.text(id, content, class))
}

/// What went wrong, if something did
fn problem(error: &str) -> Option<Part> {
    (!error.is_empty()).then(|| text("sheet-error", error, "text-sm text-danger w-full"))
}

/// A field with its label. What is in it stays there, as the app never says anything else about it.
fn field(name: &str, label: &str, placeholder: &str, is_long: bool) -> Part {
    field_with(name, label, placeholder, is_long, "")
}

/// `first` is what is in it at first.
fn field_with(name: &str, label: &str, placeholder: &str, is_long: bool, first: &str) -> Part {
    Part::new("view", format!("field-{name}"), |id, page| {
        page.view(id, "w-full flex-col gap-1", |page| {
            page.text(&format!("{id}-label"), label, "text-sm text-fg-muted");
            let mut props = vec![
                val("placeholder", placeholder),
                val("aria-label", label),
                val("spelling", "off"),
                val("capitals", if name == "name" { "words" } else { "none" }),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            let purpose = match name {
                "password" | "again" => "password",
                "email" | "address" => "email",
                _ => "",
            };
            props.extend((!purpose.is_empty()).then(|| val("purpose", purpose)));
            props.extend((!first.is_empty()).then(|| val("default-value", first)));
            if is_long {
                props.extend([flag("multiline"), flag("submit"), val("rows", "4")]);
            }
            page.put("text-field", &format!("in-{name}"), &props);
        });
    })
}

impl Sheet {
    /// What went wrong, and whether an answer is still missing, for those that wait for one
    pub fn status(&mut self) -> Option<(&mut String, &mut bool)> {
        match self {
            Self::Name { error, is_busy, .. }
            | Self::Kit { error, is_busy, .. }
            | Self::SignIn { error, is_busy, .. }
            | Self::Approve { error, is_busy, .. }
            | Self::Code { error, is_busy, .. }
            | Self::Password { error, is_busy, .. }
            | Self::Help { error, is_busy, .. }
            | Self::Invite { error, is_busy, .. }
            | Self::GetHelp { error, is_busy, .. }
            | Self::GiveHelp { error, is_busy, .. }
            | Self::Allow { error, is_busy }
            | Self::Replace { error, is_busy }
            | Self::Guest { error, is_busy, .. }
            | Self::Setup { error, is_busy, .. }
            | Self::Server { error, is_busy, .. } => Some((error, is_busy)),
            Self::Group(naming, _) | Self::Child(naming) => {
                Some((&mut naming.error, &mut naming.is_busy))
            }
            Self::Lost(lost) => Some((&mut lost.error, &mut lost.is_busy)),
            _ => None,
        }
    }
}

/// Whether a text is a guest pass. QR codes can have it in capital letters.
pub fn is_pass(text: &str) -> bool {
    const FRONT: &str = "byo-guest1:";
    text.get(..FRONT.len())
        .is_some_and(|front| front.eq_ignore_ascii_case(FRONT))
}

/// Which field gets the focus when a step begins
pub fn first_field(sheet: &Sheet) -> &'static str {
    match sheet {
        Sheet::Name { .. } | Sheet::Group(..) | Sheet::Child(_) => "in-name",
        Sheet::Kit { .. } => "in-kit",
        Sheet::SignIn { .. } => "in-address",
        Sheet::Code { .. } => "in-mail-code",
        Sheet::Password { .. } => "in-email",
        Sheet::Help { .. } => "in-digits",
        Sheet::Contact { .. } => "in-find",
        Sheet::GiveHelp { .. } => "in-help-code",
        Sheet::Setup { .. } => "in-setup-code",
        Sheet::Pair(pair) if pair.is_found => "in-name",
        Sheet::Pair(pair) if pair.is_link => "sheet-body",
        Sheet::Pair(pair) if pair.way == Way::Enter && pair.invite.is_none() => "in-code",
        Sheet::Server { has_one: true, .. } => "in-server",
        _ => "sheet-body",
    }
}

const CANCEL: Button = ("cancel", "Cancel", "", true);

fn look(app: &App, sheet: &Sheet) -> Look {
    match sheet {
        Sheet::Name {
            is_for_person,
            name,
            error,
            is_busy,
        } => {
            let note = "People you connect with see this name.";
            let mut parts = vec![
                text("sheet-note", note, NOTE),
                field("name", "Your name", "Ana Silva", false),
            ];
            parts.extend(problem(error));
            let can = !name.trim().is_empty() && !is_busy;
            Look {
                title: if *is_for_person {
                    "Your Name"
                } else {
                    "Set Up This Device"
                }
                .to_owned(),
                height: 240,
                parts,
                left: None,
                right: vec![CANCEL, ("next", "Continue", "primary", can)],
            }
        }
        Sheet::Ready => Look {
            title: "This Device Is Ready".to_owned(),
            height: 260,
            parts: vec![
                sign("sf:checkmark.circle.fill fd:emblem-default"),
                middle(
                    "Add your other computers and phones next, to share files, the clipboard, and more with them.",
                ),
            ],
            left: None,
            right: vec![
                ("cancel", "Done", "", true),
                ("add", "Add Device…", "primary", true),
            ],
        },
        Sheet::BackIn => {
            let ways = Part::new("form-group", "back-ways", |id, page| {
                form::card(id, "", page, |page| {
                    for (name, label, note) in WAYS_BACK {
                        form::row(&format!("back-{name}"), label, note, page, |page| {
                            let choose = if name == "password" {
                                "Sign In…"
                            } else {
                                "Choose…"
                            };
                            let props = [val("label", choose), val("size", "sm")];
                            page.put("button", &format!("sheet-back-{name}"), &props);
                        });
                    }
                });
            });
            let note = "Without any of these, set up this device as a new one. Files on your devices don’t need the account.";
            Look {
                title: "Get Back In to Your Account".to_owned(),
                height: 440,
                parts: vec![ways, text("sheet-note", note, NOTE)],
                left: None,
                right: vec![CANCEL],
            }
        }
        Sheet::Digits { digits, error } => look_of_digits(digits, error),
        Sheet::SignIn {
            address,
            password,
            error,
            is_busy,
        } => {
            let mut parts = vec![
                field(
                    "address",
                    "Address of your account",
                    "ana@example.org",
                    false,
                ),
                field("password", "Password", "", false),
            ];
            parts.extend(problem(error));
            let can = !address.trim().is_empty() && !password.0.is_empty() && !is_busy;
            Look {
                title: "Sign In".to_owned(),
                height: 300,
                parts,
                left: None,
                right: vec![CANCEL, ("next", "Sign In", "primary", can)],
            }
        }
        Sheet::Approve {
            digits,
            invite,
            is_confirmed,
            error,
            is_busy,
        } => {
            let class = "text-[40px] font-semibold text-fg text-center w-full py-4";
            let has_digits = !digits.is_empty();
            let what =
                "In Devices on a device that you use already, choose this one below Requests.";
            let mut parts = vec![text("sheet-note", what, TEXT)];
            match has_digits {
                true => {
                    let same = "Only agree if both devices show the same numbers:";
                    parts.push(text("approve-same", same, TEXT));
                    parts.push(text("approve-digits", &words::digits(digits), class));
                }
                false if error.is_empty() => parts.push(middle("Waiting for the other device…")),
                false => {}
            }
            if *is_confirmed {
                parts.push(text("pair-busy", "Confirm on the other device.", NOTE));
            }
            parts.extend(problem(error));
            let mut right = vec![CANCEL];
            if has_digits && invite.is_some() {
                right.push(("yes", "Numbers Match", "primary", !is_confirmed));
            }
            Look {
                title: "Approve This on Another Device".to_owned(),
                height: 330,
                parts,
                left: Some((
                    "no-devices",
                    "I Don’t Have My Other Devices",
                    "ghost",
                    !is_busy,
                )),
                right,
            }
        }
        Sheet::Code {
            typed,
            error,
            is_busy,
        } => {
            let note = "Enter the code that was sent to your email address. If you still have other devices, you have to confirm this one on each of them.";
            let mut parts = vec![
                text("sheet-note", note, TEXT),
                field("mail-code", "Code", "482 915", false),
            ];
            parts.extend(problem(error));
            let can = !typed.trim().is_empty() && !is_busy;
            Look {
                title: "Check Your Email".to_owned(),
                height: 270,
                parts,
                left: None,
                right: vec![CANCEL, ("next", "Continue", "primary", can)],
            }
        }
        Sheet::Wait { until } => {
            let when = format!("You can use your account from {}.", words::at(*until));
            Look {
                title: "Almost There".to_owned(),
                height: 280,
                parts: vec![middle(&when), text("wait-why", WHY_WAIT, NOTE)],
                left: None,
                right: vec![("cancel", "Done", "primary", true)],
            }
        }
        Sheet::Password {
            email,
            password,
            again,
            error,
            is_busy,
        } => {
            let account = app.model.account.as_ref();
            let old = account.map_or("", |a| &*a.email);
            let note = "If you lose all of your devices, you can sign in with these on a new one, and enter a code that comes by email.";
            let mut parts = vec![
                text("sheet-note", note, TEXT),
                field_with("email", "Email address", "ana@example.org", false, old),
                field("password", "New password", "", false),
                field("again", "Repeat the password", "", false),
                text("password-guess", GUESS, NOTE),
            ];
            let is_different = !again.0.is_empty() && password != again;
            let is_done = again.0.len() >= password.0.len();
            // Nobody has to be told that while they are still typing.
            let different = "The passwords are different.";
            parts.extend(problem(match is_different && is_done {
                true => different,
                false => error,
            }));
            let is_filled = email.contains('@') && !password.0.is_empty() && password == again;
            Look {
                title: "Email and Password".to_owned(),
                height: 470,
                parts,
                left: None,
                right: vec![
                    CANCEL,
                    ("next", "Set Password", "primary", is_filled && !is_busy),
                ],
            }
        }
        Sheet::Kit {
            typed,
            error,
            is_busy,
            ..
        } => {
            let note = "Open the file that you saved, or enter the 24 words that are on the page.";
            let mut parts = vec![
                text("sheet-note", note, TEXT),
                field("kit", "Words", "", true),
            ];
            parts.extend(problem(error));
            let can = crate::paper::read(typed).is_some() && !is_busy;
            Look {
                title: "Recovery Kit".to_owned(),
                height: 330,
                parts,
                left: Some(("open", "Open File…", "", !is_busy)),
                right: vec![CANCEL, ("next", "Get Back In", "primary", can)],
            }
        }
        Sheet::Trust => look_of_trust(app),
        Sheet::Group(naming, has_kinds) => look_of_group(naming, *has_kinds),
        Sheet::Invite {
            group,
            person,
            error,
            is_busy,
        } => look_of_invite(app, group, person.as_deref(), error, *is_busy),
        Sheet::Child(naming) => {
            let note =
                "The child gets an account of their own. Have the new device in front of you.";
            let more = "Adults in your family decide who the child gets to know. The child sees all of that in Devices, and nobody can secretly watch them.";
            let mut parts = vec![
                text("sheet-note", note, TEXT),
                field("name", "Name of the child", "Ben", false),
                text("child-more", more, NOTE),
            ];
            parts.extend(problem(&naming.error));
            Look {
                title: "Set Up a Child’s Device".to_owned(),
                height: 330,
                parts,
                left: None,
                right: vec![
                    CANCEL,
                    (
                        "next",
                        "Continue",
                        "primary",
                        !naming.name.trim().is_empty(),
                    ),
                ],
            }
        }
        Sheet::Help {
            person,
            typed,
            error,
            is_busy,
        } => {
            let name = app.model.person(person).map_or("", |p| &*p.name);
            let call = format!(
                "Someone wants to get back in to the account of “{name}”. Call them on a number that you know, or meet them."
            );
            let sure = "Only continue if you’re sure that it’s them. Messages can be from someone else, who could take over the account.";
            let mut parts = vec![
                text("sheet-note", &call, TEXT),
                text("help-sure", sure, TEXT),
                field(
                    "digits",
                    "The six digits that they tell you",
                    "482 915",
                    false,
                ),
            ];
            parts.extend(problem(error));
            let can = six_digits(typed).is_some() && !is_busy;
            Look {
                title: format!("Is This “{name}”?"),
                height: 340,
                parts,
                left: None,
                right: vec![CANCEL, ("next", "It’s Them", "primary", can)],
            }
        }
        Sheet::Pair(pair) => look_of_pair(app, pair),
        Sheet::GetHelp {
            can_control,
            error,
            is_busy,
        } => look_of_help(app, *can_control, error, *is_busy),
        Sheet::GiveHelp {
            typed,
            error,
            is_busy,
        } => {
            let note = "The other person chooses Get Help… in Devices, and tells you the code. You see their screen once they have agreed.";
            look_of_code(
                "Help Someone",
                note,
                "help-code",
                "Continue",
                typed,
                error,
                *is_busy,
            )
        }
        Sheet::Setup {
            typed,
            error,
            is_busy,
        } => {
            let note = "An administrator of your team has this code. They can then change settings, install apps, and restart this device, also when nobody is here.";
            look_of_code(
                "Enter Setup Code",
                note,
                "setup-code",
                "Allow",
                typed,
                error,
                *is_busy,
            )
        }
        Sheet::Handed(handed) => look_of_handed(app, handed),
        Sheet::Allow { error, is_busy } => look_of_allow(app, error, *is_busy),
        Sheet::Outcomes(task, all) => look_of_outcomes(task, all),
        Sheet::Replace { error, is_busy } => look_of_replace(app, error, *is_busy),
        Sheet::Lost(lost) => look_of_lost(app, lost),
        Sheet::Guest {
            features,
            is_tomorrow,
            error,
            is_busy,
        } => look_of_guest(features, *is_tomorrow, error, *is_busy),
        Sheet::Pass { invite } => look_of_pass(app, invite),
        Sheet::Server {
            has_one,
            address,
            error,
            is_busy,
        } => {
            let choices = Part::new("radio-group", "server-kind", |id, page| {
                let value = if *has_one { "server" } else { "local" };
                let props = [
                    val("options", "local=Local network only\nserver=Use a server"),
                    val("value", value),
                    val("events", "change"),
                ];
                page.put("radio-group", id, &props);
            });
            let note = match has_one {
                false => {
                    "Your devices only find each other in the same network. Nothing is sent to anyone else."
                }
                true => {
                    "Your devices also find each other elsewhere. The server sees their network addresses, which of them \
                     connect, when, and how much they send. It can’t read what they send, or add a device."
                }
            };
            let mut parts = vec![choices, text("sheet-note", note, NOTE)];
            if *has_one {
                let hint = "devices.example.org";
                parts.push(field("server", "Address of the server", hint, false));
            }
            parts.extend(problem(error));
            let can = (!has_one || !address.trim().is_empty()) && !is_busy;
            Look {
                title: "Server".to_owned(),
                height: 340,
                parts,
                left: None,
                right: vec![CANCEL, ("next", "Save", "primary", can)],
            }
        }
        Sheet::Contact { found, typed, .. } => {
            let note = "The name and photo of the contact are shown for this person. It doesn’t change what they can do.";
            let mut parts = vec![
                text("sheet-note", note, NOTE),
                field("find", "Contact", "Name", false),
            ];
            parts.extend(found.iter().enumerate().map(|(i, found)| {
                Part::new("form-group", format!("found-{i}"), |id, page| {
                    form::card(id, "", page, |page| {
                        form::row(
                            &format!("found-{i}"),
                            &found.name,
                            &found.detail,
                            page,
                            |page| {
                                let props = [val("label", "Choose"), val("size", "sm")];
                                page.put("button", &format!("choose-{i}"), &props);
                            },
                        );
                    });
                })
            }));
            if found.is_empty() && !typed.trim().is_empty() {
                parts.push(text("sheet-none", "No contacts found", NOTE));
            }
            Look {
                title: "Choose Contact".to_owned(),
                height: 440,
                parts,
                left: None,
                right: vec![CANCEL],
            }
        }
    }
}

/// Whoever chooses this way has to know what it relies on.
pub const GUESS: &str = "Whoever runs the server could try to guess the password. Choose a long one that you don’t use anywhere else.";

pub const WHY_WAIT: &str = "One of your devices was online in the last 30 days, so this takes a day. All of them are told, and can refuse it if it isn’t you.";

const WAYS_BACK: [(&str, &str, &str); 4] = [
    (
        "password",
        "With Email and Password",
        "If you have set a password for your account",
    ),
    (
        "device",
        "With Another Device",
        "If you still have one of your devices",
    ),
    (
        "person",
        "With a Trusted Person",
        "If you have chosen someone who can help you",
    ),
    (
        "kit",
        "With a Recovery Kit",
        "If you have printed or saved one",
    ),
];

/// What someone tells a trusted person
fn look_of_digits(digits: &str, error: &str) -> Look {
    let mut parts = Vec::new();
    if !digits.is_empty() {
        let what = "Call a person that you have chosen for this, or meet them, and tell them these numbers. They choose you in Devices, and then Person > Help Get Back In….";
        let class = "text-[40px] font-semibold text-fg text-center w-full py-4";
        let long = "If two people help, this device is added right away. If only one does, it can take 3 days. Your other devices are told, and can refuse it.";
        parts.push(text("sheet-note", what, TEXT));
        parts.push(text("back-digits", &words::digits(digits), class));
        parts.push(text("back-long", long, NOTE));
    } else if error.is_empty() {
        parts.push(middle("One moment…"));
    }
    parts.extend(problem(error));
    Look {
        title: "With a Trusted Person".to_owned(),
        height: 340,
        parts,
        left: None,
        right: vec![("cancel", "Close", "", true)],
    }
}

fn look_of_trust(app: &App) -> Look {
    let can = "If you lose all of your devices, they can confirm that it’s you. They can’t see your files, or use your account.";
    // Whoever chooses has to know this.
    let could = "Two of them together, or one of them and whoever runs your server, could take over your account while all of your devices are off. Choose people that you trust.";
    let mut parts = vec![
        text("sheet-note", can, TEXT),
        text("trust-could", could, NOTE),
    ];
    let mut people: Vec<_> = app.model.could_be_trusted();
    // Most will choose one of these. The place in this list is what the buttons mean.
    people.sort_by_key(|p| app.model.adult_in(&p.id).is_none());
    if people.is_empty() {
        parts.push(text(
            "trust-none",
            "Add a person to choose them here.",
            TEXT,
        ));
    } else {
        parts.push(choices(
            "trust-people",
            "People",
            flag("only-people"),
            |page| {
                for (i, person) in people.iter().enumerate() {
                    let family = app.model.adult_in(&person.id);
                    let note = match family {
                        Some(family) => format!("Adult in “{}”", family.name),
                        None if person.is_verified => "Verified".to_owned(),
                        None => String::new(),
                    };
                    let note = &*note;
                    form::row(&format!("trust-{i}"), &person.name, note, page, |page| {
                        let props = [val("label", "Choose"), val("size", "sm")];
                        page.put("button", &format!("trust-{i}"), &props);
                    });
                }
            },
        ));
    }
    Look {
        title: "Choose a Trusted Person".to_owned(),
        height: 420,
        parts,
        left: Some(("person", "Add Person…", "", true)),
        right: vec![CANCEL],
    }
}

fn look_of_group(naming: &Naming, has_kinds: bool) -> Look {
    let kind = family::word(&naming.about);
    let mut parts = Vec::new();
    if has_kinds {
        let value = naming.about.clone();
        parts.push(Part::new("segmented", "group-kind", |id, page| {
            let options = family::KINDS.map(|(name, label)| format!("{name}={label}"));
            let props = [
                val("options", options.join("\n")),
                val("value", value),
                val("events", "change"),
                val("class", "self-center"),
            ];
            page.put("segmented", id, &props);
        }));
    }
    let note = format!(
        "Everyone in the {kind} sees the same members. You’re its organizer, and invite the others next."
    );
    let own = "What the others can do on your devices is still up to you.";
    parts.extend([
        text("sheet-note", &note, TEXT),
        field(
            "name",
            "Name",
            if kind == "family" { "Lee" } else { "" },
            false,
        ),
        text("group-own", own, NOTE),
    ]);
    parts.extend(problem(&naming.error));
    let can = !naming.name.trim().is_empty() && !naming.is_busy;
    Look {
        title: match has_kinds {
            true => "New Shared Group".to_owned(),
            false => "Set Up Family".to_owned(),
        },
        height: if has_kinds { 340 } else { 300 },
        parts,
        left: None,
        right: vec![CANCEL, ("next", "Continue", "primary", can)],
    }
}

/// First who, then as what. A group that isn't there yet has just been made by whoever sees this.
/// The buttons for the second step do it at once, as each says what it means.
fn look_of_invite(
    app: &App,
    group: &str,
    person: Option<&str>,
    error: &str,
    is_busy: bool,
) -> Look {
    let kind = app.model.group(group).map_or("family", |g| &*g.kind);
    let person = person.and_then(|id| app.model.person(id));
    let mut parts = Vec::new();
    if let Some(person) = person {
        let note = format!("Invite “{}” as:", person.name);
        parts.push(text("sheet-note", &note, TEXT));
        let is_organizer = app.model.group(group).is_none_or(|g| g.is_organizer());
        parts.push(choices("invite-roles", "", flag("only-people"), |page| {
            // Others can only invite adults.
            let roles = family::roles(kind).iter();
            for role in roles.filter(|r| is_organizer || r.name == "adult") {
                form::row(
                    &format!("as-{}", role.name),
                    role.label,
                    role.note,
                    page,
                    |page| {
                        let mut props = vec![val("label", "Invite"), val("size", "sm")];
                        flag_if(&mut props, "disabled", is_busy);
                        page.put("button", &format!("sheet-as-{}", role.name), &props);
                    },
                );
            }
        }));
        let note = "They have to accept this first. Everyone in it sees who else is.";
        parts.push(text("invite-note", note, NOTE));
    } else {
        let people = app.model.could_join(group);
        if people.is_empty() {
            let note = "Everyone that you know is in it already. Add someone else first, then invite them.";
            parts.push(text("sheet-note", note, TEXT));
        } else {
            parts.push(Part::new("form-group", "invite-people", |id, page| {
                form::card(id, "People", page, |page| {
                    for (i, person) in people.iter().enumerate() {
                        form::row(&format!("pick-{i}"), &person.name, "", page, |page| {
                            let props = [val("label", "Choose"), val("size", "sm")];
                            page.put("button", &format!("pick-{i}"), &props);
                        });
                    }
                });
            }));
        }
        let is_organizer = app.model.group(group).is_none_or(|g| g.is_organizer());
        if is_organizer && family::roles(kind).iter().any(|r| r.name == "child") {
            parts.push(Part::new("form-group", "invite-child", |id, page| {
                form::card(id, "", page, |page| {
                    let title = "A child without an account";
                    form::row("child-device", title, "", page, |page| {
                        let props = [val("label", "Set Up a Child’s Device…"), val("size", "sm")];
                        page.put("button", "sheet-child", &props);
                    });
                });
            }));
        }
    }
    parts.extend(problem(error));
    Look {
        title: format!("Invite to {}", family::title(kind)),
        height: 400,
        parts,
        left: person
            .is_none()
            .then_some(("person", "Add Person…", "", true)),
        right: vec![CANCEL],
    }
}

/// Those who could help with this device. Their places are what the buttons mean.
pub fn helpers(app: &App) -> Vec<&Person> {
    app.model
        .people
        .iter()
        .filter(|p| p.state == "accepted")
        .collect()
}

fn look_of_help(app: &App, can_control: bool, error: &str, is_busy: bool) -> Look {
    let kinds = Part::new("segmented", "help-kind", |id, page| {
        let props = [
            val("options", "see=See My Screen\ncontrol=See and Control"),
            val("value", if can_control { "control" } else { "see" }),
            val("events", "change"),
            val("class", "self-center"),
        ];
        page.put("segmented", id, &props);
    });
    let note = "Close what the other person shouldn’t see. You can stop at any time, and are asked again before they can make administrator changes.";
    let warning = "Nobody from a bank, a store, or a software company calls to ask for this.";
    let mut parts = vec![
        kinds,
        text("sheet-note", note, TEXT),
        text("help-warning", warning, TEXT),
    ];
    let people = helpers(app);
    if !people.is_empty() {
        parts.push(choices("helpers", "People", flag("only-people"), |page| {
            for (i, person) in people.iter().enumerate() {
                let note = if person.is_verified { "Verified" } else { "" };
                form::row(&format!("helper-{i}"), &person.name, note, page, |page| {
                    let mut props = vec![val("label", "Ask"), val("size", "sm")];
                    flag_if(&mut props, "disabled", is_busy);
                    page.put("button", &format!("helper-{i}"), &props);
                });
            }
        }));
    }
    parts.extend(problem(error));
    Look {
        title: "Get Help".to_owned(),
        height: 430,
        parts,
        left: Some(("help-code", "Show Short Code", "", !is_busy)),
        right: vec![CANCEL],
    }
}

fn look_of_code(
    title: &str,
    note: &str,
    name: &str,
    next: &'static str,
    typed: &str,
    error: &str,
    is_busy: bool,
) -> Look {
    let mut parts = vec![
        text("sheet-note", note, TEXT),
        field(name, "Code", "7421-guitar-orbit", false),
    ];
    parts.extend(problem(error));
    let can = !typed.trim().is_empty() && !is_busy;
    Look {
        title: title.to_owned(),
        height: 290,
        parts,
        left: None,
        right: vec![CANCEL, ("next", next, "primary", can)],
    }
}

fn look_of_handed(app: &App, handed: &Handed) -> Look {
    let (title, note) = match handed.is_help {
        true => (
            "Get Help",
            "The person who helps you chooses Help Someone… in Devices, and enters this code. Only give it to someone you know.",
        ),
        false => (
            "Setup Code",
            "On the device, open Devices, choose Management and Enter Setup Code…. Your team’s administrators can then manage it.",
        ),
    };
    let class = "text-2xl font-semibold text-fg text-center w-full py-4";
    let mut parts = vec![
        text("sheet-note", note, TEXT),
        text("handed-code", &handed.code, class),
    ];
    parts.extend(handed.until.map(|until| {
        let left = until.saturating_sub(app.now);
        let note = match left > 0 {
            true => format!("Expires in {}", formats::clock(left.unsigned_abs())),
            false => "This code has expired.".to_owned(),
        };
        text(
            "handed-until",
            &note,
            "text-sm text-fg-muted text-center w-full",
        )
    }));
    Look {
        title: title.to_owned(),
        height: 290,
        parts,
        left: None,
        right: vec![("cancel", "Done", "primary", true)],
    }
}

/// Who could manage this device: as a grant has it, what they are called, and what they are. Their places are what the buttons mean.
pub fn managers(app: &App) -> Vec<(String, String, &'static str)> {
    let model = &app.model;
    let is_new = |to: &String| model.managers.iter().all(|m| m.to != *to);
    let own = model.devices.iter().filter(|d| {
        d.is_own && !d.is_this && !d.is_shared && !d.is_unconfirmed && !d.has_not_rejoined
    });
    let own = own.map(|d| (format!("device:{}", d.id), d.name.clone(), "Your device"));
    let teams = model
        .groups
        .iter()
        .filter(|g| g.is_shared && g.kind == "team" && !g.is_invitation());
    let teams = teams.map(|g| {
        (
            format!("group:{}/administrator", g.id),
            g.name.clone(),
            "Administrators of this team",
        )
    });
    let people = model
        .people
        .iter()
        .filter(|p| p.state == "accepted" && !p.was_recovered);
    let people = people.map(|p| {
        (
            format!("person:{}", p.id),
            p.name.clone(),
            if p.is_verified {
                "Verified"
            } else {
                "Not verified"
            },
        )
    });
    own.chain(teams)
        .chain(people)
        .filter(|(to, ..)| is_new(to))
        .collect()
}

fn look_of_allow(app: &App, error: &str, is_busy: bool) -> Look {
    let note = "Whoever you choose can change settings, install apps, and restart this device, also when nobody is here. You see what they did, and can end this at any time.";
    let mut parts = vec![text("sheet-note", note, TEXT)];
    let all = managers(app);
    if all.is_empty() {
        parts.push(text(
            "managers-none",
            "Add a person or another device first.",
            NOTE,
        ));
    } else {
        parts.push(choices("managers-new", "", here(), |page| {
            for (i, (_, name, what)) in all.iter().enumerate() {
                form::row(&format!("manager-{i}"), name, what, page, |page| {
                    let mut props = vec![val("label", "Allow"), val("size", "sm")];
                    flag_if(&mut props, "disabled", is_busy);
                    page.put("button", &format!("manager-{i}"), &props);
                });
            }
        }));
    }
    parts.extend(problem(error));
    Look {
        title: "Allow Management".to_owned(),
        height: 420,
        parts,
        left: None,
        right: vec![CANCEL],
    }
}

/// Devices whose place this one can take, in the order of the buttons
pub fn old_devices(app: &App) -> Vec<&Device> {
    let is_old = |d: &&Device| d.is_own && !d.is_this && !d.is_shared && !d.is_unconfirmed;
    app.model.devices.iter().filter(is_old).collect()
}

fn look_of_replace(app: &App, error: &str, is_busy: bool) -> Look {
    let note = "This device gets the shared folders and backups of the old one, and may do what that was allowed. The old one is removed. Some things are asked again.";
    let mut parts = vec![
        text("sheet-note", note, TEXT),
        choices(
            "old-devices",
            "Which one does this device replace?",
            flag("only-people"),
            |page| {
                for (i, device) in old_devices(app).iter().enumerate() {
                    let (icon, state) = (words::icon(&device.kind), words::state(device, app.now));
                    form::row_with_icon(
                        &format!("old-{i}"),
                        icon,
                        &device.name,
                        &state,
                        page,
                        |page| {
                            let mut props = vec![val("label", "Replace…"), val("size", "sm")];
                            flag_if(&mut props, "disabled", is_busy);
                            page.put("button", &format!("old-{i}"), &props);
                        },
                    );
                }
            },
        ),
    ];
    parts.extend(problem(error));
    Look {
        title: "Replace a Device".to_owned(),
        height: 400,
        parts,
        left: None,
        right: vec![CANCEL],
    }
}

fn look_of_lost(app: &App, lost: &Lost) -> Look {
    let device = app.model.device(&lost.device);
    let is_online = device.is_some_and(|d| d.state == State::Online);
    let title = device.map_or("Lost Device".to_owned(), |d| format!("Lost “{}”", d.name));
    let note = match is_online {
        true => "It is online.",
        false => "It isn’t online. What you choose is done as soon as it is.",
    };
    let mut ways = vec![
        ("ring", "Ring", "", "Ring"),
        (
            "lock",
            "Lock",
            "It shows your message until someone unlocks it.",
            "Lock",
        ),
        (
            "sign-out",
            "Sign out",
            "It can’t connect to your devices any more, and loses everything that is synchronized.",
            "Sign Out…",
        ),
    ];
    // Someone has to have allowed that on it before.
    if device.is_some_and(|d| d.can_be_erased) {
        ways.push(("erase", "Erase", "Deletes everything on it", "Erase…"));
    }
    let mut parts = vec![
        text("sheet-note", note, TEXT),
        field(
            "message",
            "Message for whoever finds it",
            "Please call 555 0123",
            false,
        ),
        choices("lost-ways", "", flag("only-people"), |page| {
            for (name, label, note, button) in ways {
                form::row(&format!("lost-{name}"), label, note, page, |page| {
                    let mut props = vec![val("label", button), val("size", "sm")];
                    flag_if(&mut props, "disabled", lost.is_busy);
                    page.put("button", &format!("sheet-lost-{name}"), &props);
                });
            }
        }),
    ];
    if lost.is_done {
        let done = if is_online {
            "Done"
        } else {
            "This is done as soon as the device is online."
        };
        parts.push(text("lost-done", done, NOTE));
    }
    parts.extend(problem(&lost.error));
    Look {
        title,
        height: 470,
        parts,
        left: None,
        right: vec![("cancel", "Done", "primary", true)],
    }
}

fn look_of_guest(features: &[&str], is_tomorrow: bool, error: &str, is_busy: bool) -> Look {
    let note = "Whoever has the pass can do this without being asked who they are. They don’t become one of your contacts.";
    let can = choices("guest", "", flag("only-people"), |page| {
        for (name, label, _) in FOR_GUESTS {
            form::row(&format!("guest-{name}"), label, "", page, |page| {
                form::switch(&format!("guest-{name}"), features.contains(&name), page);
            });
        }
        form::row("guest-until", "Valid until", "", page, |page| {
            let value = if is_tomorrow { "tomorrow" } else { "today" };
            let options = "today=End of today\ntomorrow=End of tomorrow";
            form::select_as_wide("guest-until", options, value, "w-48", page);
        });
    });
    let mut parts = vec![text("sheet-note", note, TEXT), can];
    parts.extend(problem(error));
    let can = !features.is_empty() && !is_busy;
    Look {
        title: "Guest Pass".to_owned(),
        height: 400,
        parts,
        left: None,
        right: vec![CANCEL, ("next", "Create", "primary", can)],
    }
}

/// What a pass is for, such as “Play, Print”
pub fn for_what(invite: &Invite) -> String {
    names_of(&invite.features)
}

pub fn names_of(features: &[String]) -> String {
    let is_for = |f: &&(&str, &str, &str)| features.iter().any(|name| name == f.0);
    let all: Vec<_> = FOR_GUESTS.iter().filter(is_for).map(|f| f.2).collect();
    all.join(", ")
}

fn look_of_pass(app: &App, invite: &str) -> Look {
    let invite = app.model.invite(invite).filter(|i| i.is_for_guest);
    let note =
        "The guest scans this code, or enters its text in Devices. Everyone who has it can use it.";
    let mut parts = vec![text("sheet-note", note, TEXT)];
    match invite {
        Some(invite) => parts.extend(code(app, invite, false)),
        None => parts.push(middle("Creating a code…")),
    }
    Look {
        title: "Guest Pass".to_owned(),
        height: 540,
        parts,
        left: None,
        right: vec![
            (
                "copy",
                "Copy as Text",
                "",
                invite.is_some_and(|i| !i.text.is_empty()),
            ),
            ("cancel", "Done", "primary", true),
        ],
    }
}

fn look_of_outcomes(task: &Task, all: &[Outcome]) -> Look {
    let parts = all.iter().enumerate().map(|(i, outcome)| {
        Part::new("view", format!("outcome-{i}"), |id, page| {
            page.view(id, "w-full shrink-0 flex-col gap-1", |page| {
                page.text(
                    &format!("{id}-name"),
                    &outcome.name,
                    "text-sm font-semibold text-fg",
                );
                let (content, class) = match &outcome.result {
                    None => ("Waiting for an answer…", "text-sm text-fg-muted w-full"),
                    Some(Err(why)) => (&**why, "text-sm text-danger w-full"),
                    Some(Ok(said)) if said.is_empty() => ("Done", "text-sm text-fg-muted w-full"),
                    Some(Ok(said)) => (&**said, "text-xs font-mono text-fg w-full"),
                };
                // It can have several lines, unlike a name.
                let props = [val("content", content), val("class", class)];
                page.put("text", &format!("{id}-text"), &props);
            });
        })
    });
    Look {
        title: task.title.to_owned(),
        height: if all.len() > 1 || matches!(task.name, "logs" | "status") {
            460
        } else {
            220
        },
        parts: parts.collect(),
        left: None,
        right: vec![("cancel", "Close", "primary", true)],
    }
}

/// The numbers that someone has said, however they were written down
pub fn six_digits(typed: &str) -> Option<String> {
    let digits: String = typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    let is_fine = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit());
    is_fine.then_some(digits)
}

// -- Connecting --------------------------------------------------------------------------------

/// What there is to say about a code of this device, or what to do with that of the other one
fn hint(pair: &Pair) -> &'static str {
    // That of a child makes an account by itself, long before anything is done.
    let has_account = !pair.is_new;
    if pair.child.is_some() {
        return match (has_account, pair.way) {
            (true, Way::Nearby) => {
                "The child’s device has to be in the same network, with Devices open at “Set Up a Child’s Device”."
            }
            (true, _) => {
                "On the child’s device, open Devices, choose “Set Up a Child’s Device”, and use this code."
            }
            (false, Way::Nearby) => {
                "An adult of the family has to be in the same network, with Devices open at “Set Up a Child’s Device”."
            }
            (false, _) => {
                "An adult of the family gets the code in Devices, with Invite and “Set Up a Child’s Device”. \
                 Adults then decide who the child gets to know. The child can always see that."
            }
        };
    }
    match (pair.is_for_person, has_account, pair.way) {
        (true, _, Way::Show) => {
            "In Devices on their computer or phone, the other person chooses “Add Person”, and enters this code. \
             Only give it to them."
        }
        (true, _, Way::Enter) => {
            "Enter the code that the other person sees in Devices, or their address, such as ana@example.org."
        }
        (true, _, Way::Nearby) => {
            "The other person has to be in the same network, with Devices open at “Add Person” and “Nearby”, or “Visible to Everyone” turned on."
        }
        (false, true, Way::Show) => {
            "On your other device, open Devices, choose “Connect a Device”, and enter this code. \
             Never give it to anyone else."
        }
        (false, true, Way::Enter) => {
            "Enter the code that your other device shows. Never enter one that someone has sent you."
        }
        (false, false, Way::Show) => {
            "On your other device, open Devices, choose “Connect a Device” or “Add Device”, and enter this code."
        }
        (false, false, Way::Enter) => {
            "On your other device, open Devices, choose “Connect a Device” or “Add Device”, and enter the code that it shows here."
        }
        (false, _, Way::Nearby) => {
            "Your other device has to be in the same network. Open Devices there, choose “Add Device” or “Connect a Device”, and then “Nearby”."
        }
    }
}

fn look_of_pair(app: &App, pair: &Pair) -> Look {
    let invite = pair.invite.as_ref().and_then(|id| app.model.invite(id));
    let title = match (pair.is_for_person, pair.is_new) {
        _ if pair.is_check => "Compare Numbers",
        _ if pair.is_pass => "Guest Pass",
        _ if pair.child.is_some() => "Set Up a Child’s Device",
        (true, _) => "Add Person",
        (false, false) => "Add Device",
        (false, true) => "Connect a Device",
    };
    let look = |height, parts, right| Look {
        title: title.to_owned(),
        height,
        parts,
        left: None,
        right,
    };
    let state = invite.map_or("", |i| &*i.state);
    match (invite, state) {
        // If the invite for that has ended, there will be another one in a moment.
        _ if pair.is_looking() => {}
        // Nobody is asked about these, so there is nothing to agree to.
        (Some(invite), "name" | "compare" | "asks") if invite.is_for_guest => {}
        (Some(_), "name") if pair.is_found => return your_name(pair),
        (Some(_), "name") => {
            let parts = vec![middle("Enter your name on the other device.")];
            return look(200, parts, vec![CANCEL]);
        }
        // Only the answer to that counts.
        (Some(invite), "compare" | "asks") if invite.is_asked && !invite.is_confirmed => {
            let parts = vec![middle(
                "Answer the question that this device shows in another window.",
            )];
            return look(200, parts, vec![CANCEL]);
        }
        (Some(invite), "compare") => return compare(title, invite, pair),
        (Some(invite), "asks") => return asks(title, invite, pair),
        (Some(invite), "done") => {
            let name = name_of(invite);
            let what = match (invite.is_for_person, pair.is_check) {
                (_, true) => format!("“{name}” is verified."),
                _ if pair.child.is_some() => "The child’s device is set up.".to_owned(),
                _ if pair.is_pass => format!("You can use “{name}” as a guest now."),
                (false, _) if pair.is_new => {
                    format!(
                        "This device is now one of the devices of “{}”.",
                        owner(invite)
                    )
                }
                (true, _) => format!("You’re connected with “{name}”."),
                (false, _) => format!("“{name}” and this device are connected."),
            };
            let parts = vec![
                sign("sf:checkmark.circle.fill fd:emblem-default"),
                middle(&what),
            ];
            return look(260, parts, vec![("done", "Done", "primary", true)]);
        }
        (Some(invite), "failed") => return failed(title, &why(&invite.error, pair), pair),
        (None, _) if pair.seen == "done" => {
            let parts = vec![middle("The connection was set up.")];
            return look(200, parts, vec![("done", "Done", "primary", true)]);
        }
        // It is gone, as it has expired or was canceled elsewhere.
        (None, _) if !pair.seen.is_empty() => {
            return failed(title, &why("expired", pair), pair);
        }
        _ => {}
    }
    if pair.is_link {
        return use_pass(pair);
    }
    if pair.is_check {
        let parts = vec![middle("Waiting for the other device…")];
        return look(200, parts, vec![CANCEL]);
    }
    let ways = Part::new("segmented", "pair-way", |id, page| {
        let options = Way::ALL.map(|(_, name, label)| format!("{name}={label}"));
        let props = [
            val("options", options.join("\n")),
            val("value", pair.way.name()),
            val("events", "change"),
            val("class", "self-center"),
        ];
        page.put("segmented", id, &props);
    });
    let mut parts = vec![ways, text("sheet-note", hint(pair), TEXT)];
    match pair.way {
        Way::Show => {
            let is_short = pair.is_short;
            parts.extend(match invite {
                Some(invite) => code(app, invite, is_short),
                None if pair.error.is_empty() => vec![middle("Creating a code…")],
                None => Vec::new(),
            });
            parts.extend(problem(&pair.error));
            let other = if is_short {
                "Show QR Code"
            } else {
                "Show Short Code"
            };
            let mut right = vec![CANCEL];
            match (invite, is_short) {
                (Some(i), false) if !i.text.is_empty() => {
                    right.push(("copy", "Copy as Text", "", true));
                }
                (None, _) if !pair.error.is_empty() => {
                    right.push(("again", "Try Again", "primary", true));
                }
                _ => {}
            }
            Look {
                left: Some(("other", other, "", true)),
                ..look(if is_short { 340 } else { 560 }, parts, right)
            }
        }
        Way::Enter => {
            parts.push(field("code", "Code", "7421-guitar-orbit", false));
            let is_waiting = pair.is_busy || pair.invite.is_some();
            if is_waiting {
                parts.push(text("pair-busy", "Connecting…", NOTE));
            }
            parts.extend(problem(&pair.error));
            let can = !pair.typed.trim().is_empty() && !is_waiting;
            look(
                330,
                parts,
                vec![CANCEL, ("next", "Continue", "primary", can)],
            )
        }
        Way::Nearby => {
            parts.push(nearby(app, pair));
            if is_connecting(pair) {
                parts.push(text("pair-busy", "Connecting…", NOTE));
            }
            parts.extend(problem(&pair.error));
            look(420, parts, vec![CANCEL])
        }
    }
}

/// Only the name that the other device says it has
pub fn name_of(invite: &Invite) -> &str {
    match &*invite.name {
        "" if invite.is_for_person => "Unnamed Person",
        "" => "Unnamed Device",
        name => name,
    }
}

fn sign(icon: &'static str) -> Part {
    Part::new("view", "sheet-sign", |id, page| {
        page.view(id, "w-full flex-row justify-center pt-3", |page| {
            page.any_icon("sheet-icon", icon, 48.0, "");
        });
    })
}

fn middle(content: &str) -> Part {
    text(
        "sheet-middle",
        content,
        "text-sm text-fg text-center w-full py-3",
    )
}

fn failed(title: &str, why: &str, pair: &Pair) -> Look {
    let mut right = vec![CANCEL];
    if !pair.is_check {
        right.push(("again", "Try Again", "primary", true));
    }
    Look {
        title: title.to_owned(),
        height: 260,
        parts: vec![
            sign("sf:exclamationmark.triangle fd:dialog-warning"),
            middle(why),
        ],
        left: None,
        right,
    }
}

/// The code of this device, large, and how long it can be used
fn code(app: &App, invite: &Invite, is_short: bool) -> Vec<Part> {
    let mut all = Vec::new();
    match (is_short, &app.qr) {
        (false, Some(qr)) if qr.text == invite.text => {
            let picture = qr.image.prop("background-image");
            let side = qr.width;
            all.push(Part::new("view", "pair-qr", |id, page| {
                page.view(id, "w-full shrink-0 flex-row justify-center", |page| {
                    let props = [
                        val(
                            "class",
                            format!("w-[{side}px] h-[{side}px] shrink-0 bg-white"),
                        ),
                        val("label", "QR code"),
                        picture,
                    ];
                    page.put("view", "pair-picture", &props);
                });
            }));
        }
        (true, _) if !invite.code.is_empty() => {
            let class = "text-2xl font-semibold text-fg text-center w-full py-4";
            all.push(text("pair-code", &invite.code, class));
        }
        _ if invite.text.is_empty() && invite.code.is_empty() => {
            all.push(middle("Creating a code…"));
        }
        // It is too long for a picture.
        _ => all.push(middle("Copy the code as text to use it.")),
    }
    let left = invite.until.map(|until| until.saturating_sub(app.now));
    let note = match left {
        Some(left) if left > 0 && invite.is_for_guest => {
            format!(
                "Valid until {}",
                words::at(invite.until.unwrap_or_default())
            )
        }
        Some(left) if left > 0 => {
            let left = formats::clock(left.unsigned_abs());
            format!("Expires in {left}. It can be used once.")
        }
        Some(_) => "This code has expired.".to_owned(),
        None if invite.is_for_guest => String::new(),
        None => "It can be used once.".to_owned(),
    };
    let class = "text-sm text-fg-muted text-center w-full";
    all.push(text("pair-until", &note, class));
    all
}

/// Someone has chosen another device.
fn is_connecting(pair: &Pair) -> bool {
    pair.is_busy || (pair.invite.is_some() && !pair.is_window)
}

fn nearby(app: &App, pair: &Pair) -> Part {
    let is_waiting = is_connecting(pair);
    Part::new("form-group", "pair-nearby", |id, page| {
        form::card(id, "Nearby devices", page, |page| {
            for (i, (_, name, kind)) in app.model.nearby.iter().enumerate() {
                let row = format!("near-{i}");
                let (icon, note) = (words::icon(kind), words::kind(kind));
                form::row_with_icon(&row, icon, name, note, page, |page| {
                    let mut props = vec![val("label", "Connect"), val("size", "sm")];
                    flag_if(&mut props, "disabled", is_waiting);
                    page.put("button", &format!("near-{i}"), &props);
                });
            }
            if app.model.nearby.is_empty() {
                form::plain_row("near-none", page, |page| {
                    page.text("near-none-text", "Searching…", NOTE);
                });
            }
        });
    })
}

/// What people here agree to when the numbers match, if no question about it follows
fn consequence(invite: &Invite, pair: &Pair) -> Option<String> {
    let name = name_of(invite);
    Some(match pair.child {
        _ if pair.is_check || invite.is_for_person => return None,
        Some(_) if pair.is_new => "This device is then set up for a child.".to_owned(),
        Some(_) => format!("“{name}” is then set up for a child."),
        None if invite.is_move => match &*invite.account {
            "" => "This device then moves to the account of the other one.".to_owned(),
            account => format!("This device then moves to {account}’s account."),
        },
        None if pair.is_new => format!(
            "This device is then added to the devices of “{}”. Only continue if that is you.",
            owner(invite)
        ),
        None => format!("“{name}” is then added to your devices."),
    })
}

fn compare(title: &str, invite: &Invite, pair: &Pair) -> Look {
    let digits = words::digits(&invite.digits);
    let name = name_of(invite);
    let question = match pair.is_check || invite.is_for_person {
        true => format!(
            "Does “{name}” see the same numbers? Ask in person or in a call, not in a message."
        ),
        // Its name isn't known here, only that of whoever it belongs to.
        false if pair.is_new => "Does the other device show the same numbers?".to_owned(),
        false => format!("Does “{name}” show the same numbers?"),
    };
    let class = "text-[40px] font-semibold text-fg text-center w-full py-4";
    let mut parts = vec![
        text("sheet-note", &question, TEXT),
        text("pair-digits", &digits, class),
    ];
    let consequence = consequence(invite, pair);
    parts.extend(consequence.map(|what| text("pair-means", &what, TEXT)));
    let mut right = vec![("no", "Numbers Are Different", "", true)];
    match pair.is_busy || invite.is_confirmed {
        // The numbers stay, as someone may still have to compare them there.
        true => parts.push(text("pair-busy", &there(invite, pair), NOTE)),
        false => right.push(("yes", "Numbers Match", "primary", !digits.is_empty())),
    }
    parts.extend(problem(&pair.error));
    Look {
        title: title.to_owned(),
        height: 320,
        parts,
        left: None,
        right,
    }
}

/// Someone has agreed here, but not there yet. What has to be done on the other side now
fn there(invite: &Invite, pair: &Pair) -> String {
    match pair.child {
        Some(_) if pair.is_new => "An adult has to confirm this on their device.".to_owned(),
        Some(_) => "Confirm on the child’s device.".to_owned(),
        None if invite.is_for_person => format!("“{}” has to confirm this, too.", name_of(invite)),
        None => "Confirm on the other device.".to_owned(),
    }
}

/// A question about what the other side is, and what it means to agree
struct Agreement {
    question: String,
    notes: Vec<String>,
    no: &'static str,
    yes: &'static str,
}

/// Whose devices this one would be among
fn owner(invite: &Invite) -> &str {
    if invite.name.is_empty() {
        "Unnamed Person"
    } else {
        &invite.name
    }
}

/// On the device that gets into the account of the other one
fn joining(invite: &Invite, pair: &Pair) -> Agreement {
    let name = owner(invite);
    if pair.child.is_some() {
        return Agreement {
            question: "Set up this device for a child?".to_owned(),
            notes: vec![
                format!(
                    "“{name}” and the other adults in the family decide who the child gets to know. The child sees all of that."
                ),
                format!("Only continue if “{name}” is an adult in your family."),
            ],
            no: "Cancel",
            yes: "Set Up",
        };
    }
    Agreement {
        question: format!("Add this device to the devices of “{name}”?"),
        notes: vec![
            "The other devices can then use its clipboard, send files to it, and remove it."
                .to_owned(),
            "Only continue if that is you.".to_owned(),
        ],
        no: "Cancel",
        yes: "Join",
    }
}

/// Someone has scanned or opened a guest pass, which doesn't do anything by itself.
fn use_pass(pair: &Pair) -> Look {
    let is_busy = is_connecting(pair);
    let note = "This device can then do what the pass allows on the other one, until it ends. The other device sees the name of this one.";
    let mut parts = vec![
        text(
            "ask-title",
            "Use this guest pass?",
            "text-base font-semibold text-fg w-full",
        ),
        text("sheet-note", note, TEXT),
    ];
    if is_busy {
        parts.push(text("pair-busy", "Connecting…", NOTE));
    }
    parts.extend(problem(&pair.error));
    Look {
        title: "Guest Pass".to_owned(),
        height: 260,
        parts,
        left: None,
        right: vec![CANCEL, ("yes", "Use Pass", "primary", !is_busy)],
    }
}

/// Why it has ended. Codes of this device aren't created on the other one.
fn why(error: &str, pair: &Pair) -> String {
    let is_shown = pair.way == Way::Show;
    match error {
        "expired" if pair.is_pass => "This guest pass has ended. Ask for a new one.",
        "used" if pair.is_pass => "Too many devices have used this guest pass. Ask for a new one.",
        "wrong" if pair.is_pass => "This guest pass can’t be used any more. Ask for a new one.",
        "expired" if pair.is_check || pair.way == Way::Nearby => "This took too long. Try again.",
        "expired" if is_shown => "The code has expired.",
        "used" if is_shown => "This code was used already.",
        "void" if is_shown => "The code was entered incorrectly too many times.",
        error => return words::error(error),
    }
    .to_owned()
}

/// Two new devices have found each other.
fn your_name(pair: &Pair) -> Look {
    let note = "This is your first device. People you connect with see this name.";
    let mut parts = vec![
        text("sheet-note", note, TEXT),
        field("name", "Your name", "Ana Silva", false),
    ];
    if pair.is_busy {
        parts.push(text("pair-busy", "Connecting…", NOTE));
    }
    parts.extend(problem(&pair.error));
    let can = !pair.name.trim().is_empty() && !pair.is_busy;
    Look {
        title: "Your Name".to_owned(),
        height: 270,
        parts,
        left: None,
        right: vec![CANCEL, ("next", "Continue", "primary", can)],
    }
}

/// Both devices were used before, but a device can only be in one account.
fn moving(invite: &Invite) -> Agreement {
    let question = match &*invite.account {
        "" => "Move this device to the other account?".to_owned(),
        name => format!("Move this device to {name}’s account?"),
    };
    let notes = [
        "The people, groups, and shared folders that you have here come along.",
        "The account that this device has now ends if no other device uses it.",
        "Only continue if the other device is yours, too. For someone else’s, choose “Add Person” instead.",
    ];
    Agreement {
        question,
        notes: notes.map(str::to_owned).to_vec(),
        no: "Don’t Move",
        yes: "Move",
    }
}

/// The last step: what the other one gets, or this one. Both sides are asked, and nothing happens before both have agreed.
fn asks(title: &str, invite: &Invite, pair: &Pair) -> Look {
    if pair.is_busy || invite.is_confirmed {
        return Look {
            title: title.to_owned(),
            height: 200,
            parts: vec![middle(&there(invite, pair))],
            left: None,
            right: vec![CANCEL],
        };
    }
    let is_child = pair.child.is_some();
    let Agreement {
        question,
        notes,
        no,
        yes,
    } = match () {
        () if pair.is_new && !invite.is_for_person => joining(invite, pair),
        () if invite.is_move => moving(invite),
        () => adding(invite, pair),
    };
    let mut parts = vec![text(
        "ask-title",
        &question,
        "text-base font-semibold text-fg w-full",
    )];
    let notes = notes.iter().enumerate();
    parts.extend(notes.map(|(i, note)| text(&format!("ask-note-{i}"), note, TEXT)));
    // Adults decide that. The device of the child only hears of it.
    if is_child && !pair.is_new {
        parts.push(choices("child-managed", "", flag("only-people"), |page| {
            let note = "They can install apps and updates, and restart it. The child sees this.";
            form::row(
                "child-manage",
                "Let adults manage this device",
                note,
                page,
                |page| {
                    form::switch("child-manage", pair.is_managed, page);
                },
            );
        }));
    }
    parts.extend(problem(&pair.error));
    Look {
        title: title.to_owned(),
        height: if is_child { 420 } else { 340 },
        parts,
        left: None,
        right: vec![("no", no, "", true), ("yes", yes, "primary", true)],
    }
}

/// On the device that lets another one or a person in
fn adding(invite: &Invite, pair: &Pair) -> Agreement {
    let name = name_of(invite);
    let child = pair.child.as_ref().map(|(_, child)| &**child);
    let (question, notes, yes): (_, &[&str], _) = match invite.is_for_person {
        _ if child.is_some() => (
            match child.unwrap_or_default() {
                "" => format!("Set up “{name}” for a child?"),
                child => format!("Set up “{name}” for “{child}”?"),
            },
            &[
                "The child gets an account of their own, and is a child in your family.",
                "Adults in it decide who the child gets to know. The child sees all of that.",
                "Someone who can reinstall the device can get around these rules.",
            ],
            "Set Up",
        ),
        true => (
            format!("Connect with “{name}”?"),
            &[
                "They can see when you’re online, and ask to send you files.",
                "Everything else is asked first, or isn’t allowed. You can change this for each person.",
            ],
            "Connect",
        ),
        false => (
            format!("Add “{name}” to your devices?"),
            &[
                "It can then use your clipboard, send files to your devices, and add or remove devices.",
                "Only continue if you have this device in front of you. If someone asked you to do this, choose “Don’t Add”.",
                "All of your other devices show that it was added.",
            ],
            "Add Device",
        ),
    };
    let no = match invite.is_for_person {
        _ if child.is_some() => "Don’t Set Up",
        true => "Don’t Connect",
        false => "Don’t Add",
    };
    Agreement {
        question,
        notes: notes.iter().map(|&note| note.to_owned()).collect(),
        no,
        yes,
    }
}

/// Whether someone may be compared with, or is already
pub fn can_compare(person: &Person) -> bool {
    person.state == "accepted" && !person.is_verified
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_as_people_write_them() {
        for typed in ["482915", " 482 915 ", "482-915"] {
            assert_eq!(six_digits(typed).as_deref(), Some("482915"));
        }
        for typed in ["", "48291", "4829151", "48291x", "٤٨٢٩١٥"] {
            assert_eq!(six_digits(typed), None, "{typed}");
        }
    }
}
