//! The sheets: recovering an account, connecting with a device or a person, and so on. Only one is there at a
//! time, and all are made of the same parts, so that one step can follow another in the same window.

use std::fmt;
use std::sync::atomic::Ordering;

use byo::Prop;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::form;
use byo_kit::out::{flag, options, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::{tr, tr_later, tr_now, trc};

use crate::begin::{self, Begin, Provider, Step};
use crate::model::{Device, Invite, Person, State};
use crate::tasks::{Outcome, Task};
use crate::{Pages, family, words};

pub(crate) const NOTE: &str = "text-sm text-fg-muted w-full";
pub(crate) const TEXT: &str = "text-sm text-fg w-full";
const WIDTH: u32 = 460;

/// Connecting with a device of one's own, or with a person. They never mix.
#[derive(Debug, PartialEq)]
pub struct Pair {
    pub is_for_person: bool,
    /// It is for a child who has no account yet: the group, and what the child is called
    pub child: Option<(String, String)>,
    /// The person should then get into a group.
    pub member: Option<Joining>,
    /// Which question to the service counts. Answers to older ones are for something that nobody wants any more.
    pub turn: u64,
    /// The code of this device, or what has come of any way to connect
    pub invite: Option<String>,
    /// That is only so that others nearby find this device in the meantime.
    pub window: Option<String>,
    /// The two were asked for, and there is no answer yet.
    pub is_making: bool,
    pub is_opening: bool,
    /// When something was heard of them last
    pub since: i64,
    /// There can't be a short code, so there is one that is long, with a picture.
    pub is_long: bool,
    /// The camera looks for the code of the other device.
    pub is_scanning: bool,
    /// One enters the code of the other device here, instead of showing the one of this device.
    pub is_entering: bool,
    /// Where to look for that, if this device has no account yet
    pub server: String,
    /// The code of another device was entered, or one nearby was chosen.
    pub is_joining: bool,
    /// It got to where both sides have something to do.
    pub was_met: bool,
    /// What was entered is the text of a guest pass.
    pub is_pass: bool,
    /// Someone has opened that, so nobody has entered anything here.
    pub is_link: bool,
    /// This device had no account when it began, so it gets into that of the other side.
    pub is_new: bool,
    /// The last state of it that was there. It can be gone after that.
    pub seen: String,
    /// Someone enters a name for the new account here, not on the other device.
    pub is_found: bool,
    /// What was in the field for it at first
    pub first_name: String,
    pub name: String,
    pub typed: String,
    /// Something was entered, chosen or confirmed, and there is no answer yet.
    pub is_busy: bool,
    pub error: String,
    /// It is only about comparing numbers with someone who is known already.
    pub is_check: bool,
    /// Adults may manage the device of the child.
    pub is_managed: bool,
    /// What the other device may use here without a question
    pub allow: Vec<&'static str>,
}

impl Pair {
    pub fn new(is_for_person: bool) -> Self {
        Self {
            is_for_person,
            child: None,
            member: None,
            turn: 0,
            invite: None,
            window: None,
            is_making: false,
            is_opening: false,
            since: 0,
            is_long: false,
            is_scanning: false,
            is_entering: false,
            server: String::new(),
            is_joining: false,
            was_met: false,
            is_pass: false,
            is_link: false,
            is_new: false,
            seen: String::new(),
            is_found: false,
            first_name: String::new(),
            name: String::new(),
            typed: String::new(),
            is_busy: false,
            error: String::new(),
            is_check: false,
            is_managed: true,
            allow: Vec::new(),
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

    /// Both sides have something to do or to read now. A code of this device that has ended is no reason to stop, as there
    /// is a new one.
    pub fn is_met(&self) -> bool {
        match &*self.seen {
            "" | "waiting" => false,
            "failed" => self.was_met || self.is_joining || self.is_check,
            _ => true,
        }
    }

    /// Whether this device shows a code
    pub fn has_code(&self) -> bool {
        !self.is_entering && !self.is_link && !self.is_check
    }

    /// Whether one can enter the code of another device
    pub fn has_field(&self) -> bool {
        self.is_entering && !self.is_link && !self.is_check
    }

    /// Both can be done on both sides, but not for a child, as adults choose the group.
    pub fn can_turn(&self) -> bool {
        self.child.is_none() && !self.is_link && !self.is_check
    }

    /// Whether someone can say here what the other device may do without a question, which is only for one's own
    pub fn has_choice(&self, invite: &Invite) -> bool {
        let is_own = !invite.is_for_person && !invite.is_for_guest && !invite.is_for_child;
        is_own && !self.is_for_person && self.child.is_none() && !self.is_check && !self.is_pass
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
}

/// What a guest can be given: the features, and what they are called
pub const FOR_GUESTS: [(&str, &str, &str); 3] = [
    (
        "play",
        tr_later!("Play videos and music here"),
        // Translators: What a guest may do: play videos and music here
        tr_later!("Play"),
    ),
    ("print", tr_later!("Print"), tr_later!("Print")),
    (
        "send",
        tr_later!("Send files to this device"),
        tr_later!("Send"),
    ),
];

/// Help with this device
#[derive(Debug, Default, PartialEq)]
pub struct Helping {
    /// For whoever has no account in common with this one
    pub code: String,
    pub error: String,
    pub is_busy: bool,
}

/// Someone for a shared group
#[derive(Debug, Default, PartialEq)]
pub struct Joining {
    /// Nothing for a family that isn't there yet
    pub group: String,
    pub role: String,
    /// Nothing for someone who isn't known yet
    pub person: String,
    /// They should also help with recovery.
    pub is_trusted: bool,
    pub error: String,
    pub is_busy: bool,
}

/// The name of a child
#[derive(Debug, Default, PartialEq)]
pub struct Naming {
    /// The group that the child gets into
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
    /// Setting up an account
    Begin(Begin),
    /// What others see, before connecting with the first person
    Name {
        /// What was in the field at first
        first: String,
        name: String,
        error: String,
        is_busy: bool,
    },
    /// How to recover an account whose devices are lost
    BackIn {
        provider: Provider,
    },
    /// The numbers for a trusted person, once they are there
    Digits {
        address: String,
        /// The address of that person
        helper: String,
        digits: String,
        error: String,
        is_busy: bool,
    },
    /// Recover it with an address and a password
    SignIn {
        /// The provider that was chosen, for those who only type what is before the `@`
        host: String,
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
        server: String,
        is_scanning: bool,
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
    /// An own device that got in without another one: what it may use here without a question
    Confirm {
        device: String,
        allow: Vec<&'static str>,
        error: String,
        is_busy: bool,
    },
    Member(Joining),
    Child(Naming),
    GetHelp(Helping),
    /// The code of someone who needs help
    GiveHelp {
        typed: String,
        error: String,
        is_busy: bool,
    },
    /// The code of a team, for devices that it should manage
    TeamCode(String),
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
        address: String,
        /// Some servers want one for a new account.
        invitation: Option<String>,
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
pub(crate) type Button = (&'static str, &'static str, &'static str, bool);

/// What a sheet looks like now
pub(crate) struct Look {
    pub title: String,
    pub parts: Vec<Part>,
    /// Alone at the left
    pub left: Option<Button>,
    /// The last one is what Enter means.
    pub right: Vec<Button>,
}

/// What the sheet got last
#[derive(Default)]
pub struct Drawn {
    is_there: bool,
    title: String,
    head: Parts,
    parts: Parts,
    actions: Actions,
}

/// What nobody can press from another device, whatever they are allowed
pub fn here() -> Prop {
    val("only-people", "here")
}

impl Drawn {
    pub fn update(&mut self, app: &Pages, page: &mut Page) {
        let Some(sheet) = &app.sheet else {
            if self.is_there {
                page.remove("app-window", "dp-sheet");
                *self = Self::default();
            }
            return;
        };
        let look = look(app, sheet);
        if !self.is_there {
            self.is_there = true;
            open(app, &look.title, page);
        } else if self.title != look.title {
            page.patch("app-window", "dp-sheet", &[val("title", &*look.title)]);
        }
        self.title.clone_from(&look.title);
        let mut head = Vec::new();
        head.extend(symbol(app, sheet).map(sign));
        let class = "text-base font-semibold text-fg text-center w-full shrink-0 skin-sheet-title";
        head.push(text("dp-sheet-title", &look.title, class));
        head.extend(match sheet {
            Sheet::Begin(begin) if begin.step == Step::Account && !begin.is_new => {
                Some(begin.provider.part(true))
            }
            Sheet::BackIn { provider } => Some(provider.part(false)),
            _ => None,
        });
        self.head.update("dp-sheet-head", head, page);
        self.parts.update("dp-sheet-main", look.parts, page);
        let people = match sheet {
            Sheet::Allow { .. } | Sheet::Setup { .. } | Sheet::Confirm { .. } => here(),
            _ => flag("only-people"),
        };
        // No other program may agree to anything here.
        let actions = actions(look.left, look.right).all_with(&people);
        actions.update(&mut self.actions, "dp-sheet-dialog", page);
    }
}

fn open(app: &Pages, title: &str, page: &mut Page) {
    let window = [
        val("title", title),
        val("app-id", app.app_id),
        val("parent", &*app.window),
        val("width", WIDTH.to_string()),
        flag("fixed"),
        flag("fit-height"),
        flag("sheet"),
        flag("modal"),
    ];
    let body = byo_kit::page::sheet("keydown");
    // Its title is below a symbol, so it is in the content.
    let dialog = Dialog::new("dp-sheet-dialog", "", Actions::new()).fills();
    page.put_with("app-window", "dp-sheet", &window, |page| {
        page.put_with("view", "dp-sheet-body", &body, |page| {
            dialog.draw(page, |page| {
                page.view("dp-sheet-head", "w-full shrink-0 flex-col gap-2", |_| ());
                page.middle("dp-sheet-all", |page| {
                    page.view("dp-sheet-main", "w-full shrink-0 flex-col gap-3", |_| ());
                });
            });
        });
    });
}

/// What each of the buttons is for
fn actions(left: Option<Button>, right: Vec<Button>) -> Actions {
    let looks = |all: Actions, (_, _, variant, is_possible): Button| {
        let variant = if variant.is_empty() {
            "default"
        } else {
            variant
        };
        all.variant(variant).disabled_if(!is_possible)
    };
    let mut all = Actions::new();
    if let Some(left) = left {
        all = looks(all.extra(&format!("dp-sheet-{}", left.0), left.1), left);
    }
    for one in right {
        let id = format!("dp-sheet-{}", one.0);
        let added = match (one.0, one.2) {
            ("cancel" | "no" | "begin-skip", "") => all.cancel(&id, one.1),
            ("copy", _) => all.also(&id, one.1),
            _ => all.confirm(&id, one.1),
        };
        all = looks(added, one);
    }
    all
}

/// A card with buttons that agree to something. No other program may press them.
pub(crate) fn choices(id: &str, title: &str, people: Prop, rows: impl FnOnce(&mut Page)) -> Part {
    Part::new("form-group", id, |id, page| {
        form::card(id, title, page, rows);
        page.patch("form-group", id, &[people]);
    })
}

pub(crate) fn text(id: &str, content: &str, class: &str) -> Part {
    Part::new("text", id, |id, page| page.text(id, content, class))
}

/// What went wrong, if something did
pub(crate) fn problem(error: &str) -> Option<Part> {
    (!error.is_empty()).then(|| text("dp-sheet-error", error, "text-sm text-danger w-full"))
}

/// A field with its label. What is in it stays there, as the app never says anything else about it.
pub(crate) fn field(name: &str, label: &str, placeholder: &str, is_long: bool) -> Part {
    field_with(name, label, placeholder, is_long, "")
}

/// What someone wants to be called, with the name of their user account on this computer as `first`
pub(crate) fn own_name(first: &str) -> Part {
    field_with(
        "name",
        tr!("Your name"),
        tr!("e.g. Ana Silva"),
        false,
        first,
    )
}

/// `first` is what is in it at first.
fn field_with(name: &str, label: &str, placeholder: &str, is_long: bool, first: &str) -> Part {
    Part::new("view", format!("dp-field-{name}"), |id, page| {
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
                "email" | "address" | "helper" => "email",
                _ => "",
            };
            props.extend((!purpose.is_empty()).then(|| val("purpose", purpose)));
            props.extend((name == "email").then(|| val("format", "email")));
            props.extend((!first.is_empty()).then(|| val("default-value", first)));
            if is_long {
                props.extend([flag("multiline"), flag("submit"), val("rows", "4")]);
            }
            page.put("text-field", &format!("dp-in-{name}"), &props);
        });
    })
}

impl Sheet {
    /// For someone who is trusted, with those there are already
    pub(crate) fn digits(digits: String) -> Self {
        Self::Digits {
            address: String::new(),
            helper: String::new(),
            digits,
            error: String::new(),
            is_busy: false,
        }
    }

    /// What went wrong, and whether an answer is still missing, for those that wait for one
    pub fn status(&mut self) -> Option<(&mut String, &mut bool)> {
        match self {
            Self::Begin(begin) => Some((&mut begin.error, &mut begin.is_busy)),
            Self::Name { error, is_busy, .. }
            | Self::Kit { error, is_busy, .. }
            | Self::Digits { error, is_busy, .. }
            | Self::SignIn { error, is_busy, .. }
            | Self::Approve { error, is_busy, .. }
            | Self::Code { error, is_busy, .. }
            | Self::Password { error, is_busy, .. }
            | Self::Help { error, is_busy, .. }
            | Self::Confirm { error, is_busy, .. }
            | Self::GiveHelp { error, is_busy, .. }
            | Self::Allow { error, is_busy }
            | Self::Replace { error, is_busy }
            | Self::Guest { error, is_busy, .. }
            | Self::Setup { error, is_busy, .. }
            | Self::Server { error, is_busy, .. } => Some((error, is_busy)),
            Self::Child(naming) => Some((&mut naming.error, &mut naming.is_busy)),
            Self::Member(joining) => Some((&mut joining.error, &mut joining.is_busy)),
            Self::GetHelp(help) => Some((&mut help.error, &mut help.is_busy)),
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
pub fn first_field(sheet: &Sheet, is_on_phone: bool) -> &'static str {
    match sheet {
        Sheet::Begin(begin) => begin.first_field(),
        Sheet::Name { .. } | Sheet::Child(_) => "dp-in-name",
        Sheet::Kit {
            is_scanning: true, ..
        } => "dp-sheet-body",
        Sheet::Kit { .. } => "dp-in-kit",
        Sheet::SignIn { .. } => "dp-in-address",
        Sheet::Digits { digits, .. } if digits.is_empty() => "dp-in-address",
        Sheet::Code { .. } => "dp-in-mail-code",
        Sheet::Password { .. } => "dp-in-email",
        Sheet::Help { .. } => "dp-in-digits",
        Sheet::Contact { .. } => "dp-in-find",
        Sheet::GiveHelp { .. } => "dp-in-help-code",
        Sheet::Setup { .. } => "dp-in-setup-code",
        Sheet::Pair(pair) if pair.is_found => "dp-in-name",
        Sheet::Pair(pair) if !pair.has_field() || pair.is_met() || pair.is_scanning => {
            "dp-sheet-body"
        }
        // The keyboard would cover the code, and one mostly scans that.
        Sheet::Pair(_) if is_on_phone => "dp-sheet-body",
        Sheet::Pair(_) => "dp-in-code",
        Sheet::Lost(_) => "dp-in-message",
        Sheet::Server { invitation, .. } if invitation.is_some() => "dp-in-invitation",
        Sheet::Server { .. } => "dp-in-server",
        _ => "dp-sheet-body",
    }
}

fn sign(icon: &'static str) -> Part {
    Part::new("view", "dp-sheet-sign", |id, page| {
        page.view(id, "w-full flex-row justify-center", |page| {
            page.any_icon("dp-sheet-icon", icon, 40.0, "text-accent");
        });
    })
}

/// What a sheet is about, as a picture above its title
fn symbol(app: &Pages, sheet: &Sheet) -> Option<&'static str> {
    Some(match sheet {
        Sheet::Begin(begin) if begin.step == Step::Family && app.asks_about_family() => {
            begin::FAMILY
        }
        Sheet::Name { .. } => PERSON,
        Sheet::BackIn { .. }
        | Sheet::Digits { .. }
        | Sheet::SignIn { .. }
        | Sheet::Approve { .. }
        | Sheet::Code { .. }
        | Sheet::Wait { .. }
        | Sheet::Password { .. }
        | Sheet::Kit { .. } => RECOVERY,
        Sheet::Trust | Sheet::Help { .. } | Sheet::Member(_) | Sheet::Child(_) => PEOPLE,
        Sheet::GetHelp(_) | Sheet::GiveHelp { .. } => HELP,
        Sheet::Pair(pair) if pair.is_for_person || pair.is_found => PERSON,
        // The code needs the space.
        Sheet::Pair(pair) if !pair.is_met() && app.qr.is_some() => return None,
        Sheet::Pair(_) => DEVICES,
        Sheet::Confirm { device, .. } | Sheet::Lost(Lost { device, .. }) => {
            words::icon(app.model.device(device).map_or("", |d| &*d.kind))
        }
        _ => return None,
    })
}

pub const PERSON: &str = "sf:person.crop.circle fd:avatar-default";
pub const PEOPLE: &str = "sf:person.2 fd:system-users";
pub const DEVICES: &str = "sf:laptopcomputer.and.iphone fd:computer-laptop fd:computer";
pub const RECOVERY: &str = "sf:key fd:dialog-password";
const HELP: &str = "sf:lifepreserver fd:help-browser";

pub(crate) fn cancel() -> Button {
    ("cancel", tr!("Cancel"), "", true)
}

fn look(app: &Pages, sheet: &Sheet) -> Look {
    match sheet {
        Sheet::Begin(begin) => begin::look(app, begin),
        Sheet::Name {
            first,
            name,
            error,
            is_busy,
        } => {
            let note = tr!("People you connect with see this name.");
            let mut parts = vec![text("dp-sheet-note", note, NOTE), own_name(first)];
            parts.extend(problem(error));
            let can = !name.trim().is_empty() && !is_busy;
            Look {
                title: tr!("Your Name").to_owned(),
                parts,
                left: None,
                right: vec![cancel(), ("next", tr!("Continue"), "primary", can)],
            }
        }
        Sheet::BackIn { provider } => {
            let people = || flag("only-people");
            let mut parts: Vec<_> = provider.field().into_iter().collect();
            parts.push(choices("dp-back-own", "", people(), |page| {
                let (label, note) = (tr!("Another Device"), tr!("Enter a code that it shows"));
                begin::way("dp-sheet-back-device", DEVICES, label, note, page);
                let note = tr!("Then confirm on a device or by email");
                begin::way(
                    "dp-sheet-back-password",
                    RECOVERY,
                    tr!("Password"),
                    note,
                    page,
                );
            }));
            let title = tr!("If you’ve lost all of your devices");
            parts.push(choices("dp-back-ways", title, people(), |page| {
                for (name, icon, label, note) in WAYS_BACK {
                    let (label, note) = (tr_now!(label), tr_now!(note));
                    begin::way(&format!("dp-sheet-back-{name}"), icon, label, note, page);
                }
            }));
            Look {
                title: tr!("Sign In").to_owned(),
                parts,
                left: None,
                right: vec![cancel()],
            }
        }
        Sheet::Digits {
            address,
            helper,
            digits,
            error,
            is_busy,
        } => {
            let is_filled = address.contains('@') && helper.contains('@');
            look_of_digits(digits, error, is_filled, *is_busy)
        }
        Sheet::SignIn {
            address,
            password,
            error,
            is_busy,
            ..
        } => {
            let mut parts = vec![
                field(
                    "address",
                    tr!("Address of your account"),
                    "ana@example.org",
                    false,
                ),
                field("password", tr!("Password"), "", false),
            ];
            parts.extend(problem(error));
            let can = !address.trim().is_empty() && !password.0.is_empty() && !is_busy;
            Look {
                title: tr!("Sign In").to_owned(),
                parts,
                left: None,
                right: vec![cancel(), ("next", tr!("Sign In"), "primary", can)],
            }
        }
        Sheet::Approve {
            digits,
            invite,
            is_confirmed,
            error,
            is_busy,
        } => {
            let has_digits = !digits.is_empty();
            let what = tr!("Turn on one of your other devices. It asks you to confirm.");
            let mut parts = vec![text("dp-sheet-note", what, TEXT)];
            match has_digits {
                true => {
                    let same = tr!("Only confirm if both show the same numbers:");
                    parts.push(text("dp-approve-same", same, TEXT));
                    parts.push(text(
                        "dp-approve-digits",
                        &words::digits(digits),
                        byo_kit::alert::NUMBER,
                    ));
                }
                false if error.is_empty() => parts.push(busy(
                    "dp-sheet-middle",
                    tr!("Waiting for the other device…"),
                    MIDDLE,
                )),
                false => {}
            }
            if *is_confirmed {
                parts.push(text(
                    "dp-pair-busy",
                    tr!("Confirm on the other device."),
                    NOTE,
                ));
            }
            parts.extend(problem(error));
            let mut right = vec![cancel()];
            if has_digits && invite.is_some() {
                // Translators: A sentence on a button: both devices show the same numbers
                right.push(("yes", tr!("Numbers Match"), "primary", !is_confirmed));
            }
            Look {
                title: tr!("Confirm on Another Device").to_owned(),
                parts,
                left: Some(("no-devices", tr!("I’ve Lost Them…"), "ghost", !is_busy)),
                right,
            }
        }
        Sheet::Code {
            typed,
            error,
            is_busy,
        } => {
            let note = tr!(
                "Enter the code that was sent to your email address. If you still have other devices, you have to confirm this one on each of them."
            );
            let mut parts = vec![
                text("dp-sheet-note", note, TEXT),
                // Translators: A code that one enters to sign in or connect
                field("mail-code", tr!("Code"), "482 915", false),
            ];
            parts.extend(problem(error));
            let can = !typed.trim().is_empty() && !is_busy;
            Look {
                title: tr!("Check Your Email").to_owned(),
                parts,
                left: None,
                right: vec![cancel(), ("next", tr!("Continue"), "primary", can)],
            }
        }
        Sheet::Wait { until } => {
            let when = tr!(
                "You can use your account from {time}.",
                time = words::at(*until)
            );
            Look {
                title: tr!("Recover Account").to_owned(),
                parts: vec![middle(&when), text("dp-wait-why", tr_now!(WHY_WAIT), NOTE)],
                left: None,
                right: vec![("cancel", tr!("Done"), "primary", true)],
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
            let note = tr!(
                "If you lose all of your devices, you can sign in with these on a new one, and enter a code that comes by email."
            );
            let mut parts = vec![
                text("dp-sheet-note", note, TEXT),
                field_with("email", tr!("Email address"), "ana@example.org", false, old),
                field("password", tr!("New password"), "", false),
                field("again", tr!("Repeat the password"), "", false),
                text("dp-password-guess", tr_now!(GUESS), NOTE),
            ];
            let is_different = !again.0.is_empty() && password != again;
            let is_done = again.0.len() >= password.0.len();
            // Nobody has to be told that while they are still typing.
            let different = tr!("The passwords are different.");
            parts.extend(problem(match is_different && is_done {
                true => different,
                false => error,
            }));
            let is_filled = email.contains('@') && !password.0.is_empty() && password == again;
            Look {
                title: tr!("Email and Password").to_owned(),
                parts,
                left: None,
                right: vec![
                    cancel(),
                    (
                        "next",
                        tr!("Set Password"),
                        "primary",
                        is_filled && !is_busy,
                    ),
                ],
            }
        }
        Sheet::Kit {
            typed,
            server,
            is_scanning,
            error,
            is_busy,
            ..
        } => {
            if *is_scanning {
                let note = tr!("Hold the page in front of the camera.");
                let mut parts = vec![text("dp-sheet-note", note, TEXT), scanner()];
                parts.extend(is_busy.then(|| busy("dp-sheet-busy", tr!("Recovering…"), NOTE)));
                parts.extend(problem(error));
                return Look {
                    title: tr!("Recovery Kit").to_owned(),
                    parts,
                    left: Some(("type", tr!("Enter Words…"), "", !is_busy)),
                    right: vec![cancel()],
                };
            }
            let note = tr!("Open the file that you saved, or enter what is on the page.");
            let mut parts = vec![
                text("dp-sheet-note", note, TEXT),
                field("kit", tr!("24 words"), "", true),
                field(
                    "server",
                    tr!("Server of the account"),
                    "devices.example.org",
                    false,
                ),
            ];
            if app.has_camera.load(Ordering::Relaxed) {
                parts.insert(1, scan_button(*is_busy));
            }
            parts.extend(problem(error));
            let can = crate::paper::read(typed).is_some() && !server.trim().is_empty() && !is_busy;
            Look {
                title: tr!("Recovery Kit").to_owned(),
                parts,
                left: Some(("open", tr!("Open File…"), "", !is_busy)),
                right: vec![cancel(), ("next", tr!("Recover Account"), "primary", can)],
            }
        }
        Sheet::Trust => look_of_trust(app),
        Sheet::Confirm {
            device,
            allow,
            error,
            is_busy,
        } => look_of_confirm(app, device, allow, error, *is_busy),
        Sheet::Member(joining) => look_of_member(app, joining),
        Sheet::Child(naming) => {
            let note = tr!("Have the child’s device in front of you.");
            let mut parts = vec![
                text("dp-sheet-note", note, TEXT),
                field("name", tr!("Name of the child"), tr!("e.g. Ben"), false),
            ];
            parts.extend(problem(&naming.error));
            Look {
                title: tr!("Child’s Name").to_owned(),
                parts,
                left: None,
                right: vec![
                    cancel(),
                    (
                        "next",
                        tr!("Continue"),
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
            let call = tr!(
                "Someone wants to recover the account of “{name}”. Call them on a number that you know, or meet them.",
                name
            );
            let sure = tr!(
                "Only continue if you’re sure that it’s them. Messages can be from someone else, who could then use the account."
            );
            let mut parts = vec![
                text("dp-sheet-note", &call, TEXT),
                text("dp-help-sure", sure, TEXT),
                field(
                    "digits",
                    tr!("The six digits that they tell you"),
                    "482 915",
                    false,
                ),
            ];
            parts.extend(problem(error));
            let can = six_digits(typed).is_some() && !is_busy;
            Look {
                title: tr!("Is This “{name}”?", name),
                parts,
                left: None,
                right: vec![cancel(), ("next", tr!("It’s Them"), "primary", can)],
            }
        }
        Sheet::Pair(pair) => look_of_pair(app, pair),
        Sheet::GetHelp(help) => look_of_help(app, help),
        Sheet::GiveHelp {
            typed,
            error,
            is_busy,
        } => {
            let note = tr!(
                "The other person opens Settings, chooses General, Help and Management, and Get Help…, and tells you the code. You see their screen once they have agreed."
            );
            let mut look = look_of_code(
                tr!("Help Someone"),
                note,
                "help-code",
                tr!("Continue"),
                typed,
                error,
                *is_busy,
            );
            if *is_busy {
                // Someone there is asked, which can take a while.
                let what = tr!("Waiting for the other person to allow it…");
                look.parts.push(busy("dp-help-busy", what, NOTE));
            }
            look
        }
        Sheet::Setup {
            typed,
            error,
            is_busy,
        } => {
            let note = tr!(
                "An administrator of your team has this code. They can then change settings, install apps, and restart this device, also when nobody is here."
            );
            look_of_code(
                tr!("Enter Setup Code"),
                note,
                "setup-code",
                tr!("Allow"),
                typed,
                error,
                *is_busy,
            )
        }
        Sheet::TeamCode(code) => look_of_team_code(code),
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
            address,
            invitation,
            error,
            is_busy,
        } => {
            let note = tr!(
                "Your devices also find each other elsewhere. The server sees their network addresses, which of them \
                 connect, when, and how much they send. It can’t read what they send, or add a device, unless whoever \
                 runs it guesses a password that you have set for your account."
            );
            let hint = "devices.example.org";
            let mut parts = vec![
                text("dp-sheet-note", note, NOTE),
                field("server", tr!("Address of the server"), hint, false),
            ];
            if invitation.is_some() {
                parts.push(field("invitation", tr!("Invitation"), "", false));
            }
            parts.extend(problem(error));
            let can = !address.trim().is_empty() && !is_busy;
            Look {
                title: tr!("Server").to_owned(),
                parts,
                left: None,
                right: vec![cancel(), ("next", tr!("Save"), "primary", can)],
            }
        }
        Sheet::Contact { found, typed, .. } => {
            let note = tr!(
                "The name and photo of the contact are shown for this person. It doesn’t change what they can do."
            );
            let mut parts = vec![
                text("dp-sheet-note", note, NOTE),
                field("find", tr!("Contact"), tr!("Name"), false),
            ];
            parts.extend(found.iter().enumerate().map(|(i, found)| {
                Part::new("form-group", format!("dp-found-{i}"), |id, page| {
                    form::card(id, "", page, |page| {
                        form::row(
                            &format!("dp-found-{i}"),
                            &found.name,
                            &found.detail,
                            page,
                            |page| {
                                let props = [val("label", tr!("Choose")), val("size", "sm")];
                                page.put("button", &format!("dp-choose-{i}"), &props);
                            },
                        );
                    });
                })
            }));
            if found.is_empty() && !typed.trim().is_empty() {
                parts.push(text("dp-sheet-none", tr!("No contacts found"), NOTE));
            }
            Look {
                title: tr!("Choose Contact").to_owned(),
                parts,
                left: None,
                right: vec![cancel()],
            }
        }
    }
}

/// Whoever chooses this way has to know what it relies on.
pub const GUESS: &str = tr_later!(
    "Whoever runs the server could try to guess the password. Choose a long one that you don’t use anywhere else."
);

pub const WHY_WAIT: &str =
    tr_later!("Your other devices are told, and can refuse this until then.");

const WAYS_BACK: [(&str, &str, &str, &str); 2] = [
    (
        "kit",
        "sf:doc.text fd:text-x-generic",
        tr_later!("Recovery Kit"),
        tr_later!("The page or file that you’ve kept"),
    ),
    (
        "person",
        PERSON,
        tr_later!("Trusted Person"),
        tr_later!("They confirm that it’s you"),
    ),
];

/// What someone tells a trusted person
/// First the addresses, and then the digits, once a device of the other person has answered
fn look_of_digits(digits: &str, error: &str, is_filled: bool, is_busy: bool) -> Look {
    let mut parts = Vec::new();
    if !digits.is_empty() {
        let what = tr!(
            "Call a person you trust, or meet them, and tell them these digits, not in a message. They open Settings, choose People and Groups, and then you."
        );
        let long =
            tr!("You may have to wait after that. Your other devices are told, and can refuse it.");
        parts.push(text("dp-sheet-note", what, TEXT));
        parts.push(text(
            "dp-back-digits",
            &words::digits(digits),
            byo_kit::alert::NUMBER,
        ));
        parts.push(text("dp-back-long", long, NOTE));
    } else {
        let note = tr!(
            "The person you trust finds both addresses in Settings: they choose People and Groups, and then you."
        );
        parts.push(text("dp-sheet-note", note, TEXT));
        let own = tr!("Address of your account");
        parts.push(field("address", own, "ana@example.org", false));
        let theirs = tr!("Address of the person you trust");
        parts.push(field("helper", theirs, "ben@example.org", false));
        if is_busy {
            parts.push(busy(
                "dp-sheet-busy",
                tr!("Waiting for one of their devices to answer…"),
                NOTE,
            ));
        }
    }
    parts.extend(problem(error));
    let right = match digits.is_empty() {
        true => vec![
            cancel(),
            ("next", tr!("Continue"), "primary", is_filled && !is_busy),
        ],
        false => vec![("cancel", tr!("Close"), "", true)],
    };
    Look {
        title: tr!("Trusted Person").to_owned(),
        parts,
        left: None,
        right,
    }
}

fn look_of_trust(app: &Pages) -> Look {
    let can = tr!(
        "If you lose all of your devices, they can confirm that it’s you. They can’t see your files, or use your account."
    );
    // Whoever chooses has to know this.
    let could = tr!(
        "Two of them together, or one of them and whoever runs your server, can recover your account, so they could also use it without you. Choose people that you trust."
    );
    let mut parts = vec![
        text("dp-sheet-note", can, TEXT),
        text("dp-trust-could", could, NOTE),
    ];
    let mut people: Vec<_> = app.model.could_be_trusted();
    // Most will choose one of these. The place in this list is what the buttons mean.
    people.sort_by_key(|p| app.model.adult_in(&p.id).is_none());
    if people.is_empty() {
        parts.push(text(
            "dp-trust-none",
            tr!("Add a person to choose them here."),
            TEXT,
        ));
    } else {
        parts.push(choices(
            "dp-trust-people",
            tr!("People"),
            flag("only-people"),
            |page| {
                for (i, person) in people.iter().enumerate() {
                    let family = app.model.adult_in(&person.id);
                    let note = match family {
                        Some(family) => tr!("Adult in “{family}”", family = &*family.name),
                        None if person.is_verified => tr!("Verified").to_owned(),
                        None => String::new(),
                    };
                    let note = &*note;
                    form::row(&format!("dp-trust-{i}"), &person.name, note, page, |page| {
                        let props = [val("label", tr!("Choose")), val("size", "sm")];
                        page.put("button", &format!("dp-trust-{i}"), &props);
                    });
                }
            },
        ));
    }
    Look {
        title: tr!("Choose a Trusted Person").to_owned(),
        parts,
        left: Some(("person", tr!("Add Person…"), "", true)),
        right: vec![cancel()],
    }
}

/// Who else can be in a group, and as what. Organizers are chosen on the page of the group, once someone is in it.
pub fn roles_for(app: &Pages, group: &str) -> Vec<&'static family::Role> {
    let group = app.model.group(group);
    let kind = group.map_or("family", |g| &*g.kind);
    let is_organizer = group.is_none_or(|g| g.is_organizer());
    let all = family::roles(kind).iter().rev();
    let mut all: Vec<_> = all
        .filter(|r| r.name != "organizer")
        // Others can only invite adults.
        .filter(|r| is_organizer || r.name == "adult")
        .collect();
    all.sort_by_key(|r| matches!(r.name, "child" | "administrator"));
    all
}

fn look_of_member(app: &Pages, joining: &Joining) -> Look {
    let kind = app
        .model
        .group(&joining.group)
        .map_or("family", |g| &*g.kind);
    let roles = roles_for(app, &joining.group);
    let is_child = joining.role == "child";
    let mut parts = Vec::new();
    if roles.len() > 1 {
        parts.push(Part::new("segmented", "dp-member-role", |id, page| {
            let options: Vec<_> = roles
                .iter()
                .map(|r| format!("{}={}", r.name, tr_now!(r.label)))
                .collect();
            let props = [
                val("options", options.join("\n")),
                val("value", &*joining.role),
                val("events", "change"),
                val("class", "self-center"),
            ];
            page.put("segmented", id, &props);
        }));
    }
    if let Some(role) = family::role(&joining.role) {
        parts.push(text("dp-sheet-note", tr_now!(role.note), NOTE));
    }
    let people = app.model.could_join(&joining.group);
    if !people.is_empty() {
        parts.push(Part::new("radio-group", "dp-member-who", |id, page| {
            // Names are from others, so only their places are values.
            let mut options = String::new();
            let mut value = "new".to_owned();
            for (i, person) in people.iter().enumerate() {
                options += &format!("{i}={}\n", person.name);
                if person.id == joining.person {
                    value = i.to_string();
                }
            }
            options += "new=";
            options += match is_child {
                true => tr!("A child without an account"),
                false => tr!("Someone else"),
            };
            let props = [
                val("options", options),
                val("value", value),
                val("events", "change"),
            ];
            page.put("radio-group", id, &props);
        }));
    }
    let can_help = !is_child && kind != "team";
    if can_help {
        parts.push(Part::new("view", "dp-member-trust", |id, page| {
            let props = [
                val("class", "w-full shrink-0 flex-col gap-1"),
                flag("only-people"),
            ];
            page.put_with("view", id, &props, |page| {
                let mut props = vec![val("label", tr!("Can help me recover my account"))];
                flag_if(&mut props, "checked", joining.is_trusted);
                page.put("checkbox", "dp-member-trusted", &props);
                let note = tr!("Two trusted people together, or one and whoever runs your server, can recover your account.");
                page.text("dp-member-trust-note", note, NOTE);
            });
        }));
    }
    parts.extend(problem(&joining.error));
    Look {
        title: tr!("Add Member").to_owned(),
        parts,
        left: None,
        right: vec![
            cancel(),
            ("next", tr!("Continue"), "primary", !joining.is_busy),
        ],
    }
}

/// Those who could help with this device. Their places are what the buttons mean.
pub fn helpers(app: &Pages) -> Vec<&Person> {
    app.model
        .people
        .iter()
        .filter(|p| p.state == "accepted")
        .collect()
}

fn look_of_help(app: &Pages, help: &Helping) -> Look {
    let warning = tr!(
        "Tell this code only to someone you know. Nobody from a bank, a store, or a software company calls to ask for this."
    );
    let note = tr!("They go to Settings > General > Help and Management, and choose Help Someone.");
    let mut parts = vec![text("dp-sheet-note", warning, TEXT)];
    if help.code.is_empty() {
        if help.error.is_empty() {
            parts.push(busy("dp-sheet-middle", tr!("Creating a code…"), MIDDLE));
        }
    } else {
        let class = "text-2xl font-semibold text-fg text-center w-full py-3";
        parts.push(text("dp-help-code", &help.code, class));
        parts.push(text("dp-help-how", note, NOTE));
    }
    let people = helpers(app);
    if !people.is_empty() {
        parts.push(choices(
            "dp-helpers",
            tr!("Or ask"),
            flag("only-people"),
            |page| {
                for (i, person) in people.iter().enumerate() {
                    let note = if person.is_verified {
                        tr!("Verified")
                    } else {
                        ""
                    };
                    form::row(
                        &format!("dp-helper-{i}"),
                        &person.name,
                        note,
                        page,
                        |page| {
                            let mut props =
                                vec![val("label", trc!("button", "Ask")), val("size", "sm")];
                            flag_if(&mut props, "disabled", help.is_busy);
                            page.put("button", &format!("dp-helper-{i}"), &props);
                        },
                    );
                }
            },
        ));
    }
    parts.extend(problem(&help.error));
    Look {
        title: tr!("Get Help").to_owned(),
        parts,
        left: None,
        right: vec![cancel()],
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
        text("dp-sheet-note", note, TEXT),
        // Translators: A code that one enters to sign in or connect
        field(name, tr!("Code"), "742163-guitar-orbit", false),
    ];
    parts.extend(problem(error));
    let can = !typed.trim().is_empty() && !is_busy;
    Look {
        title: title.to_owned(),
        parts,
        left: None,
        right: vec![cancel(), ("next", next, "primary", can)],
    }
}

fn look_of_team_code(code: &str) -> Look {
    let note = tr!(
        "On the device, go to Settings > General > Help and Management, and choose Enter Setup Code. Your team’s administrators can then manage it. The code can be used for a week, on one device."
    );
    let class = "text-2xl font-semibold text-fg text-center w-full py-4";
    Look {
        title: tr!("Setup Code").to_owned(),
        parts: vec![
            text("dp-sheet-note", note, TEXT),
            text("dp-team-code", code, class),
        ],
        left: None,
        right: vec![("cancel", tr!("Done"), "primary", true)],
    }
}

/// Who could manage this device: as a grant has it, what they are called, and what they are. Their places are what the buttons mean.
pub fn managers(app: &Pages) -> Vec<(String, String, &'static str)> {
    let model = &app.model;
    let is_new = |to: &String| model.managers.iter().all(|m| m.to != *to);
    let own = model.devices.iter().filter(|d| {
        d.is_own && !d.is_this && !d.is_shared && !d.is_unconfirmed && !d.has_not_rejoined
    });
    let own = own.map(|d| {
        (
            format!("device:{}", d.id),
            d.name.clone(),
            tr!("Your device"),
        )
    });
    let teams = model
        .groups
        .iter()
        .filter(|g| g.is_shared && g.kind == "team" && !g.is_invitation());
    let teams = teams.map(|g| {
        (
            format!("group:{}/administrator", g.id),
            g.name.clone(),
            tr!("Administrators of this team"),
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
                tr!("Verified")
            } else {
                // Translators: The keys of a person haven’t been compared yet
                tr!("Not verified")
            },
        )
    });
    own.chain(teams)
        .chain(people)
        .filter(|(to, ..)| is_new(to))
        .collect()
}

fn look_of_allow(app: &Pages, error: &str, is_busy: bool) -> Look {
    let note = tr!(
        "Whoever you choose can change settings, install apps, and restart this device, also when nobody is here. You see what they did, and can end this at any time."
    );
    let mut parts = vec![text("dp-sheet-note", note, TEXT)];
    let all = managers(app);
    if all.is_empty() {
        parts.push(text(
            "dp-managers-none",
            tr!("Add a person or another device first."),
            NOTE,
        ));
    } else {
        parts.push(choices("dp-managers-new", "", here(), |page| {
            for (i, (_, name, what)) in all.iter().enumerate() {
                form::row(&format!("dp-manager-{i}"), name, what, page, |page| {
                    let mut props = vec![val("label", tr!("Allow")), val("size", "sm")];
                    flag_if(&mut props, "disabled", is_busy);
                    page.put("button", &format!("dp-manager-{i}"), &props);
                });
            }
        }));
    }
    parts.extend(problem(error));
    Look {
        title: tr!("Allow Management").to_owned(),
        parts,
        left: None,
        right: vec![cancel()],
    }
}

/// Devices whose place this one can take, in the order of the buttons
pub fn old_devices(app: &Pages) -> Vec<&Device> {
    let is_old = |d: &&Device| d.is_own && !d.is_this && !d.is_shared && !d.is_unconfirmed;
    app.model.devices.iter().filter(is_old).collect()
}

fn look_of_replace(app: &Pages, error: &str, is_busy: bool) -> Look {
    let note = tr!(
        "This device gets the shared folders and backups of the old one, and may do what that was allowed. The old one is removed. Some things are asked again."
    );
    let mut parts = vec![
        text("dp-sheet-note", note, TEXT),
        choices(
            "dp-old-devices",
            tr!("Which one does this device replace?"),
            flag("only-people"),
            |page| {
                for (i, device) in old_devices(app).iter().enumerate() {
                    let (icon, state) = (words::icon(&device.kind), words::state(device, app.now));
                    form::row_with_icon(
                        &format!("dp-old-{i}"),
                        icon,
                        &device.name,
                        &state,
                        page,
                        |page| {
                            let mut props = vec![val("label", tr!("Replace…")), val("size", "sm")];
                            flag_if(&mut props, "disabled", is_busy);
                            page.put("button", &format!("dp-old-{i}"), &props);
                        },
                    );
                }
            },
        ),
    ];
    parts.extend(problem(error));
    Look {
        title: tr!("Replace a Device").to_owned(),
        parts,
        left: None,
        right: vec![cancel()],
    }
}

fn look_of_lost(app: &Pages, lost: &Lost) -> Look {
    let device = app.model.device(&lost.device);
    let is_online = device.is_some_and(|d| d.state == State::Online);
    let title = device.map_or(tr!("Lost Device").to_owned(), |d| {
        // Translators: The title of a window about a device that someone has lost
        tr!("Lost “{device}”", device = &*d.name)
    });
    let mut parts = vec![field(
        "message",
        tr!("Message on its lock screen"),
        tr!("Phone number or message"),
        false,
    )];
    if !is_online {
        let note = tr!("It isn’t online, and is locked as soon as it is.");
        parts.push(text("dp-sheet-note", note, NOTE));
    }
    parts.extend(problem(&lost.error));
    Look {
        title,
        parts,
        left: Some((
            "lost-remove",
            tr!("Remove from Account…"),
            "ghost",
            !lost.is_busy,
        )),
        // Translators: The verb, such as on a button
        right: vec![cancel(), ("next", tr!("Lock"), "primary", !lost.is_busy)],
    }
}

fn look_of_guest(features: &[&str], is_tomorrow: bool, error: &str, is_busy: bool) -> Look {
    let note = tr!(
        "Whoever has the pass can do this without being asked who they are. They don’t become one of your contacts."
    );
    let can = choices("dp-guest", "", flag("only-people"), |page| {
        for (name, label, _) in FOR_GUESTS {
            form::row(
                &format!("dp-guest-{name}"),
                tr_now!(label),
                "",
                page,
                |page| {
                    form::switch(&format!("dp-guest-{name}"), features.contains(&name), page);
                },
            );
        }
        form::row("dp-guest-until", tr!("Valid until"), "", page, |page| {
            let value = if is_tomorrow { "tomorrow" } else { "today" };
            let options = &options(&[
                ("today", tr!("End of today")),
                ("tomorrow", tr!("End of tomorrow")),
            ]);
            form::select_as_wide("dp-guest-until", options, value, "w-48", page);
        });
    });
    let mut parts = vec![text("dp-sheet-note", note, TEXT), can];
    parts.extend(problem(error));
    let can = !features.is_empty() && !is_busy;
    Look {
        title: tr!("Guest Pass").to_owned(),
        parts,
        left: None,
        right: vec![cancel(), ("next", tr!("Create"), "primary", can)],
    }
}

/// What a pass is for, such as “Play and Print”
pub fn for_what(invite: &Invite) -> String {
    names_of(&invite.features)
}

pub fn names_of(features: &[String]) -> String {
    let is_for = |f: &&(&str, &str, &str)| features.iter().any(|name| name == f.0);
    let all = FOR_GUESTS.iter().filter(is_for);
    byo_kit::formats::list(&all.map(|f| tr_now!(f.2)).collect::<Vec<_>>())
}

fn look_of_pass(app: &Pages, invite: &str) -> Look {
    let invite = app.model.invite(invite).filter(|i| i.is_for_guest);
    let note = tr!(
        "The guest opens Devices, chooses Add Device…, and scans this code, or enters it as text. Everyone who has it can use it."
    );
    let mut parts = vec![text("dp-sheet-note", note, TEXT)];
    parts.extend(code(app, invite));
    if let Some(until) = invite.and_then(|i| i.until) {
        let class = "text-sm text-fg-muted text-center w-full";
        let until = tr!("Valid until {time}", time = words::at(until));
        parts.push(text("dp-pass-until", &until, class));
    }
    Look {
        title: tr!("Guest Pass").to_owned(),
        parts,
        left: None,
        right: vec![
            (
                "copy",
                tr!("Copy as Text"),
                "",
                invite.is_some_and(|i| !i.text.is_empty()),
            ),
            ("cancel", tr!("Done"), "primary", true),
        ],
    }
}

fn look_of_outcomes(task: &Task, all: &[Outcome]) -> Look {
    let parts = all.iter().enumerate().map(|(i, outcome)| {
        Part::new("view", format!("dp-outcome-{i}"), |id, page| {
            page.view(id, "w-full shrink-0 flex-col gap-1", |page| {
                page.text(
                    &format!("{id}-name"),
                    &outcome.name,
                    "text-sm font-semibold text-fg",
                );
                let id = format!("{id}-text");
                let (content, class) = match &outcome.result {
                    None => return page.busy(&id, tr!("Waiting for an answer…"), NOTE),
                    Some(Err(why)) => (&**why, "text-sm text-danger w-full"),
                    Some(Ok(said)) if said.is_empty() => {
                        (trc!("state", "Done"), "text-sm text-fg-muted w-full")
                    }
                    Some(Ok(said)) => (&**said, "text-xs font-mono text-fg w-full"),
                };
                // It can have several lines, unlike a name.
                let props = [val("content", content), val("class", class)];
                page.put("text", &id, &props);
            });
        })
    });
    Look {
        title: tr_now!(task.title).to_owned(),
        parts: parts.collect(),
        left: None,
        right: vec![("cancel", tr!("Close"), "primary", true)],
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

/// What another own device can use here without a question, if someone says so while adding it: the feature, and how it
/// is called. The page of the device has switches for the same.
pub const MAY: [(&str, &str); 3] = [
    ("shell", tr_later!("Use files, apps and the terminal")),
    ("screen", tr_later!("See this screen")),
    ("control", tr_later!("Control this device")),
];

/// Nothing is checked at first. `name` is what the other device is called, if that is known.
fn without_asking(name: Option<&str>, allow: &[&'static str]) -> Part {
    let title = match name {
        Some(device) => tr!("Without asking, “{device}” can:", device),
        None => tr!("Without asking, the other device can:").to_owned(),
    };
    let allow = allow.to_vec();
    Part::new("view", "dp-may", move |id, page| {
        // No other program may allow anything here.
        let props = [
            val("class", "w-full shrink-0 flex-col gap-2"),
            flag("only-people"),
        ];
        page.put_with("view", id, &props, |page| {
            page.text("dp-may-title", &title, TEXT);
            for (feature, label) in MAY {
                let mut props = vec![val("label", tr_now!(label))];
                flag_if(&mut props, "checked", allow.contains(&feature));
                page.put("checkbox", &format!("dp-may-{feature}"), &props);
            }
            page.text(
                "dp-may-later",
                tr!("You can change this later in Settings."),
                NOTE,
            );
        });
    })
}

/// Where to go on the other device, so that it has the same sheet
fn hint(pair: &Pair) -> &'static str {
    match (&pair.child, pair.is_for_person, pair.is_entering) {
        (Some(_), _, false) => {
            tr!(
                "On your child’s device, open Settings, and choose Set Up Account and Set Up for a Child…. Then enter this code."
            )
        }
        (Some(_), ..) => {
            tr!(
                "On your own device, add a child in Settings > Family. Then enter the code that you get."
            )
        }
        (None, true, false) => {
            tr!(
                "The other person chooses Add Person… and Enter Code… in Settings > People and Groups."
            )
        }
        (None, true, true) => tr!("Enter the code or the address of the other person."),
        (None, false, false) => {
            tr!(
                "On the other device, open Settings, and choose Set Up Account, Sign In…, and Another Device. Never give this code to someone else."
            )
        }
        (None, false, true) => {
            tr!(
                "On a device with your account, choose Add Device… in Settings > Account. Then enter the code that it shows."
            )
        }
    }
}

/// How both get to each other, if that isn't possible from everywhere
fn reach(app: &Pages, pair: &Pair) -> Option<&'static str> {
    let own = app.model.account.as_ref().filter(|_| app.model.is_ready());
    let host = match own {
        Some(account) => &*account.server,
        None => &*pair.server,
    };
    match host {
        _ if pair.child.is_some() => Some(tr!("Both devices have to be in the same network.")),
        "" => Some(tr!("Both devices have to be in the same network.")),
        _ if pair.is_for_person => Some(tr!(
            "With different providers, both devices have to be in the same network."
        )),
        _ => None,
    }
}

fn look_of_pair(app: &Pages, pair: &Pair) -> Look {
    let invite = pair.invite.as_ref().and_then(|id| app.model.invite(id));
    let title = match pair.is_for_person {
        _ if pair.is_check => tr!("Compare Numbers"),
        _ if pair.is_pass => tr!("Guest Pass"),
        _ if pair.child.is_some() => tr!("Set Up a Child’s Device"),
        true => tr!("Add Person"),
        false if app.model.is_ready() => tr!("Add Device"),
        false => tr!("Sign In"),
    };
    let look = |parts, right| Look {
        title: title.to_owned(),
        parts,
        left: None,
        right,
    };
    let state = invite.map_or("", |i| &*i.state);
    match (invite, state) {
        _ if !pair.is_met() => {}
        // Nobody is asked about these, so there is nothing to agree to.
        (Some(invite), "name" | "compare" | "asks") if invite.is_for_guest => {}
        (Some(_), "name") if pair.is_found => return your_name(pair),
        (Some(_), "name") => {
            let parts = vec![middle(tr!("Enter your name on the other device."))];
            return look(parts, vec![cancel()]);
        }
        // Only the answer to that counts.
        (Some(invite), "compare" | "asks") if invite.is_asked && !invite.is_confirmed => {
            let parts = vec![middle(tr!(
                "Answer the question that this device shows in another window."
            ))];
            return look(parts, vec![cancel()]);
        }
        (Some(invite), "compare" | "asks") => return asks(title, invite, pair),
        (Some(invite), "failed") => return failed(title, &why(&invite.error, pair), pair),
        // It is gone, as it has expired or was canceled elsewhere.
        (None, _) => return failed(title, &why("expired", pair), pair),
        _ => {}
    }
    if pair.is_link {
        return use_pass(pair);
    }
    if pair.is_check {
        let parts = vec![busy(
            "dp-sheet-middle",
            tr!("Waiting for the other device…"),
            MIDDLE,
        )];
        return look(parts, vec![cancel()]);
    }
    if pair.is_scanning {
        return scan(title, pair);
    }
    let mut parts = vec![text("dp-sheet-note", hint(pair), TEXT)];
    parts.extend(reach(app, pair).map(|note| text("dp-pair-reach", note, NOTE)));
    let is_waiting = pair.is_joining;
    if pair.has_code() && !is_waiting {
        parts.extend(code(app, invite));
    }
    let has_field = pair.has_field();
    if has_field {
        let label = match pair.is_for_person {
            true => tr!("Their code or address"),
            false => tr!("Code from the other device"),
        };
        parts.push(field("code", label, "742163-guitar-orbit", false));
        if app.has_camera.load(Ordering::Relaxed) {
            parts.push(scan_button(is_waiting));
        }
    }
    if is_waiting {
        let what = match invite.is_some_and(|i| i.is_searching) {
            true => {
                tr!("Looking for the other device… Both have to be on, and in the same network.")
            }
            false => tr!("Connecting…"),
        };
        parts.push(busy("dp-pair-busy", what, NOTE));
    }
    parts.extend(problem(&pair.error));
    // Nothing is said about devices nearby if there are none, as the code works without that.
    if !app.model.nearby.is_empty() {
        parts.push(nearby(app, is_waiting));
    }
    let can = !pair.typed.trim().is_empty() && !is_waiting;
    let mut right = vec![cancel()];
    right.extend(has_field.then_some(("next", tr!("Continue"), "primary", can)));
    let left = match invite {
        Some(invite) if !invite.text.is_empty() && !is_waiting => {
            Some(("copy", tr!("Copy as Text"), "", true))
        }
        _ if !pair.can_turn() => None,
        _ if pair.is_entering => Some(("show", tr!("Show a Code Instead"), "ghost", true)),
        _ => Some(("enter", tr!("Enter Code…"), "", true)),
    };
    Look {
        left,
        ..look(parts, right)
    }
}

/// What a picture of the code has in it
pub fn text_of(invite: &Invite) -> &str {
    if invite.text.is_empty() {
        &invite.code
    } else {
        &invite.text
    }
}

fn scan_button(is_disabled: bool) -> Part {
    Part::new("button", "dp-sheet-scan", |id, page| {
        let mut props = vec![
            val("label", tr!("Scan Code…")),
            val("size", "sm"),
            val("class", "self-start"),
        ];
        flag_if(&mut props, "disabled", is_disabled);
        page.put("button", id, &props);
    })
}

/// What the camera sees
fn scanner() -> Part {
    Part::new("code-scanner", "dp-scan", |id, page| {
        let props = [val("kinds", "qr"), val("class", "w-full h-64 shrink-0")];
        page.put("code-scanner", id, &props);
    })
}

fn scan(title: &str, pair: &Pair) -> Look {
    let mut parts = vec![
        text(
            "dp-sheet-note",
            tr!("Hold the code of the other device in front of the camera."),
            TEXT,
        ),
        scanner(),
    ];
    parts.extend(problem(&pair.error));
    Look {
        title: title.to_owned(),
        parts,
        left: Some(("type", tr!("Enter Code…"), "", true)),
        right: vec![cancel()],
    }
}

/// Only the name that the other device says it has
pub fn name_of(invite: &Invite) -> &str {
    match &*invite.name {
        "" if invite.is_for_person => tr!("Unnamed Person"),
        "" => tr!("Unnamed Device"),
        name => name,
    }
}

/// What is in the middle of a sheet
const MIDDLE: &str = "text-sm text-fg text-center w-full py-3";

fn middle(content: &str) -> Part {
    text("dp-sheet-middle", content, MIDDLE)
}

/// What takes a moment
fn busy(id: &'static str, content: &'static str, class: &'static str) -> Part {
    Part::note(id, content, class, true)
}

fn failed(title: &str, why: &str, pair: &Pair) -> Look {
    let mut right = vec![cancel()];
    if !pair.is_check {
        right.push(("again", tr!("Try Again"), "primary", true));
    }
    Look {
        title: title.to_owned(),
        parts: vec![middle(why)],
        left: None,
        right,
    }
}

/// The code of this device, large. The picture is there if there is a long one, too.
fn code(app: &Pages, invite: Option<&Invite>) -> Vec<Part> {
    let Some(invite) = invite.filter(|i| !i.text.is_empty() || !i.code.is_empty()) else {
        return vec![busy("dp-sheet-middle", tr!("Creating a code…"), MIDDLE)];
    };
    let mut all = Vec::new();
    if let Some(qr) = app.qr.as_ref().filter(|qr| qr.text == text_of(invite)) {
        let picture = qr.image.prop("background-image");
        let side = qr.width;
        all.push(Part::new("view", "dp-pair-qr", move |id, page| {
            page.view(id, "w-full shrink-0 flex-row justify-center", |page| {
                let class = format!("w-[{side}px] h-[{side}px] shrink-0 bg-white");
                let props = [val("class", class), val("label", tr!("QR code")), picture];
                page.put("view", "dp-pair-picture", &props);
            });
        }));
    }
    if !invite.code.is_empty() {
        let class = "text-2xl font-semibold text-fg text-center w-full py-3";
        all.push(text("dp-pair-code", &invite.code, class));
    } else if !invite.is_for_guest {
        let note = tr!("Scan this code there, or copy it as text.");
        all.push(text(
            "dp-pair-long",
            note,
            "text-sm text-fg-muted text-center w-full",
        ));
    }
    all
}

fn nearby(app: &Pages, is_waiting: bool) -> Part {
    Part::new("form-group", "dp-pair-nearby", |id, page| {
        form::card(id, tr!("Nearby devices"), page, |page| {
            for (i, (_, name, kind)) in app.model.nearby.iter().enumerate() {
                let row = format!("dp-near-{i}");
                let (icon, note) = (words::icon(kind), words::kind(kind));
                form::row_with_icon(&row, icon, name, note, page, |page| {
                    let mut props = vec![val("label", tr!("Connect")), val("size", "sm")];
                    flag_if(&mut props, "disabled", is_waiting);
                    page.put("button", &row, &props);
                });
            }
        });
    })
}

/// Someone has agreed here, but not there yet. What has to be done on the other side now
fn there(invite: &Invite, pair: &Pair) -> String {
    match pair.child {
        Some(_) if pair.is_new => tr!("An adult has to confirm this on their device.").to_owned(),
        Some(_) => tr!("Confirm on the child’s device.").to_owned(),
        None if invite.is_for_person => {
            tr!("“{name}” has to confirm this, too.", name = name_of(invite))
        }
        None => tr!("Confirm on the other device.").to_owned(),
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
        tr!("Unnamed Person")
    } else {
        &invite.name
    }
}

/// On the device that gets into the account of the other one
fn joining(invite: &Invite, pair: &Pair) -> Agreement {
    let name = owner(invite);
    if pair.child.is_some() {
        return Agreement {
            question: tr!("Set up this device for a child?").to_owned(),
            notes: vec![tr!(
                "“{name}” and the other adults in the family decide who the child gets to know. The child sees all of that.",
                name
            )],
            no: tr!("Cancel"),
            yes: tr!("Set Up"),
        };
    }
    Agreement {
        question: tr!("Add this device to “{name}”?", name),
        notes: vec![
            tr!("Only continue if that is you. Your other devices can then use its clipboard and send files to it.")
                .to_owned(),
        ],
        no: tr!("Cancel"),
        // Translators: The button to become a member of a group
        yes: tr!("Join"),
    }
}

/// Someone has opened a guest pass, which doesn't do anything by itself.
fn use_pass(pair: &Pair) -> Look {
    let is_busy = pair.is_joining;
    let note = tr!(
        "This device can then do what the pass allows on the other one, until it ends. The other device sees the name of this one."
    );
    let mut parts = vec![text("dp-sheet-note", note, TEXT)];
    if is_busy {
        parts.push(busy("dp-pair-busy", tr!("Connecting…"), NOTE));
    }
    parts.extend(problem(&pair.error));
    Look {
        title: tr!("Use this guest pass?").to_owned(),
        parts,
        left: None,
        right: vec![cancel(), ("yes", tr!("Use Pass"), "primary", !is_busy)],
    }
}

/// Why it has ended. Codes of this device aren't created on the other one.
pub fn why(error: &str, pair: &Pair) -> String {
    let is_shown = !pair.is_joining;
    match error {
        "expired" if pair.is_pass => tr!("This guest pass has ended. Ask for a new one."),
        "used" if pair.is_pass => {
            tr!("Too many devices have used this guest pass. Ask for a new one.")
        }
        "wrong" if pair.is_pass => {
            tr!("This guest pass can’t be used any more. Ask for a new one.")
        }
        "expired" if is_shown => tr!("This took too long. Try again."),
        "used" if is_shown => tr!("This code was used already."),
        "void" if is_shown => {
            tr!("The code was entered incorrectly too many times. This is a new one.")
        }
        error => return words::error(error),
    }
    .to_owned()
}

/// Two new devices have found each other.
fn your_name(pair: &Pair) -> Look {
    let note = tr!("People you connect with see this name.");
    let mut parts = vec![
        text("dp-sheet-note", note, TEXT),
        own_name(&pair.first_name),
    ];
    if pair.is_busy {
        parts.push(busy("dp-pair-busy", tr!("Connecting…"), NOTE));
    }
    parts.extend(problem(&pair.error));
    let can = !pair.name.trim().is_empty() && !pair.is_busy;
    Look {
        title: tr!("Your Name").to_owned(),
        parts,
        left: None,
        right: vec![cancel(), ("next", tr!("Continue"), "primary", can)],
    }
}

/// Both devices were used before, but a device can only be in one account.
fn moving(invite: &Invite) -> Agreement {
    let question = match &*invite.account {
        "" => tr!("Move this device to the other account?").to_owned(),
        name => tr!("Move this device to {name}’s account?", name),
    };
    let notes = [
        tr!(
            "Only continue if the other device is yours, too. For someone else’s, choose “Add Person” instead."
        ),
        tr!(
            "The people, groups, and shared folders that you have here come along. The account that this device has now ends if no other device uses it."
        ),
    ];
    Agreement {
        question,
        notes: notes.map(str::to_owned).to_vec(),
        no: tr!("Don’t Move"),
        // Translators: The verb, such as on a button
        yes: tr!("Move"),
    }
}

/// The last step: what the other one gets, or this one. Both sides are asked, and nothing happens before both have agreed.
/// Devices that have found each other nearby have numbers to compare, which come first. A code proves who has read it.
fn asks(title: &str, invite: &Invite, pair: &Pair) -> Look {
    let digits = words::digits(&invite.digits);
    let has_digits = invite.state == "compare";
    let is_waiting = pair.is_busy || invite.is_confirmed;
    let large = || text("dp-pair-digits", &digits, byo_kit::alert::NUMBER);
    if is_waiting {
        let mut parts = Vec::new();
        // The numbers stay, as someone may still have to compare them there.
        parts.extend(has_digits.then(large));
        parts.push(middle(&there(invite, pair)));
        return Look {
            title: title.to_owned(),
            parts,
            left: None,
            right: vec![cancel()],
        };
    }
    let is_child = pair.child.is_some();
    let mut agreement = match () {
        () if pair.is_check => Agreement {
            question: title.to_owned(),
            notes: Vec::new(),
            no: "",
            yes: "",
        },
        () if pair.is_new && !invite.is_for_person => joining(invite, pair),
        () if invite.is_move => moving(invite),
        () => adding(invite, pair),
    };
    let mut parts = Vec::new();
    if has_digits {
        let same = match invite.is_for_person || pair.is_check {
            true => tr!(
                "Does “{name}” see the same numbers? Ask in person or in a call, not in a message.",
                name = name_of(invite)
            ),
            false => tr!("Do both devices show these numbers?").to_owned(),
        };
        parts.extend([text("dp-pair-same", &same, TEXT), large()]);
        agreement.no = tr!("Numbers Don’t Match");
        // Translators: A sentence on a button: both devices show the same numbers
        agreement.yes = tr!("Numbers Match");
    }
    let notes = agreement.notes.iter().enumerate();
    parts.extend(notes.map(|(i, note)| text(&format!("dp-ask-note-{i}"), note, NOTE)));
    let has_choice = pair.has_choice(invite);
    if has_choice {
        // On the new device, only the name of the account is known.
        let name = (!pair.is_new && !invite.is_move).then(|| name_of(invite));
        parts.push(without_asking(name, &pair.allow));
    }
    // Adults decide that. The device of the child only hears of it.
    if is_child && !pair.is_new {
        parts.push(choices(
            "dp-child-managed",
            "",
            flag("only-people"),
            |page| {
                let note =
                    tr!("They can install apps and updates, and restart it. The child sees this.");
                let title = tr!("Let adults manage this device");
                form::row("dp-child-manage", title, note, page, |page| {
                    form::switch("dp-child-manage", pair.is_managed, page);
                });
            },
        ));
    }
    parts.extend(problem(&pair.error));
    Look {
        title: agreement.question,
        parts,
        left: None,
        right: vec![
            ("no", agreement.no, "", true),
            (
                "yes",
                agreement.yes,
                "primary",
                !has_digits || !digits.is_empty(),
            ),
        ],
    }
}

/// On the device that lets another one or a person in
fn adding(invite: &Invite, pair: &Pair) -> Agreement {
    let name = name_of(invite);
    let child = pair.child.as_ref().map(|(_, child)| &**child);
    let (question, note, no, yes) = match invite.is_for_person {
        _ if child.is_some() => (
            match child.unwrap_or_default() {
                "" => tr!("Set up “{name}” for a child?", name),
                child => tr!("Set up “{name}” for “{child}”?", name, child),
            },
            tr!(
                "The child gets an account of their own, and sees what adults decide. Someone who can reinstall the device can get around these rules."
            ),
            tr!("Don’t Set Up"),
            tr!("Set Up"),
        ),
        true => (
            tr!("Connect with “{name}”?", name),
            tr!(
                "They can see when you’re online, write to you, and ask to send you files. Everything else is asked first, or isn’t allowed."
            ),
            tr!("Don’t Connect"),
            tr!("Connect"),
        ),
        false => (
            tr!("Add “{name}” to your devices?", name),
            tr!("Only add a device that is yours, and in front of you."),
            tr!("Don’t Add"),
            tr!("Add Device"),
        ),
    };
    Agreement {
        question,
        notes: vec![note.to_owned()],
        no,
        yes,
    }
}

/// An own device that got in without another one, and is confirmed here
fn look_of_confirm(
    app: &Pages,
    device: &str,
    allow: &[&'static str],
    error: &str,
    is_busy: bool,
) -> Look {
    let name = app.model.device(device).map_or("", |d| &*d.name);
    let note = tr!(
        "Only confirm it if you have added it yourself. It then gets your messages, clipboard and shared settings from this device."
    );
    let mut parts = vec![
        text("dp-sheet-note", note, NOTE),
        without_asking(Some(name), allow),
    ];
    parts.extend(problem(error));
    Look {
        title: tr!("Confirm “{name}”?", name),
        parts,
        left: None,
        right: vec![cancel(), ("next", tr!("Confirm"), "primary", !is_busy)],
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
