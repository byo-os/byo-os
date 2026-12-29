//! The window for connected devices: which there are, whose, what they may do here, and how new ones are connected.
//!
//! `byo-devices` does all of it, see `services/devices/CONNECTED.md`. This only shows its objects, and asks it for things.
//! What a program for something else does with a device is in the table in `actions.rs`.

mod actions;
mod draw;
mod family;
mod features;
mod model;
mod paper;
mod qr;
mod sheets;
mod tasks;
#[cfg(test)]
mod tests;
mod words;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, SystemTime};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_folders_page::SharedFolders;
use byo_kit::alert::{Alert, Answer};
use byo_kit::copied::Copied;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use features::{Allow, Grants};
use model::Model;
use paper::Kit;
use sheets::{Found, Handed, Lost, Naming, Pair, Secret, Sheet, Way};
use tasks::{Outcome, Task};

const APP: &str = "org.byo.Devices";
const LINK: &str = "devices:link";
/// How long “Visible to everyone” is
const VISIBLE: i64 = 600;
/// Pictures of contacts, in pixels
const PHOTO: u32 = 128;
/// Longer codes and addresses are nothing that we know.
const LONGEST: usize = 4096;
/// How many seconds there are at least between two invites for others nearby
const AGAIN: i64 = 3;

/// What is chosen at the left
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Place {
    #[default]
    This,
    /// Those that are shared, and links for others. The page is that of `byo-folders`.
    Folders,
    /// How to get back in to the account if devices are lost
    BackIn,
    Device(String),
    Group(String),
    Person(String),
    /// Pairing that someone else has begun
    Invite(String),
    /// The server that helps devices to find each other
    Server,
    /// The passphrase for one's own devices
    Remote,
    /// Who may manage this device, and what they did
    Management,
    /// What a child wants
    Question(String),
    /// What a family is, while there is none
    NoFamily,
    /// What adults decide, for the child itself
    Rules,
}

/// What was asked for
enum Asked {
    Created,
    /// The recovery kit, to be printed, or else saved
    Kit {
        is_printed: bool,
    },
    /// The numbers for a trusted person
    Digits,
    /// The password was right, or the code that came after it.
    SignedIn,
    /// Something that a sheet waits for
    Finished,
    /// A new shared group
    Grouped,
    /// Help for this person
    Helped(String),
    /// A code, or whether that of another device is right, for the pairing with this number
    Invited(u64),
    Confirmed(u64),
    /// The name for the first account, while pairing with this number
    Named(u64),
    /// The numbers were compared on a new device after signing in.
    Approved,
    /// A code to hand out. It is for help, or else for a team.
    Handed {
        is_help: bool,
    },
    /// A pass for guests
    Passed,
    /// Something for a lost device
    Lost,
    /// What this device says to a task
    Managed(String),
    Log,
    Grants(String),
    Granted(String),
    Server,
    Contacts(String),
    Photo(String),
    /// Something of which one only hears if it fails
    Other(&'static str),
}

/// What an `alert` is about
#[derive(Debug, Clone, PartialEq)]
enum Question {
    RenameDevice(String),
    RemoveDevice(String),
    RemovePerson(String),
    Block(String),
    NewGroup,
    RenameGroup(String),
    RemoveGroup(String),
    /// To allow someone something that should be thought about: who, and the feature
    Allow(String, &'static str),
    /// To give someone a role that they have to agree to: the group, the person and the role
    Role(String, String, &'static str),
    /// To remove someone from a shared group, and to leave one
    Expel(String, String),
    Leave(String),
    /// Not to use a server any more
    NoServer,
    ForgetPassword,
    ForgetPassphrase,
    /// Not to be managed by them any more
    Forbid(String),
    /// A task for these devices, and an app for them
    Run(&'static Task, Vec<String>),
    Install(Vec<String>),
    /// The old device whose place this one takes
    Replace(String),
    /// A lost device, and what should be done with it
    Lose(String, &'static str),
    /// Someone was refused: which refusal, the device and the feature
    Refused(String, String, &'static str),
    RefuseChange(String),
    DeleteAccount,
    /// Backups can't be opened without the passphrase then.
    LockBackups,
    /// Somebody else wants to get in to this account.
    RefuseRecovery,
    Note,
}

/// The picture of the code that is shown
struct Qr {
    text: String,
    image: Image,
    width: usize,
}

struct App {
    out: SharedOut,
    /// Seconds since 1970
    now: i64,
    is_open: bool,
    is_full: bool,
    width: f64,
    /// The sidebar is shown, if there isn't space for both.
    is_choosing: bool,
    tree: ObjectTree,
    model: Model,
    place: Place,
    grants: Option<Grants>,
    /// What is different for children in a shared group
    child_grants: Option<Grants>,
    /// They are what is shown.
    is_for_children: bool,
    /// They were asked for, but the answer was nothing that makes sense.
    has_no_grants: bool,
    /// What administrators did here, once that is known, or why it isn't
    log: Option<Result<Vec<tasks::Entry>, String>>,
    /// Devices in the list of those that one manages, for a task on all of them
    selected: Vec<String>,
    /// For how many hours a new choice counts, or 0 for always
    hours: i64,
    sheet: Option<Sheet>,
    /// Counts sheets and pairings, see [`Pair::turn`]
    turn: u64,
    /// The devices and people from before the pairing, to find the new one
    before: Vec<String>,
    qr: Option<Qr>,
    question: Option<Question>,
    /// The device that files are chosen for
    sending: Option<String>,
    /// What is just being saved or printed, and the type and ID of the dialog for that
    paper: Option<(Kit, [&'static str; 2])>,
    /// Where the page to print is
    folder: PathBuf,
    copied: Copied,
    opener: Option<String>,
    /// The service with contacts
    contacts: Option<String>,
    /// By the ID of the contact. Those without one aren't asked for again.
    photos: HashMap<String, Option<Image>>,
    /// With what [`Self::turn`] was then
    asked: HashMap<u64, (Asked, u64)>,
    next: u64,
    drawn: draw::Drawn,
    folders: SharedFolders,
}

fn index_of(id: &str, start: &str) -> Option<usize> {
    id.strip_prefix(start)?.parse().ok()
}

/// People can't do anything with such a word, but whoever looks for the reason can.
fn log_unknown(error: &str) {
    if words::reason(error).is_none() {
        eprintln!("unknown error: {:?}", model::clean(error));
    }
}

fn error_of(props: &[Prop]) -> Option<String> {
    let error = get(props, "error")?;
    let message = get(props, "message").map(|m| byo_kit::out::clean(m, 300).replace('\n', " "));
    if message.is_none() {
        log_unknown(error);
    }
    Some(message.unwrap_or_else(|| words::error(error)))
}

impl App {
    fn new(out: SharedOut, folder: PathBuf) -> Self {
        out.batch(|em| {
            em.observe_many(&model::TYPES)?;
            em.observe_many(&["folders", "shared-folder", "web-link"])?;
            em.observe("opener")?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        Self {
            folders: SharedFolders::new(out.clone(), "w"),
            out,
            now: 0,
            is_open: false,
            is_full: false,
            width: 0.0,
            is_choosing: false,
            tree: ObjectTree::new(),
            model: Model::default(),
            place: Place::This,
            grants: None,
            child_grants: None,
            is_for_children: false,
            has_no_grants: false,
            log: None,
            selected: Vec::new(),
            hours: 0,
            sheet: None,
            turn: 0,
            before: Vec::new(),
            qr: None,
            question: None,
            sending: None,
            paper: None,
            folder,
            copied: Copied::default(),
            opener: None,
            contacts: None,
            photos: HashMap::new(),
            asked: HashMap::new(),
            next: 0,
            drawn: draw::Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.draw();
    }

    fn close(&mut self) {
        self.sending = None;
        self.end_question();
        self.end_paper();
        self.close_sheet();
        self.is_open = false;
        self.drawn = draw::Drawn::default();
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let old = self.make_qr();
        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut self.drawn);
        drawn.update(self, &mut page);
        self.drawn = drawn;
        page.send(&self.out);
        // It was shown until now.
        if let Some(old) = old {
            self.out.lock().forget(old.image);
        }
    }

    /// Have the picture that is needed now. Returns the one that isn't any more.
    fn make_qr(&mut self) -> Option<Qr> {
        let wanted = match &self.sheet {
            Some(Sheet::Pair(pair)) if pair.way == Way::Show && !pair.is_short => {
                let invite = pair.invite.as_ref().and_then(|id| self.model.invite(id));
                invite.map(|i| i.text.clone()).filter(|t| !t.is_empty())
            }
            Some(Sheet::Pass { invite }) => {
                let invite = self.model.invite(invite).filter(|i| i.is_for_guest);
                invite.map(|i| i.text.clone()).filter(|t| !t.is_empty())
            }
            _ => None,
        };
        if self.qr.as_ref().map(|q| &q.text) == wanted.as_ref() {
            return None;
        }
        let new = wanted.and_then(|text| {
            let code = qr::draw(&text)?;
            let image = self.out.lock().upload(&code.picture);
            Some(Qr {
                text,
                image,
                width: code.width,
            })
        });
        std::mem::replace(&mut self.qr, new)
    }

    /// Time goes on. Only what says how much of it is left has to be drawn again.
    fn tick(&mut self, now: i64) {
        self.now = now;
        if self.is_open {
            self.draw();
            self.keep_window();
        }
    }

    /// How long nothing changes by itself
    fn wait(&self) -> Duration {
        let is_counting = matches!(&self.sheet, Some(Sheet::Pair(_) | Sheet::Handed(_)));
        Duration::from_secs(if is_counting { 1 } else { 20 })
    }

    // -- What there is ------------------------------------------------------------------

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// Who the grants on this page are for, as `devices.toml` writes it
    fn subject(&self) -> Option<String> {
        match &self.place {
            Place::This
            | Place::Folders
            | Place::BackIn
            | Place::Server
            | Place::Remote
            | Place::Management
            | Place::NoFamily
            | Place::Rules
            | Place::Invite(_)
            | Place::Question(_) => None,
            // Nobody is in it before they have accepted.
            Place::Group(id)
                if self
                    .model
                    .group(id)
                    .is_some_and(model::Group::is_invitation) =>
            {
                None
            }
            // Nothing is allowed for it before.
            Place::Device(id)
                if self
                    .model
                    .device(id)
                    .is_some_and(|d| d.is_unconfirmed || d.is_guest) =>
            {
                None
            }
            Place::Device(id) => Some(format!("device:{id}")),
            Place::Group(id) => Some(format!("group:{id}")),
            Place::Person(id) => {
                let is_known = self.model.person(id).is_some_and(|p| p.state == "accepted");
                is_known.then(|| format!("person:{id}"))
            }
        }
    }

    /// The same for the children of the group that is shown, if it can have any
    fn children(&self) -> Option<String> {
        let Place::Group(id) = &self.place else {
            return None;
        };
        let group = self.model.group(id)?;
        let is_one = group.is_shared && !group.is_invitation() && group.kind != "team";
        is_one.then(|| format!("group:{id}/child"))
    }

    /// Whose grants the menus change now
    fn changed(&self) -> Option<String> {
        match self.is_for_children {
            true => self.children(),
            false => self.subject(),
        }
    }

    /// Whether what was chosen at the left is still there
    fn is_there(&self, place: &Place) -> bool {
        match place {
            Place::This
            | Place::Folders
            | Place::BackIn
            | Place::Server
            | Place::Remote
            | Place::Management => true,
            // It is gone as soon as there is one.
            Place::NoFamily => !self.model.has_family(),
            Place::Rules => self.model.is_child(),
            Place::Question(id) => self.model.question(id).is_some(),
            Place::Device(id) => self.model.device(id).is_some_and(|d| !d.is_this),
            Place::Group(id) => id == model::OWN || self.model.group(id).is_some(),
            Place::Person(id) => self.model.person(id).is_some(),
            Place::Invite(id) => self.model.invite(id).is_some_and(|i| !i.is_for_guest),
        }
    }

    fn learn(&mut self) {
        let groups = |app: &Self| match &app.place {
            Place::Person(id) => app.model.person(id).map(|p| {
                let shared = app
                    .model
                    .roles_of(id)
                    .map(|(g, m)| format!("{}/{}", g.id, m.role));
                let all: Vec<String> = p.groups.iter().cloned().chain(shared).collect();
                (all, p.state.clone())
            }),
            // An invitation that was accepted
            Place::Group(id) => app.model.group(id).map(|g| (Vec::new(), g.state.clone())),
            // Someone new can have done something.
            Place::Management => {
                let managers = app.model.managers.iter().map(|m| m.to.clone());
                Some((managers.collect(), String::new()))
            }
            // One that was confirmed
            Place::Device(id) => {
                let device = app.model.device(id)?;
                Some((Vec::new(), device.is_unconfirmed.to_string()))
            }
            _ => None,
        };
        let old = groups(self);
        let had_service = self.model.account.is_some();
        self.model = Model::read(&self.tree);
        if had_service && self.model.account.is_none() {
            self.lose_service();
        }
        let mut is_next = false;
        if let Some(Sheet::Pair(pair)) = &mut self.sheet {
            let invite = pair.invite.as_ref().and_then(|id| self.model.invite(id));
            if let Some(invite) = invite.filter(|i| pair.see(i)) {
                // It is about something else now.
                pair.is_busy = false;
                if pair.is_met() {
                    pair.error.clear();
                }
                is_next = pair.is_met() && !pair.is_looking();
                log_unknown(&invite.error);
            }
        }
        self.look_at_approval();
        // It has worked, which nobody else says if it takes days.
        let is_back = matches!(
            &self.sheet,
            Some(
                Sheet::Digits { .. }
                    | Sheet::BackIn
                    | Sheet::Kit { .. }
                    | Sheet::SignIn { .. }
                    | Sheet::Approve { .. }
                    | Sheet::Code { .. }
                    | Sheet::Wait { .. }
            )
        );
        if is_back && self.model.is_ready() {
            self.close_sheet();
        }
        let contacts = self.tree.objects_of_type("contacts").pop();
        self.contacts = contacts.map(|c| c.id.clone());
        if !self.is_there(&self.place) {
            self.go(Place::This);
        } else if groups(self) != old {
            // Other groups mean other defaults.
            self.load_grants();
        }
        self.want_photos();
        self.draw();
        if is_next {
            self.focus_step();
        }
        self.keep_window();
    }

    /// Nothing that a sheet is about goes on without the service, and it has nothing any more that could be canceled.
    fn lose_service(&mut self) {
        match &mut self.sheet {
            Some(Sheet::Pair(pair)) => pair.invite = None,
            Some(Sheet::Approve { invite, .. }) => *invite = None,
            _ => {}
        }
        self.close_sheet();
    }

    /// Others nearby only find this device while it has an invite. That ends after some minutes, and if someone has tried it in vain.
    fn keep_window(&mut self) {
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        let invite = pair.invite.as_ref().and_then(|id| self.model.invite(id));
        let is_over = match pair.is_window {
            true => {
                pair.is_looking()
                    && !pair.seen.is_empty()
                    && invite.is_none_or(|i| i.state == "failed")
            }
            // Choosing a device has ended it, and that has failed.
            false => {
                let is_idle = pair.invite.is_none() && pair.seen.is_empty() && !pair.is_busy;
                pair.way == Way::Nearby && !pair.is_check && is_idle
            }
        };
        // Not over and over again at once, if each of them fails
        if !is_over || self.model.account.is_none() || self.now < pair.since.saturating_add(AGAIN) {
            return;
        }
        // People should still be able to read what went wrong.
        let error = std::mem::take(&mut pair.error);
        self.invite();
        if let Some(Sheet::Pair(pair)) = &mut self.sheet {
            pair.error = error;
        }
        self.draw();
    }

    /// What had the focus may be gone after the step before.
    fn focus_step(&mut self) {
        if let Some(sheet) = &self.sheet {
            let field = sheets::first_field(sheet);
            self.page(|page| page.focus(field, ""));
        }
    }

    /// After signing in on a new device, the invite says which numbers there are, and whether another device has refused.
    fn look_at_approval(&mut self) {
        let Some(Sheet::Approve {
            digits,
            invite: Some(id),
            is_confirmed,
            error,
            ..
        }) = &mut self.sheet
        else {
            return;
        };
        let Some(invite) = self.model.invite(id) else {
            return;
        };
        match &*invite.state {
            "compare" => {
                if let Some(new) = sheets::six_digits(&invite.digits).filter(|new| *new != *digits)
                {
                    *digits = new;
                    *is_confirmed = false;
                }
                *is_confirmed |= invite.is_confirmed;
            }
            "failed" => {
                digits.clear();
                *is_confirmed = false;
                *error = match &*invite.error {
                    "expired" => "Nobody has approved this in time. Sign in again.".to_owned(),
                    why => words::error(why),
                };
            }
            _ => {}
        }
    }

    fn go(&mut self, place: Place) {
        if self.place != place {
            self.place = place;
            self.grants = None;
            self.child_grants = None;
            self.is_for_children = false;
            self.has_no_grants = false;
            self.log = None;
            self.selected.clear();
            self.hours = 0;
        }
        self.load_grants();
    }

    fn load_grants(&mut self) {
        if let Some(to) = self.subject() {
            let about = [val("to", &*to)];
            self.ask(LINK, "grants", &about, Asked::Grants(to));
        }
        if self.place == Place::Management {
            self.ask(LINK, "management-log", &[], Asked::Log);
        }
        if let Some(to) = self.children() {
            let about = [val("to", &*to)];
            self.ask(LINK, "grants", &about, Asked::Grants(to));
        }
    }

    fn want_photos(&mut self) {
        let Some(contacts) = self.contacts.clone() else {
            return;
        };
        let people = self.model.people.iter().map(|p| &p.contact);
        let is_new = |id: &&String| !id.is_empty() && !self.photos.contains_key(*id);
        let new: Vec<String> = people.filter(is_new).cloned().collect();
        for id in new {
            if self.photos.insert(id.clone(), None).is_none() {
                let props = [val("id", &*id), val("size", PHOTO.to_string())];
                self.ask(&contacts, "photo", &props, Asked::Photo(id));
            }
        }
    }

    // -- Asking ---------------------------------------------------------------------------

    fn ask(&mut self, target: &str, kind: &str, props: &[Prop], asked: Asked) {
        self.next += 1;
        self.asked.insert(self.next, (asked, self.turn));
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    fn answer(&mut self, asked: Asked, turn: u64, props: &[Prop]) {
        let is_for_sheet = matches!(
            asked,
            Asked::Created
                | Asked::Digits
                | Asked::SignedIn
                | Asked::Approved
                | Asked::Finished
                | Asked::Grouped
                | Asked::Helped(_)
                | Asked::Handed { .. }
                | Asked::Managed(_)
                | Asked::Passed
                | Asked::Lost
                | Asked::Server
        );
        // Someone has closed that sheet, and may have opened another one.
        if is_for_sheet && turn != self.turn {
            return;
        }
        let mut failed = error_of(props);
        let is_address = matches!(
            &self.sheet,
            Some(Sheet::SignIn { .. } | Sheet::Server { .. })
        );
        if is_for_sheet && is_address && get(props, "error") == Some("wrong") {
            // There is no code.
            failed = Some("This address can’t be used. Check it, then try again.".to_owned());
        }
        match asked {
            Asked::Created => match failed {
                None if matches!(
                    &self.sheet,
                    Some(Sheet::Name {
                        is_for_person: true,
                        ..
                    })
                ) =>
                {
                    return self.open_pair(true, "");
                }
                None => self.open_sheet(Sheet::Ready, ""),
                Some(why) => self.complain(why),
            },
            Asked::Kit { is_printed } => match failed {
                None => self.take_kit(props, is_printed),
                // Whoever has canceled it knows that.
                Some(_) if get(props, "error") == Some("cancelled") => {}
                Some(why) => self.tell("Can’t make a recovery kit", &why),
            },
            Asked::Digits => {
                if let Some(Sheet::Digits { digits, error }) = &mut self.sheet {
                    let new = get(props, "digits").and_then(sheets::six_digits);
                    *error = match (&new, failed) {
                        (_, Some(why)) => why,
                        (None, None) => words::error(""),
                        _ => String::new(),
                    };
                    *digits = new.filter(|_| error.is_empty()).unwrap_or_default();
                }
            }
            Asked::Helped(name) => match failed {
                None => {
                    self.close_sheet();
                    let text =
                        "If nobody else helps, it can take up to 3 days until they are back in.";
                    self.tell(&format!("You’ve helped “{name}”"), text);
                }
                Some(why) => self.complain(why),
            },
            Asked::SignedIn => {
                let wait = number(props, "wait").filter(|w| *w > self.now as f64);
                let is_code = matches!(&self.sheet, Some(Sheet::Code { .. }));
                match (failed, wait) {
                    (Some(_), _) if is_code && get(props, "error") == Some("expired") => {
                        self.complain("The code has expired. Sign in again.".to_owned());
                    }
                    (Some(why), _) => self.complain(why),
                    (None, Some(wait)) => {
                        let sheet = Sheet::Wait { until: wait as i64 };
                        self.open_sheet(sheet, "");
                    }
                    (None, None) if is_code => self.close_sheet(),
                    (None, None) => {
                        let digits = get(props, "digits").and_then(sheets::six_digits);
                        let is_new = matches!(&self.sheet, Some(Sheet::SignIn { .. }));
                        let invite = get(props, "invite").and_then(|i| i.rsplit(':').next());
                        let invite = invite.filter(|i| !i.is_empty()).map(str::to_owned);
                        // The other device can take a while, and the numbers are in the invite then.
                        if is_new && (digits.is_some() || invite.is_some()) {
                            let sheet = Sheet::Approve {
                                digits: digits.unwrap_or_default(),
                                invite,
                                is_confirmed: false,
                                error: String::new(),
                                is_busy: false,
                            };
                            self.open_sheet(sheet, "");
                            self.look_at_approval();
                            return self.draw();
                        }
                        if is_new && has(props, "waiting") {
                            // The days of waiting are over, and the account opens by itself.
                            return self.close_sheet();
                        }
                        let sheet = Sheet::Code {
                            typed: String::new(),
                            error: String::new(),
                            is_busy: false,
                        };
                        self.open_sheet(sheet, "");
                    }
                }
            }
            Asked::Finished | Asked::Server => match failed {
                None => self.close_sheet(),
                // Someone didn't enter the password of this device, and knows that.
                Some(_) if get(props, "error") == Some("cancelled") => self.complain(String::new()),
                Some(why) => self.complain(why),
            },
            Asked::Grouped => match failed {
                None => {
                    let group = get(props, "group").and_then(|g| g.rsplit(':').next());
                    self.close_sheet();
                    if let Some(group) = group.filter(|g| !g.is_empty()) {
                        self.go(Place::Group(group.to_owned()));
                        self.invite_to(group.to_owned(), "");
                    }
                }
                Some(why) => self.complain(why),
            },
            Asked::Invited(turn) => {
                let invite = get(props, "invite")
                    .map(|i| i.rsplit(':').next().unwrap_or_default().to_owned());
                self.take_invite(turn, invite, failed);
            }
            Asked::Named(turn) => {
                // Otherwise the invite goes on by itself.
                if let Some(why) = failed
                    && let Some(Sheet::Pair(pair)) = &mut self.sheet
                    && pair.turn == turn
                {
                    pair.is_busy = false;
                    pair.error = why;
                }
            }
            Asked::Approved => {
                if let Some(why) = failed {
                    if let Some(Sheet::Approve { is_confirmed, .. }) = &mut self.sheet {
                        *is_confirmed = false;
                    }
                    self.complain(why);
                }
            }
            Asked::Confirmed(turn) => {
                if let Some(Sheet::Pair(pair)) = &mut self.sheet
                    && pair.turn == turn
                {
                    // Otherwise the other device still has to agree.
                    pair.is_busy &= failed.is_none();
                    pair.error = failed.unwrap_or_default();
                }
            }
            Asked::Handed { is_help } => {
                let code = get(props, "code")
                    .map(model::clean)
                    .filter(|c| !c.is_empty());
                match (failed, code) {
                    (Some(why), _) => self.complain(why),
                    (None, None) => self.complain(words::error("")),
                    (None, Some(code)) => {
                        let until = number(props, "until").map(|u| u as i64);
                        let handed = Handed {
                            is_help,
                            code,
                            until,
                        };
                        self.open_sheet(Sheet::Handed(handed), "");
                    }
                }
            }
            Asked::Passed => {
                let invite = get(props, "invite").and_then(|i| i.rsplit(':').next());
                match (failed, invite.filter(|i| !i.is_empty())) {
                    (Some(why), _) => self.complain(why),
                    (None, None) => self.complain(words::error("")),
                    (None, Some(invite)) => {
                        let sheet = Sheet::Pass {
                            invite: invite.to_owned(),
                        };
                        self.open_sheet(sheet, "");
                    }
                }
            }
            Asked::Lost => {
                let is_canceled = get(props, "error") == Some("cancelled");
                if let Some(Sheet::Lost(lost)) = &mut self.sheet {
                    lost.is_busy = false;
                    lost.is_done = failed.is_none();
                    lost.error = failed.filter(|_| !is_canceled).unwrap_or_default();
                }
            }
            Asked::Managed(device) => {
                if let Some(Sheet::Outcomes(_, all)) = &mut self.sheet
                    && let Some(outcome) = all.iter_mut().find(|o| o.device == device)
                {
                    let said = get(props, "text").unwrap_or_default();
                    outcome.result = Some(match failed {
                        Some(why) => Err(why),
                        None => Ok(byo_kit::out::clean(said, tasks::LONGEST)
                            .trim_end()
                            .to_owned()),
                    });
                }
            }
            Asked::Log => {
                let log = get(props, "log").and_then(tasks::read_log);
                self.log = Some(match (failed, log) {
                    (Some(why), _) => Err(why),
                    (None, Some(log)) => Ok(log),
                    (None, None) => Err(
                        "The service gave an answer that this app doesn’t understand.".to_owned(),
                    ),
                });
            }
            Asked::Grants(to) => {
                if self.subject().as_ref() == Some(&to) {
                    let json = get(props, "grants").filter(|_| failed.is_none());
                    self.grants = json.and_then(|json| Grants::read(&to, json));
                    self.has_no_grants = self.grants.is_none();
                } else if self.children().as_ref() == Some(&to) && failed.is_none() {
                    let json = get(props, "grants");
                    self.child_grants = json.and_then(|json| Grants::read(&to, json));
                }
            }
            Asked::Granted(to) => {
                if let Some(why) = failed {
                    self.tell("Can’t change what is allowed", &why);
                }
                if [self.subject(), self.children()].contains(&Some(to)) {
                    self.load_grants();
                }
            }
            Asked::Contacts(text) => self.take_contacts(&text, props),
            Asked::Photo(id) => {
                let data = get(props, "data").filter(|_| failed.is_none());
                let data = data.and_then(|d| BASE64_STANDARD.decode(d).ok());
                let picture = data.and_then(|d| byo_kit::icons::decode(&d, PHOTO));
                if let Some(picture) = picture {
                    let image = self.out.lock().upload(&picture);
                    self.photos.insert(id, Some(image));
                }
            }
            Asked::Other(title) => {
                let is_known = get(props, "error") == Some("cancelled");
                if let Some(why) = failed.filter(|_| !is_known) {
                    self.tell(title, &why);
                }
            }
        }
        self.draw();
    }

    /// Say in the sheet what went wrong.
    fn complain(&mut self, why: String) {
        if let Some((error, is_busy)) = self.sheet.as_mut().and_then(Sheet::status) {
            *error = why;
            *is_busy = false;
            return;
        }
        self.tell("Can’t make this change", &why);
    }

    // -- Questions -------------------------------------------------------------------------

    fn question(&mut self, question: Question, alert: Alert) {
        self.end_question();
        self.question = Some(question);
        // It has to be above the sheet, if there is one.
        let parent = if self.sheet.is_some() { "sheet" } else { "w" };
        self.page(|page| alert.parent(parent).with("app-id", APP).put("ask", page));
    }

    fn end_question(&mut self) {
        if self.question.take().is_some() {
            self.page(|page| page.remove("alert", "ask"));
        }
    }

    fn tell(&mut self, title: &str, text: &str) {
        self.question(Question::Note, Alert::new(title).text(text));
    }

    fn answered(&mut self, answer: Answer) {
        let question = self.question.take();
        self.page(|page| page.remove("alert", "ask"));
        if let (Some(Question::Refused(id, ..)), "again") = (&question, answer.button) {
            return self.forget_refusal(id);
        }
        let (Some(question), "yes") = (question, answer.button) else {
            return;
        };
        let name = model::clean(answer.text);
        let is_named = !name.is_empty();
        match question {
            Question::RenameDevice(id) if is_named => {
                let props = [val("device", id), val("name", name)];
                self.ask(
                    LINK,
                    "rename",
                    &props,
                    Asked::Other("Can’t rename this device"),
                );
            }
            Question::RemoveDevice(id) => {
                let props = [val("device", id)];
                self.ask(
                    LINK,
                    "remove",
                    &props,
                    Asked::Other("Can’t remove this device"),
                );
            }
            Question::RemovePerson(id) => {
                let props = [val("person", id)];
                self.ask(
                    LINK,
                    "remove",
                    &props,
                    Asked::Other("Can’t remove this person"),
                );
            }
            Question::Block(id) => {
                let props = [val("person", id)];
                self.ask(
                    LINK,
                    "block",
                    &props,
                    Asked::Other("Can’t block this person"),
                );
            }
            Question::NewGroup if is_named => {
                let props = [val("name", name)];
                self.ask(LINK, "group", &props, Asked::Other("Can’t create the list"));
            }
            Question::RenameGroup(id) if self.model.group(&id).is_some_and(|g| g.is_shared) => {
                if is_named {
                    let props = [val("group", id), val("name", name)];
                    self.ask(
                        LINK,
                        "rename",
                        &props,
                        Asked::Other("Can’t rename this group"),
                    );
                }
            }
            Question::RenameGroup(id) if is_named => {
                let props = [val("id", id), val("name", name)];
                self.ask(LINK, "group", &props, Asked::Other("Can’t rename this"));
            }
            // One without a name is gone.
            Question::RemoveGroup(id) => {
                let props = [val("id", id), val("name", "")];
                self.ask(LINK, "group", &props, Asked::Other("Can’t remove the list"));
            }
            Question::Role(group, person, role) => self.set_role(&group, &person, role),
            Question::Expel(group, person) => {
                let props = [val("group", group), val("person", person)];
                self.ask(
                    LINK,
                    "remove-member",
                    &props,
                    Asked::Other("Can’t remove this person"),
                );
            }
            Question::Leave(group) => {
                let props = [val("group", group)];
                self.ask(
                    LINK,
                    "leave-group",
                    &props,
                    Asked::Other("Can’t leave this group"),
                );
            }
            Question::NoServer => {
                let props = [val("address", "")];
                self.ask(
                    LINK,
                    "server",
                    &props,
                    Asked::Other("Can’t remove the server"),
                );
            }
            Question::ForgetPassword => {
                self.page(|page| page.message("forget-password", LINK, &[]));
            }
            Question::ForgetPassphrase => {
                self.page(|page| page.message("forget-passphrase", LINK, &[]));
            }
            Question::Forbid(to) => {
                let title = "Can’t end management";
                self.ask(
                    LINK,
                    "forbid-management",
                    &[val("to", to)],
                    Asked::Other(title),
                );
            }
            Question::Replace(id) => {
                if let Some(Sheet::Replace { error, is_busy }) = &mut self.sheet {
                    *is_busy = true;
                    error.clear();
                    self.ask(LINK, "replace-device", &[val("old", id)], Asked::Finished);
                    self.draw();
                }
            }
            Question::Lose(id, what) => self.lose(&id, what),
            Question::Refused(id, device, feature) => {
                self.grant(&format!("device:{device}"), feature, "always");
                self.forget_refusal(&id);
            }
            Question::RefuseChange(id) => {
                let title = "Can’t refuse the change";
                self.ask(
                    LINK,
                    "refuse-change",
                    &[val("change", id)],
                    Asked::Other(title),
                );
            }
            Question::DeleteAccount => {
                self.ask(
                    LINK,
                    "delete-account",
                    &[],
                    Asked::Other("Can’t delete your account"),
                );
            }
            Question::Run(task, devices) => self.run(task, devices, ""),
            Question::Install(devices) if is_named => {
                if let Some(task) = tasks::find("install") {
                    self.run(task, devices, &name);
                }
            }
            Question::LockBackups => self.lock_backups(true),
            Question::RefuseRecovery => {
                let title = "Can’t refuse the new device";
                self.ask(LINK, "refuse-recover", &[], Asked::Other(title));
            }
            Question::Allow(to, feature) => self.grant(&to, feature, "always"),
            _ => {}
        }
    }

    fn ask_name(&mut self, question: Question, title: &str, old: &str, yes: &str) {
        let alert = Alert::new(title)
            .field(old, "Name")
            .button("yes", yes)
            .cancel();
        self.question(question, alert);
    }

    /// Something that can't be taken back easily. Only people can say yes.
    fn ask_first(&mut self, question: Question, title: &str, text: &str, yes: &str) {
        let alert = Alert::new(title).text(text).danger("yes", yes).cancel();
        self.question(question, alert.with("only-people", "true"));
    }

    /// The same for what nobody may decide from another device
    fn ask_here(&mut self, question: Question, title: &str, text: &str, yes: &str) {
        let alert = Alert::new(title).text(text).danger("yes", yes).cancel();
        self.question(question, alert.with("only-people", "here"));
    }

    // -- Sheets ------------------------------------------------------------------------------

    fn open_sheet(&mut self, mut sheet: Sheet, seat: &str) {
        self.end_paper();
        self.end_opening();
        self.leave_pair();
        self.end_question();
        let devices = self.model.devices.iter().map(|d| &d.id);
        let people = self.model.people.iter().map(|p| &p.id);
        self.before = devices.chain(people).cloned().collect();
        if let Sheet::Pair(pair) = &mut sheet {
            pair.is_new = !self.model.is_ready();
        }
        let field = sheets::first_field(&sheet);
        self.sheet = Some(sheet);
        self.draw();
        self.page(|page| page.focus(field, seat));
    }

    fn close_sheet(&mut self) {
        self.end_paper();
        self.end_opening();
        self.leave_pair();
        if self.sheet.take().is_some() {
            self.draw();
        }
    }

    /// The other device shouldn't wait for something that nobody wants any more.
    fn leave_pair(&mut self) {
        // An answer that is still on its way is for nobody then.
        self.turn += 1;
        if let Some(Sheet::Approve { invite, .. }) = &mut self.sheet {
            // If this device is in the account now, there is nothing to cancel.
            if let Some(id) = invite.take().filter(|_| !self.model.is_ready()) {
                self.cancel_invite(&id);
            }
            return;
        }
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        let Some(id) = pair.invite.take() else {
            return;
        };
        if !matches!(&*std::mem::take(&mut pair.seen), "done" | "failed") {
            self.cancel_invite(&id);
        }
    }

    fn cancel_invite(&mut self, id: &str) {
        let props = [val("invite", id)];
        // It may be gone already, which is as good.
        self.next += 1;
        let seq = self.next;
        self.out.batch(|em| em.request("cancel", seq, LINK, &props));
    }

    /// The kit is there. It is only shown on the page itself.
    fn take_kit(&mut self, props: &[Prop], is_printed: bool) {
        self.end_paper();
        let words = get(props, "words").and_then(paper::read);
        let (Some(words), true) = (words, self.is_open) else {
            let why = "The service gave an answer that this app doesn’t understand.";
            return self.tell("Can’t make a recovery kit", why);
        };
        let kit = Kit {
            text: get(props, "text").unwrap_or_default().to_owned(),
            words,
        };
        let parent = val("parent", if self.sheet.is_some() { "sheet" } else { "w" });
        if !is_printed {
            self.paper = Some((kit, ["file-dialog", "save"]));
            let props = [
                val("mode", "save"),
                val("title", "Save Recovery Kit"),
                val("name", "Recovery Kit.pdf"),
                parent,
            ];
            return self.page(|page| page.put("file-dialog", "save", &props));
        }
        match paper::store(&self.folder, &kit) {
            Ok(path) => {
                self.paper = Some((kit, ["print-dialog", "print"]));
                let props = [
                    val("path", path.to_string_lossy()),
                    val("title", "Recovery Kit"),
                    parent,
                ];
                self.page(|page| page.put("print-dialog", "print", &props));
            }
            Err(e) => self.tell("Can’t print the recovery kit", &format!("{e}.")),
        }
    }

    fn open_pair(&mut self, is_for_person: bool, seat: &str) {
        self.open_sheet(Sheet::Pair(Pair::new(is_for_person, Way::Show)), seat);
        self.invite();
    }

    /// The first device of a child: on that of an adult with the group and the name, and on the new one without
    fn open_pair_for_child(&mut self, group: String, name: String, seat: &str) {
        let way = if group.is_empty() {
            Way::Enter
        } else {
            Way::Show
        };
        let mut pair = Pair::new(false, way);
        pair.child = Some((group, name));
        self.open_sheet(Sheet::Pair(pair), seat);
        self.invite();
    }

    /// Get a new code, or none if it is about that of the other device.
    fn invite(&mut self) {
        self.leave_pair();
        let turn = self.turn;
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        pair.turn = turn;
        pair.is_new = match &pair.child {
            // Its new device may have an account from the last try, which goes away again.
            Some((group, _)) => group.is_empty(),
            None => !self.model.is_ready(),
        };
        pair.is_found = false;
        pair.was_met = false;
        pair.since = self.now;
        pair.seen.clear();
        pair.error.clear();
        if !pair.is_link {
            pair.typed.clear();
            pair.is_pass = false;
        }
        pair.is_busy = pair.way == Way::Show;
        // Others nearby only see this device while it has an invite, too.
        pair.is_window = pair.way == Way::Nearby;
        if pair.way != Way::Enter {
            let way = match pair.way {
                Way::Nearby => "near",
                _ if pair.is_short => "code",
                _ => "text",
            };
            let mut props = vec![purpose(pair), val("way", way)];
            if let Some((group, name)) = &pair.child {
                props.extend([val("group", &**group), val("name", &**name)]);
            }
            self.ask(LINK, "invite", &props, Asked::Invited(turn));
        }
        self.draw();
    }

    /// Use the code of another device, or one that is nearby.
    fn join(&mut self, key: &str, value: &str) {
        let Some(Sheet::Pair(pair)) = &self.sheet else {
            return;
        };
        let is_free = pair.invite.is_none() || pair.is_looking();
        if pair.is_busy || !is_free {
            return;
        }
        // The one for being found isn't needed any more.
        self.leave_pair();
        let turn = self.turn;
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        pair.turn = turn;
        pair.is_window = false;
        pair.seen.clear();
        pair.is_busy = true;
        pair.error.clear();
        // For a child, that is something else than what is wanted.
        pair.is_pass = pair.child.is_none() && key == "text" && sheets::is_pass(value);
        pair.was_met = false;
        // The service refuses codes for something else, so that nobody adds a device who wanted to add a friend.
        let props = [purpose(pair), val(key, value)];
        self.ask(LINK, "join", &props, Asked::Invited(turn));
        self.draw();
    }

    fn take_invite(&mut self, turn: u64, invite: Option<String>, failed: Option<String>) {
        match &mut self.sheet {
            Some(Sheet::Pair(pair)) if pair.turn == turn => {
                pair.is_busy = false;
                pair.invite = None;
                match (invite, failed) {
                    (_, Some(why)) => pair.error = why,
                    (None, None) => pair.error = words::error(""),
                    (Some(id), None) => pair.invite = Some(id),
                }
                // It can have been there before the answer.
                pair.seen.clear();
                if let Some(there) = pair.invite.as_ref().and_then(|id| self.model.invite(id)) {
                    pair.see(there);
                }
                if pair.is_met() && !pair.is_looking() {
                    self.draw();
                    self.focus_step();
                }
            }
            _ => {
                if let Some(id) = invite {
                    self.cancel_invite(&id);
                }
            }
        }
    }

    /// The first account of two new devices. The invite goes on after that, without another code.
    fn name_account(&mut self) {
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        let name = model::clean(&pair.name);
        if name.is_empty() || pair.is_busy || !pair.is_found {
            return;
        }
        pair.is_busy = true;
        pair.error.clear();
        let turn = pair.turn;
        self.ask(
            LINK,
            "create-account",
            &[val("name", name)],
            Asked::Named(turn),
        );
        self.draw();
    }

    fn typed_code(&mut self) {
        let Some(Sheet::Pair(pair)) = &self.sheet else {
            return;
        };
        let typed = pair.typed.trim().to_owned();
        if typed.is_empty() || typed.len() > LONGEST {
            return;
        }
        let key = match () {
            () if typed.starts_with("byo1:") || sheets::is_pass(&typed) => "text",
            () if pair.is_for_person && typed.contains('@') => "address",
            () => "code",
        };
        // Short ones are often written with spaces, or with a capital letter by the keyboard of a phone.
        let value = match key {
            "code" => short_code(&typed),
            _ => typed,
        };
        self.join(key, &value);
    }

    /// Someone says that it is right.
    fn confirm(&mut self) {
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        let Some(id) = pair.invite.clone().filter(|_| !pair.is_busy) else {
            return;
        };
        pair.is_busy = true;
        let turn = pair.turn;
        let mut props = vec![val("invite", id)];
        // The adult who sets it up chooses that. On the device of the child, one only agrees.
        if pair
            .child
            .as_ref()
            .is_some_and(|(group, _)| !group.is_empty())
        {
            props.push(val("manage", pair.is_managed.to_string()));
        }
        self.ask(LINK, "confirm", &props, Asked::Confirmed(turn));
        self.draw();
    }

    /// The last step was read. Show who is new.
    fn finish_pair(&mut self) {
        let is_new = |id: &String| !self.before.contains(id);
        let device = self
            .model
            .devices
            .iter()
            .find(|d| (d.is_own || d.is_guest) && !d.is_this && is_new(&d.id));
        let person = self.model.people.iter().find(|p| is_new(&p.id));
        let is_pair = matches!(&self.sheet, Some(Sheet::Pair(p)) if !p.is_check);
        let place = match (person, device) {
            _ if !is_pair || !self.model.is_ready() => None,
            (Some(person), _) => Some(Place::Person(person.id.clone())),
            (None, Some(device)) => Some(Place::Device(device.id.clone())),
            _ => None,
        };
        self.close_sheet();
        if let Some(place) = place {
            self.is_choosing = false;
            self.go(place);
            self.draw();
        }
    }

    /// Something was typed into a field of a sheet.
    fn typed(&mut self, field: &str, value: &str) -> bool {
        let value = value.to_owned();
        match (&mut self.sheet, field) {
            (Some(Sheet::Name { name, .. }), "name") => *name = value,
            (Some(Sheet::Lost(lost)), "message") => lost.message = value,
            (Some(Sheet::Group(naming, _) | Sheet::Child(naming)), "name") => naming.name = value,
            (Some(Sheet::Kit { typed, .. }), "kit")
            | (Some(Sheet::Help { typed, .. }), "digits") => *typed = value,
            (Some(Sheet::SignIn { address, .. }), "address") => *address = value,
            (Some(Sheet::Password { email, .. }), "email") => *email = value,
            (
                Some(Sheet::SignIn { password, .. } | Sheet::Password { password, .. }),
                "password",
            ) => password.0 = value,
            (Some(Sheet::Password { again, .. }), "again") => again.0 = value,
            (Some(Sheet::Code { typed, .. }), "mail-code") => *typed = value,
            (Some(Sheet::GiveHelp { typed, .. }), "help-code")
            | (Some(Sheet::Setup { typed, .. }), "setup-code") => *typed = value,
            (Some(Sheet::Server { address, .. }), "server") => *address = value,
            (Some(Sheet::Pair(pair)), "code") => pair.typed = value,
            (Some(Sheet::Pair(pair)), "name") => pair.name = value,
            (Some(Sheet::Contact { typed, found, .. }), "find") => {
                if *typed == value {
                    return true;
                }
                typed.clone_from(&value);
                found.clear();
                self.find_contacts(&value);
            }
            _ => return false,
        }
        self.draw();
        true
    }

    /// The button that Enter means
    fn next_step(&mut self, seat: &str) {
        match &mut self.sheet {
            Some(Sheet::Name {
                name,
                error,
                is_busy,
                ..
            }) => {
                let name = model::clean(name);
                if name.is_empty() || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                // Pairing two devices has made one without a name.
                let kind = match self.model.is_ready() {
                    true => "rename-account",
                    false => "create-account",
                };
                self.ask(LINK, kind, &[val("name", name)], Asked::Created);
            }
            Some(Sheet::Kit {
                typed,
                error,
                is_busy,
                ..
            }) => {
                let Some(words) = paper::read(typed).filter(|_| !*is_busy) else {
                    return;
                };
                *is_busy = true;
                error.clear();
                let props = [val("words", words.join(" "))];
                self.ask(LINK, "recover", &props, Asked::Finished);
            }
            Some(Sheet::Help {
                person,
                typed,
                error,
                is_busy,
            }) => {
                let Some(digits) = sheets::six_digits(typed).filter(|_| !*is_busy) else {
                    return;
                };
                *is_busy = true;
                error.clear();
                let name = self.model.person(person).map(|p| p.name.clone());
                let props = [val("person", &**person), val("digits", digits)];
                let asked = Asked::Helped(name.unwrap_or_default());
                self.ask(LINK, "help-recover", &props, asked);
            }
            Some(Sheet::SignIn {
                address,
                password,
                error,
                is_busy,
            }) => {
                let typed = address.trim();
                if typed.is_empty() || typed.len() > 254 || password.0.is_empty() || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                let props = [val("address", typed), val("password", &*password.0)];
                self.ask(LINK, "sign-in", &props, Asked::SignedIn);
            }
            Some(Sheet::Code {
                typed,
                error,
                is_busy,
            }) => {
                let code: String = typed.split_whitespace().collect();
                if code.is_empty() || code.len() > 64 || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                self.ask(LINK, "sign-in-code", &[val("code", code)], Asked::SignedIn);
            }
            Some(Sheet::Password {
                email,
                password,
                again,
                error,
                is_busy,
            }) => {
                let is_right = email.contains('@') && email.len() <= 254 && password == again;
                if !is_right || password.0.is_empty() || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                let props = [val("email", email.trim()), val("password", &*password.0)];
                self.ask(LINK, "set-password", &props, Asked::Finished);
            }
            Some(Sheet::GiveHelp {
                typed,
                error,
                is_busy,
            }) => {
                let code = short_code(typed);
                if code.is_empty() || code.len() > LONGEST || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                self.ask(LINK, "give-help", &[val("code", code)], Asked::Finished);
            }
            Some(Sheet::Setup {
                typed,
                error,
                is_busy,
            }) => {
                let code = short_code(typed);
                if code.is_empty() || code.len() > LONGEST || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                self.ask(
                    LINK,
                    "allow-management",
                    &[val("code", code)],
                    Asked::Finished,
                );
            }
            Some(Sheet::Guest {
                features,
                is_tomorrow,
                error,
                is_busy,
            }) => {
                if features.is_empty() || *is_busy {
                    return;
                }
                let Some(until) = end_of_day(self.now, *is_tomorrow) else {
                    return;
                };
                *is_busy = true;
                error.clear();
                let props = [
                    val("purpose", "guest"),
                    val("features", features.join(" ")),
                    val("until", until.to_string()),
                ];
                self.ask(LINK, "invite", &props, Asked::Passed);
            }
            Some(Sheet::Ready) => return self.open_pair(false, seat),
            Some(Sheet::Group(naming, _)) => {
                let name = model::clean(&naming.name);
                if name.is_empty() || naming.is_busy {
                    return;
                }
                naming.is_busy = true;
                naming.error.clear();
                let props = [val("kind", &*naming.about), val("name", name)];
                self.ask(LINK, "create-group", &props, Asked::Grouped);
            }
            Some(Sheet::Child(naming)) => {
                let name = model::clean(&naming.name);
                if name.is_empty() {
                    return;
                }
                let group = naming.about.clone();
                return self.open_pair_for_child(group, name, seat);
            }
            Some(Sheet::Pair(pair)) => {
                return match &*pair.seen {
                    "done" => self.finish_pair(),
                    "name" => self.name_account(),
                    // Enter isn't enough for what someone has only opened.
                    _ if pair.is_link => (),
                    _ => self.typed_code(),
                };
            }
            Some(Sheet::Server {
                has_one,
                address,
                error,
                is_busy,
            }) => {
                let address = if *has_one { address.trim() } else { "" }.to_owned();
                if *has_one && !is_server(&address) {
                    *error = "Enter an address such as devices.example.org.".to_owned();
                } else if !*is_busy {
                    *is_busy = true;
                    error.clear();
                    self.ask(LINK, "server", &[val("address", address)], Asked::Server);
                }
            }
            Some(
                Sheet::Contact { .. }
                | Sheet::Invite { .. }
                | Sheet::BackIn
                | Sheet::Digits { .. }
                | Sheet::Approve { .. }
                | Sheet::Wait { .. }
                | Sheet::GetHelp { .. }
                | Sheet::Handed(_)
                | Sheet::Allow { .. }
                | Sheet::Outcomes(..)
                | Sheet::Replace { .. }
                | Sheet::Lost(_)
                | Sheet::Pass { .. }
                | Sheet::Trust,
            )
            | None => return,
        }
        self.draw();
    }

    /// A button of a sheet, without `sheet-`
    fn act_in_sheet(&mut self, name: &str, seat: &str) -> bool {
        match (name, &mut self.sheet) {
            (_, None) => return false,
            ("cancel", _) => self.close_sheet(),
            ("next", _) => self.next_step(seat),
            ("done", _) => self.finish_pair(),
            ("add", Some(Sheet::Ready)) | ("back-device", Some(Sheet::BackIn)) => {
                self.open_pair(false, seat);
            }
            ("back-password", Some(Sheet::BackIn)) => {
                let sheet = Sheet::SignIn {
                    address: String::new(),
                    password: Secret::default(),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            ("no-devices", Some(Sheet::Approve { error, is_busy, .. })) => {
                *is_busy = true;
                error.clear();
                self.ask(LINK, "recover", &[val("way", "password")], Asked::SignedIn);
                self.draw();
            }
            ("help-code", Some(Sheet::GetHelp { .. })) => self.get_help(None),
            ("back-person", Some(Sheet::BackIn)) => {
                let sheet = Sheet::Digits {
                    digits: String::new(),
                    error: String::new(),
                };
                self.open_sheet(sheet, seat);
                self.ask(LINK, "recover", &[], Asked::Digits);
            }
            ("back-kit", Some(Sheet::BackIn)) => {
                let sheet = Sheet::Kit {
                    typed: String::new(),
                    error: String::new(),
                    is_busy: false,
                    is_opening: false,
                };
                self.open_sheet(sheet, seat);
            }
            ("open", Some(Sheet::Kit { is_opening, .. })) => {
                *is_opening = true;
                let props = [
                    val("mode", "open"),
                    val("title", "Open Recovery Kit"),
                    val("parent", "sheet"),
                ];
                self.page(|page| page.put("file-dialog", "kit", &props));
            }
            ("child", Some(Sheet::Invite { group, .. })) => {
                let about = group.clone();
                self.open_child(about, seat);
            }
            (name, Some(Sheet::Invite { .. })) if name.starts_with("as-") => {
                return self.invite_as(&name["as-".len()..]);
            }
            ("person", Some(Sheet::Trust | Sheet::Invite { .. })) => self.open_pair(true, seat),
            ("other", Some(Sheet::Pair(pair))) => {
                pair.is_short = !pair.is_short;
                self.invite();
            }
            ("lost-ring", Some(Sheet::Lost(lost))) => {
                let device = lost.device.clone();
                self.lose(&device, "ring");
            }
            ("lost-lock", Some(Sheet::Lost(lost))) => {
                let device = lost.device.clone();
                self.lose(&device, "lock");
            }
            ("lost-sign-out", Some(Sheet::Lost(lost))) => {
                let device = lost.device.clone();
                let title = format!(
                    "Sign out “{}”?",
                    self.model.device(&device).map_or("", |d| &*d.name)
                );
                let text = "It is no longer one of your devices. If you find it, you have to add it again.";
                self.ask_first(Question::Lose(device, "sign-out"), &title, text, "Sign Out");
            }
            ("lost-erase", Some(Sheet::Lost(lost))) => {
                let device = lost.device.clone();
                let title = format!(
                    "Erase “{}”?",
                    self.model.device(&device).map_or("", |d| &*d.name)
                );
                let text = "Everything on it is deleted, and you can’t find it any more. You can’t undo this.";
                self.ask_first(Question::Lose(device, "erase"), &title, text, "Erase");
            }
            ("again", Some(Sheet::Pair(_))) => self.invite(),
            ("copy", Some(sheet @ (Sheet::Pair(_) | Sheet::Pass { .. }))) => {
                let id = match sheet {
                    Sheet::Pair(pair) => pair.invite.as_ref(),
                    Sheet::Pass { invite } => Some(&*invite),
                    _ => None,
                };
                let invite = id.and_then(|id| self.model.invite(id));
                let Some(text) = invite.map(|i| i.text.clone()) else {
                    return false;
                };
                let mut page = Page::new(());
                self.copied.put(&mut page, text, seat);
                // Whoever has it can ask to be connected, so the history of the clipboard shouldn't keep it.
                if let Some(id) = self.copied.id() {
                    page.patch("clipboard", id, &[flag("secret")]);
                }
                page.send(&self.out);
            }
            ("yes", Some(Sheet::Pair(pair))) if pair.is_link && pair.invite.is_none() => {
                self.typed_code()
            }
            ("yes", Some(Sheet::Pair(_))) => self.confirm(),
            (
                "yes",
                Some(Sheet::Approve {
                    invite: Some(id),
                    is_confirmed,
                    error,
                    ..
                }),
            ) => {
                if *is_confirmed {
                    return true;
                }
                *is_confirmed = true;
                error.clear();
                let props = [val("invite", &**id)];
                self.ask(LINK, "confirm", &props, Asked::Approved);
                self.draw();
            }
            ("no", Some(Sheet::Pair(_))) => self.close_sheet(),
            _ => return false,
        }
        true
    }

    // -- Rare things --------------------------------------------------------------------------

    fn lose(&mut self, device: &str, what: &str) {
        let Some(Sheet::Lost(lost)) = &mut self.sheet else {
            return;
        };
        if lost.is_busy || lost.device != device {
            return;
        }
        lost.is_busy = true;
        lost.is_done = false;
        lost.error.clear();
        let mut props = vec![val("device", device), val("do", what)];
        if what == "lock" {
            props.push(val("message", model::clean(&lost.message)));
        }
        self.ask(LINK, "lost", &props, Asked::Lost);
        self.draw();
    }

    fn replace(&mut self, at: usize) -> bool {
        if !matches!(&self.sheet, Some(Sheet::Replace { is_busy: false, .. })) {
            return false;
        }
        let old = sheets::old_devices(self)
            .get(at)
            .map(|d| (d.id.clone(), d.name.clone()));
        let Some((id, name)) = old else {
            return false;
        };
        let title = format!("Replace “{name}” with this device?");
        let text =
            format!("“{name}” is no longer one of your devices. Files that are on it stay there.");
        self.ask_first(Question::Replace(id), &title, &text, "Replace");
        true
    }

    fn forget_refusal(&mut self, id: &str) {
        let title = "Can’t change this";
        self.ask(
            LINK,
            "forget-refusal",
            &[val("refusal", id)],
            Asked::Other(title),
        );
    }

    /// Someone was refused, maybe by mistake.
    fn reconsider(&mut self, at: usize) -> bool {
        let Some(refusal) = self
            .model
            .refusals
            .get(at)
            .filter(|_| self.place == Place::This)
        else {
            return false;
        };
        let name = self.model.device(&refusal.device).map(|d| &*d.name);
        let feature = features::find(&refusal.feature);
        let title = format!("Allow “{}” to do this?", name.unwrap_or("Removed Device"));
        let what = feature.map_or("This version doesn’t know what it wanted", |f| f.label);
        let text = format!("“{what}”. If you’re asked again, you can decide each time.");
        let mut alert = Alert::new(&title)
            .text(&text)
            .button("again", "Ask Me Again");
        // Nobody should allow for good what this version can't explain, or that isn't there any more.
        let is_known = name.is_some() && feature.is_some();
        if is_known {
            alert = alert.button("yes", "Always Allow");
        }
        let question = Question::Refused(
            refusal.id.clone(),
            refusal.device.clone(),
            feature.map_or("", |f| f.name),
        );
        self.question(question, alert.cancel().with("only-people", "true"));
        true
    }

    fn refuse_change(&mut self, at: usize) -> bool {
        let Some(change) = self.model.changes.get(at) else {
            return false;
        };
        let text = "Everything stays as it was before. If you didn’t change this yourself, someone else may be using one of your devices.";
        let question = Question::RefuseChange(change.id.clone());
        self.ask_first(question, "Refuse this change?", text, "Refuse");
        true
    }

    /// A guest whose pass is shown again, or ends
    fn pass(&mut self, at: usize, is_over: bool) -> bool {
        let Some(id) = self.model.passes().get(at).map(|i| i.id.clone()) else {
            return false;
        };
        if is_over {
            self.cancel_invite(&id);
        } else {
            let sheet = Sheet::Pass { invite: id };
            self.open_sheet(sheet, "");
        }
        true
    }

    /// Whether the others in a shared group know this device
    fn make_known(&mut self, at: usize, is_on: bool) -> bool {
        let Place::Group(id) = &self.place else {
            return false;
        };
        let own = self.model.own_devices();
        let (Some(group), Some(device)) = (self.model.group(id), own.get(at)) else {
            return false;
        };
        if !group.has_choice_of_devices() {
            return false;
        }
        // Those that were removed since then don't count.
        let is_known = |d: &&&model::Device| match d.id == device.id {
            true => is_on,
            false => group.known.contains(&d.id),
        };
        let known: Vec<&str> = own.iter().filter(is_known).map(|d| &*d.id).collect();
        let props = [val("group", &**id), val("devices", known.join(" "))];
        self.ask(
            LINK,
            "group-devices",
            &props,
            Asked::Other("Can’t change what this group knows"),
        );
        true
    }

    // -- Help and management ------------------------------------------------------------------

    /// Ask this person, or have a code for whoever gets it.
    fn get_help(&mut self, person: Option<String>) {
        let Some(Sheet::GetHelp {
            can_control,
            error,
            is_busy: is_busy @ false,
        }) = &mut self.sheet
        else {
            return;
        };
        *is_busy = true;
        error.clear();
        let control = val("control", can_control.to_string());
        match person {
            Some(person) => {
                self.ask(
                    LINK,
                    "get-help",
                    &[val("person", person), control],
                    Asked::Finished,
                );
            }
            None => {
                let asked = Asked::Handed { is_help: true };
                self.ask(LINK, "get-help", &[val("way", "code"), control], asked);
            }
        }
        self.draw();
    }

    fn ask_helper(&mut self, at: usize) -> bool {
        let Some(person) = sheets::helpers(self).get(at).map(|p| p.id.clone()) else {
            return false;
        };
        self.get_help(Some(person));
        true
    }

    fn allow_management(&mut self, at: usize) -> bool {
        let to = sheets::managers(self)
            .into_iter()
            .nth(at)
            .map(|(to, ..)| to);
        let (
            Some(to),
            Some(Sheet::Allow {
                error,
                is_busy: is_busy @ false,
            }),
        ) = (to, &mut self.sheet)
        else {
            return false;
        };
        *is_busy = true;
        error.clear();
        // The service also asks for the password of this device.
        self.ask(LINK, "allow-management", &[val("to", to)], Asked::Finished);
        self.draw();
        true
    }

    fn forbid_management(&mut self, at: usize) -> bool {
        if self.place != Place::Management {
            return false;
        }
        let Some(manager) = self.model.managers.get(at) else {
            return false;
        };
        let title = format!(
            "Don’t allow “{}” to manage this device any more?",
            manager.name
        );
        let text = "What was changed stays as it is.";
        self.ask_here(Question::Forbid(manager.to.clone()), &title, text, "Remove");
        true
    }

    /// The devices that a task is for now
    fn managed(&self) -> Vec<String> {
        match &self.place {
            Place::Device(id) => vec![id.clone()],
            Place::Group(id) => {
                let there = self.model.managed_in(id).into_iter().map(|d| d.id.clone());
                there.filter(|d| self.selected.contains(d)).collect()
            }
            _ => Vec::new(),
        }
    }

    fn select(&mut self, at: usize, is_on: bool) -> bool {
        let Place::Group(id) = &self.place else {
            return false;
        };
        let Some(device) = self.model.managed_in(id).get(at).map(|d| d.id.clone()) else {
            return false;
        };
        self.selected.retain(|d| *d != device);
        if is_on {
            self.selected.push(device);
        }
        self.draw();
        true
    }

    /// Do a task, or ask first if someone would notice it there.
    fn begin_task(&mut self, name: &str) -> bool {
        let Some(task) = tasks::find(name) else {
            return false;
        };
        let devices = self.managed();
        let who = match &devices[..] {
            [] => return false,
            [one] => format!("“{}”", self.model.device(one).map_or("", |d| &*d.name)),
            all => byo_kit::formats::count(all.len(), "device"),
        };
        if task.name == "install" {
            let title = format!("Install an app on {who}");
            let alert = Alert::new(&title)
                .field("", "Name of the app")
                .button("yes", "Install");
            let alert = alert.cancel().with("only-people", "true");
            self.question(Question::Install(devices), alert);
            return true;
        }
        match task.question {
            Some((question, text)) => {
                let title = format!("{question} {who}?");
                self.ask_first(Question::Run(task, devices), &title, text, task.label);
            }
            None => self.run(task, devices, ""),
        }
        true
    }

    fn run(&mut self, task: &'static Task, devices: Vec<String>, app: &str) {
        let all = devices.iter().map(|id| Outcome {
            device: id.clone(),
            name: self
                .model
                .device(id)
                .map(|d| d.name.clone())
                .unwrap_or_default(),
            result: None,
        });
        let sheet = Sheet::Outcomes(task, all.collect());
        self.open_sheet(sheet, "");
        for device in devices {
            let mut props = vec![val("device", &*device), val("task", task.name)];
            props.extend((!app.is_empty()).then(|| val("app", app)));
            self.ask(LINK, "manage", &props, Asked::Managed(device));
        }
    }

    // -- Families and other shared groups --------------------------------------------------------

    fn invite_to(&mut self, group: String, seat: &str) {
        let sheet = Sheet::Invite {
            group,
            person: None,
            error: String::new(),
            is_busy: false,
        };
        self.open_sheet(sheet, seat);
    }

    fn open_child(&mut self, group: String, seat: &str) {
        let naming = Naming {
            about: group,
            ..Naming::default()
        };
        self.open_sheet(Sheet::Child(naming), seat);
    }

    /// Someone was chosen who should be invited.
    fn pick(&mut self, at: usize) -> bool {
        let Some(Sheet::Invite { group, person, .. }) = &mut self.sheet else {
            return false;
        };
        let Some(new) = self.model.could_join(group).get(at).map(|p| p.id.clone()) else {
            return false;
        };
        *person = Some(new);
        self.draw();
        true
    }

    fn invite_as(&mut self, role: &str) -> bool {
        let Some(role) = family::role(role) else {
            return false;
        };
        let Some(Sheet::Invite {
            group,
            person: Some(person),
            error,
            is_busy: is_busy @ false,
        }) = &mut self.sheet
        else {
            return false;
        };
        *is_busy = true;
        error.clear();
        let props = [
            val("group", &**group),
            val("person", &**person),
            val("role", role.name),
        ];
        self.ask(LINK, "invite-member", &props, Asked::Finished);
        self.draw();
        true
    }

    /// Someone who is in the group that is shown
    fn member_at(&self, at: usize) -> Option<(&model::Group, &model::Member)> {
        let Place::Group(id) = &self.place else {
            return None;
        };
        let group = self.model.group(id).filter(|g| g.is_organizer())?;
        Some((group, *self.model.members_of(id).get(at)?))
    }

    fn choose_role(&mut self, at: usize, role: &str) -> bool {
        let (Some((group, member)), Some(role)) = (self.member_at(at), family::role(role)) else {
            return false;
        };
        if member.role == role.name {
            return true;
        }
        let name = self.model.name_of(member).to_owned();
        let kind = family::word(&group.kind);
        let (group, person) = (group.id.clone(), member.person.clone());
        let (title, text) = match role.name {
            "child" => (
                format!("Make “{name}” a child in the {kind}?"),
                format!(
                    "Adults then decide who “{name}” gets to know. “{name}” has to accept this first."
                ),
            ),
            "administrator" => (
                format!("Make “{name}” an administrator of the {kind}?"),
                format!(
                    "“{name}” can then manage devices that allow it, and give out codes for new ones."
                ),
            ),
            "organizer" => (
                format!("Make “{name}” an organizer of the {kind}?"),
                format!(
                    "“{name}” can then invite and remove people, and change roles, also yours."
                ),
            ),
            _ => {
                self.set_role(&group, &person, role.name);
                return true;
            }
        };
        let alert = Alert::new(&title)
            .text(&text)
            .button("yes", "Change Role")
            .cancel();
        let alert = alert.with("only-people", "true");
        self.question(Question::Role(group, person, role.name), alert);
        true
    }

    fn set_role(&mut self, group: &str, person: &str, role: &str) {
        let props = [
            val("group", group),
            val("person", person),
            val("role", role),
        ];
        self.ask(LINK, "role", &props, Asked::Other("Can’t change the role"));
    }

    fn expel(&mut self, at: usize) -> bool {
        let Some((group, member)) = self.member_at(at) else {
            return false;
        };
        let name = self.model.name_of(member);
        let title = format!("Remove “{name}” from the {}?", family::word(&group.kind));
        let text = format!(
            "This counts for everyone in it. “{name}” can no longer open what it shares, but stays one of your contacts."
        );
        let question = Question::Expel(group.id.clone(), member.person.clone());
        self.ask_first(question, &title, &text, "Remove");
        true
    }

    fn act_on_group(&mut self, name: &str, seat: &str) -> bool {
        let Place::Group(id) = self.place.clone() else {
            return false;
        };
        let Some(group) = self.model.group(&id) else {
            return false;
        };
        let props = [val("group", &*id)];
        match name {
            "invite-member" => self.invite_to(id, seat),
            "child-device" => self.open_child(id, seat),
            "join-group" => self.ask(
                LINK,
                "join-group",
                &props,
                Asked::Other("Can’t join this group"),
            ),
            "decline-group" => {
                self.ask(
                    LINK,
                    "leave-group",
                    &props,
                    Asked::Other("Can’t decline the invitation"),
                );
            }
            "refuse-role" => {
                self.ask(
                    LINK,
                    "refuse-role",
                    &props,
                    Asked::Other("Can’t refuse this role"),
                );
            }
            "children" => {
                self.is_for_children = true;
                self.draw();
            }
            _ => {
                let kind = family::word(&group.kind);
                let title = format!("Leave the {kind} “{}”?", group.name);
                let text = match &*group.role {
                    "child" => "An adult has to allow this first.",
                    _ => {
                        "You can no longer open what it shares. The others stay your contacts. To come back, someone has to invite you."
                    }
                };
                self.ask_first(Question::Leave(id), &title, text, "Leave");
            }
        }
        true
    }

    fn answer_child(&mut self, is_allowed: bool) {
        if let Place::Question(id) = &self.place {
            let props = [val("question", &**id), val("allow", is_allowed.to_string())];
            self.ask(
                LINK,
                "answer-child",
                &props,
                Asked::Other("Can’t answer this"),
            );
        }
    }

    fn choose_limit(&mut self, what: &str, answer: &str) -> bool {
        let Place::Person(child) = &self.place else {
            return false;
        };
        let is_answer = family::ANSWERS.iter().any(|a| a.0 == answer);
        if !self.model.is_child_of_mine(child) || !family::is_known(what) || !is_answer {
            return false;
        }
        let props = [
            val("child", &**child),
            val("what", what),
            val("answer", answer),
        ];
        self.ask(
            LINK,
            "limit",
            &props,
            Asked::Other("Can’t change what this child can do"),
        );
        true
    }

    /// Someone has chosen the file with their kit, or none.
    fn open_kit(&mut self, path: &str) {
        self.end_opening();
        let Some(Sheet::Kit { error, is_busy, .. }) = &mut self.sheet else {
            return;
        };
        if path.is_empty() || *is_busy {
            return;
        }
        let words = Some(path).filter(|p| p.starts_with('/'));
        let Some(words) = words.and_then(|p| paper::open(p.as_ref())) else {
            *error = "This file isn’t a recovery kit, or was changed. Enter the words instead."
                .to_owned();
            return self.draw();
        };
        *is_busy = true;
        error.clear();
        let props = [val("words", words.join(" "))];
        self.ask(LINK, "recover", &props, Asked::Finished);
        self.draw();
    }

    fn end_opening(&mut self) {
        if let Some(Sheet::Kit { is_opening, .. }) = &mut self.sheet
            && std::mem::take(is_opening)
        {
            self.page(|page| page.remove("file-dialog", "kit"));
        }
    }

    fn trust(&mut self, at: usize) -> bool {
        if !matches!(&self.sheet, Some(Sheet::Trust)) {
            return false;
        }
        // In the order of the sheet
        let mut people = self.model.could_be_trusted();
        people.sort_by_key(|p| self.model.adult_in(&p.id).is_none());
        let person = people.get(at).map(|p| p.id.clone());
        let Some(person) = person else {
            return false;
        };
        let title = "Can’t choose this person";
        self.ask(LINK, "trust", &[val("person", person)], Asked::Other(title));
        self.close_sheet();
        true
    }

    fn distrust(&mut self, at: usize) -> bool {
        let Some(person) = self.model.trusted().get(at).map(|p| p.id.clone()) else {
            return false;
        };
        self.page(|page| page.message("distrust", LINK, &[val("person", person)]));
        true
    }

    /// The dialogs for the recovery kit are done.
    fn end_paper(&mut self) {
        if let Some((_, [kind, id])) = self.paper.take() {
            paper::remove(&self.folder);
            self.page(|page| page.remove(kind, id));
        }
    }

    fn save_kit(&mut self, path: &str) {
        let Some((kit, _)) = self.paper.clone() else {
            return;
        };
        self.end_paper();
        if !path.starts_with('/') {
            return self.tell(
                "Can’t save the recovery kit",
                "Choose a folder on this device.",
            );
        }
        // Nobody else on this computer can read the file.
        if let Err(e) = byo_kit::files::store(path.as_ref(), paper::pdf(&kit)) {
            self.tell("Can’t save the recovery kit", &format!("{e}."));
        }
    }

    // -- Contacts ------------------------------------------------------------------------------

    fn find_contacts(&mut self, text: &str) {
        let Some(contacts) = self.contacts.clone() else {
            return;
        };
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        // Some only have a number.
        for kind in ["email", "phone"] {
            let props = [val("text", text), val("kind", kind), val("limit", "8")];
            self.ask(
                &contacts,
                "complete",
                &props,
                Asked::Contacts(text.to_owned()),
            );
        }
    }

    fn take_contacts(&mut self, text: &str, props: &[Prop]) {
        let Some(Sheet::Contact { typed, found, .. }) = &mut self.sheet else {
            return;
        };
        if typed.trim() != text {
            return;
        }
        let lines = |name| get(props, name).unwrap_or_default().lines();
        let all = lines("ids").zip(lines("names")).zip(lines("values"));
        for ((id, name), value) in all.take(8) {
            if id.is_empty() || found.iter().any(|f| f.id == id) {
                continue;
            }
            found.push(Found {
                id: id.to_owned(),
                name: model::clean(name),
                detail: model::clean(value),
            });
        }
    }

    fn choose_contact(&mut self, at: usize) -> bool {
        let Some(Sheet::Contact { person, found, .. }) = &self.sheet else {
            return false;
        };
        let Some(found) = found.get(at) else {
            return false;
        };
        let props = [
            val("person", &**person),
            val("contact", &*found.id),
            val("name", &*found.name),
        ];
        self.ask(
            LINK,
            "put",
            &props,
            Asked::Other("Can’t choose this contact"),
        );
        self.close_sheet();
        true
    }

    // -- What others may do ------------------------------------------------------------------------

    /// Someone has chosen something in a menu.
    fn choose_grant(&mut self, feature: &str, answer: &str) -> bool {
        let (Some(to), Some(feature)) = (self.changed(), features::find(feature)) else {
            return false;
        };
        if answer != "default" && Allow::read(answer).is_none() {
            return false;
        }
        let is_own = match &self.place {
            Place::Group(id) => id == model::OWN,
            Place::Device(id) => self.model.device(id).is_some_and(|d| d.is_own),
            _ => false,
        };
        if feature.is_strong && answer == "always" && !is_own {
            let name = self.name_of_place();
            let title = match self.is_for_children {
                true => format!("Always allow children in “{name}” to do this?"),
                false => format!("Always allow “{name}” to do this?"),
            };
            let text = format!(
                "“{}” is allowed without asking you, also while you aren’t at this device.",
                feature.label
            );
            self.ask_first(
                Question::Allow(to, feature.name),
                &title,
                &text,
                "Always Allow",
            );
            return true;
        }
        self.grant(&to, feature.name, answer);
        true
    }

    fn grant(&mut self, to: &str, feature: &str, answer: &str) {
        let mut props = vec![
            val("to", to),
            val("feature", feature),
            val("answer", answer),
        ];
        if self.hours > 0 && answer != "default" {
            let end = self.now.saturating_add(self.hours * 3600);
            // Better not at all than for longer than someone wanted.
            let Ok(end) = Timestamp::from_second(end) else {
                return;
            };
            props.push(val("until", end.to_string()));
        }
        self.ask(LINK, "grant", &props, Asked::Granted(to.to_owned()));
    }

    fn name_of_place(&self) -> String {
        let model = &self.model;
        let name = match &self.place {
            Place::This => model.this().map(|d| &d.name),
            Place::Folders => return "Shared Folders".to_owned(),
            Place::BackIn => return "Getting Back In".to_owned(),
            Place::Server => return "Server".to_owned(),
            Place::Remote => return "Remote Access".to_owned(),
            Place::Management => return "Management".to_owned(),
            Place::Device(id) => model.device(id).map(|d| &d.name),
            Place::Person(id) => model.person(id).map(|p| &p.name),
            Place::Group(id) => model.group(id).map(|g| &g.name),
            Place::Invite(id) => model.invite(id).map(|i| &i.name),
            Place::Question(id) => {
                let question = model.question(id);
                let child = question.and_then(|q| model.person(&q.child));
                child.map(|c| &c.name)
            }
            Place::NoFamily => return "Family".to_owned(),
            Place::Rules => return "What Adults Can Decide".to_owned(),
        };
        match (name, &self.place) {
            (None, Place::Group(id)) if id == model::OWN => "All My Devices".to_owned(),
            (None, Place::This) => "This Device".to_owned(),
            (name, _) => name.cloned().unwrap_or_default(),
        }
    }

    // -- What people do ---------------------------------------------------------------------------

    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !draw::can(self, name) {
            return false;
        }
        let title = self.name_of_place();
        match name {
            "setup" => {
                let sheet = Sheet::Name {
                    is_for_person: false,
                    name: String::new(),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "join" | "add-device" => self.open_pair(false, seat),
            "add-person" => {
                let account = self.model.account.as_ref();
                let is_named = account.is_some_and(|a| a.state == "ready" && !a.name.is_empty());
                if is_named {
                    self.open_pair(true, seat);
                    return true;
                }
                let sheet = Sheet::Name {
                    is_for_person: true,
                    name: String::new(),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "replace" => {
                let sheet = Sheet::Replace {
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "lost" => {
                if let Place::Device(device) = self.place.clone() {
                    let lost = Lost {
                        device,
                        ..Lost::default()
                    };
                    self.open_sheet(Sheet::Lost(lost), seat);
                }
            }
            "found" => {
                if let Place::Device(device) = &self.place {
                    let props = [val("device", &**device), val("do", "found")];
                    self.ask(
                        LINK,
                        "lost",
                        &props,
                        Asked::Other("Can’t unlock this device"),
                    );
                }
            }
            "receive" => {
                let until = self.model.account.as_ref().and_then(|a| a.receiving);
                let is_on = until.is_some_and(|u| u > self.now);
                let seconds = if is_on { 0 } else { VISIBLE };
                let props = [val("seconds", seconds.to_string())];
                self.ask(
                    LINK,
                    "receive-nearby",
                    &props,
                    Asked::Other("Can’t change who can send you files"),
                );
            }
            "guest" => {
                let sheet = Sheet::Guest {
                    features: Vec::new(),
                    is_tomorrow: false,
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "delete-account" => {
                let title = "Delete your account?";
                let text = "Your devices are no longer connected with each other, or with the people that you know. A server forgets everything about you. Files on your devices stay. You can’t undo this.";
                self.ask_first(Question::DeleteAccount, title, text, "Delete Account");
            }
            "recover" => self.open_sheet(Sheet::BackIn, seat),
            "back-in" => self.turn_to(Place::BackIn),
            "server" => self.turn_to(Place::Server),
            "remote" => self.turn_to(Place::Remote),
            "management" => self.turn_to(Place::Management),
            "get-help" => {
                let sheet = Sheet::GetHelp {
                    can_control: false,
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "help-someone" => {
                let sheet = Sheet::GiveHelp {
                    typed: String::new(),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "allow-management" => {
                let sheet = Sheet::Allow {
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "setup-code" => {
                let sheet = Sheet::Setup {
                    typed: String::new(),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "team-code" => {
                if let Place::Group(group) = &self.place {
                    let props = [val("group", &**group)];
                    self.ask(LINK, "setup-code", &props, Asked::Handed { is_help: false });
                }
            }
            _ if name.starts_with("task-") => return self.begin_task(&name["task-".len()..]),
            "review" => {
                let device = self.model.unconfirmed().next().map(|d| d.id.clone());
                if let Some(device) = device {
                    self.turn_to(Place::Device(device));
                }
            }
            "password" => {
                let account = self.model.account.as_ref();
                let sheet = Sheet::Password {
                    email: account.map(|a| a.email.clone()).unwrap_or_default(),
                    password: Secret::default(),
                    again: Secret::default(),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "forget-password" => {
                let title = "Remove the email address and password?";
                let text = "You can’t get back in to your account with them any more. The server forgets both.";
                self.ask_first(Question::ForgetPassword, title, text, "Remove");
            }
            // The service asks for it itself, so that no app ever has it.
            "passphrase" => {
                let title = "Can’t set the passphrase";
                self.ask(LINK, "set-passphrase", &[], Asked::Other(title));
            }
            "forget-passphrase" => {
                let title = "Remove the passphrase for remote access?";
                let text = "You can then only allow a device to control another one at that one itself. Backups can be opened without it again.";
                self.ask_here(Question::ForgetPassphrase, title, text, "Remove");
            }
            // The service asks here, at this device, and for its password, so that nobody can do it from afar.
            "confirm-device" => {
                if let Place::Device(id) = self.place.clone() {
                    let props = [val("device", id)];
                    let title = "Can’t confirm this device";
                    self.ask(LINK, "confirm-device", &props, Asked::Other(title));
                }
            }
            "remove-server" => {
                let title = "Stop using this server?";
                let text = "Your devices only find each other in the same network then. Trusted people alone may not be enough to get back in to your account.";
                self.ask_first(Question::NoServer, title, text, "Remove");
            }
            "trust" => self.open_sheet(Sheet::Trust, seat),
            "print-kit" | "save-kit" => {
                let is_printed = name == "print-kit";
                self.ask(LINK, "recovery-kit", &[], Asked::Kit { is_printed });
            }
            "refuse" => {
                let title = "Refuse the new device?";
                let text = "It can’t get in to your account then. Do this if you haven’t lost a device, or don’t know who this is.";
                self.ask_first(Question::RefuseRecovery, title, text, "Refuse");
            }
            "help" => {
                if let Place::Person(person) = self.place.clone() {
                    let sheet = Sheet::Help {
                        person,
                        typed: String::new(),
                        error: String::new(),
                        is_busy: false,
                    };
                    self.open_sheet(sheet, seat);
                }
            }
            "new-group" => self.ask_name(Question::NewGroup, "New List", "", "Create"),
            "family" | "shared-group" => {
                let naming = Naming {
                    about: "family".to_owned(),
                    ..Naming::default()
                };
                self.open_sheet(Sheet::Group(naming, name == "shared-group"), seat);
            }
            "join-child" => self.open_pair_for_child(String::new(), String::new(), seat),
            "invite-member" | "child-device" | "join-group" | "decline-group" | "refuse-role"
            | "leave-group" | "children" => return self.act_on_group(name, seat),
            "allow" => self.answer_child(true),
            "deny" => self.answer_child(false),
            "close" => self.close(),
            "change-server" => {
                let server = self.model.account.as_ref().map(|a| a.server.clone());
                let sheet = Sheet::Server {
                    has_one: server.is_some_and(|s| !s.is_empty()),
                    address: String::new(),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "pause" => {
                let is_paused = self.model.account.as_ref().is_some_and(|a| a.is_paused);
                self.pause(!is_paused);
            }
            "visible" => {
                let until = self.model.account.as_ref().and_then(|a| a.visible);
                let is_visible = until.is_some_and(|u| u > self.now);
                let seconds = if is_visible { 0 } else { VISIBLE };
                let props = [val("seconds", seconds.to_string())];
                self.ask(
                    LINK,
                    "visible",
                    &props,
                    Asked::Other("Can’t change who sees this device"),
                );
            }
            "rename" => match self.place.clone() {
                Place::Group(id) => {
                    self.ask_name(Question::RenameGroup(id), "Rename", &title, "Rename");
                }
                Place::Device(id) => {
                    self.ask_name(
                        Question::RenameDevice(id),
                        "Rename Device",
                        &title,
                        "Rename",
                    );
                }
                Place::This => {
                    let id = self.model.this().map(|d| d.id.clone()).unwrap_or_default();
                    self.ask_name(
                        Question::RenameDevice(id),
                        "Rename This Device",
                        &title,
                        "Rename",
                    );
                }
                _ => return false,
            },
            "remove" => self.ask_to_remove(&title),
            "block" => {
                if let Place::Person(id) = self.place.clone() {
                    let text = "This person can’t connect to your devices or see when you’re online, and isn’t told. \
                                What they have already received stays with them.";
                    let title = format!("Block “{title}”?");
                    self.ask_first(Question::Block(id), &title, text, "Block");
                }
            }
            "unblock" | "accept" | "decline" => return self.act_on_person(name),
            "compare" => {
                if let Place::Person(id) = self.place.clone() {
                    self.compare(&id, seat);
                }
            }
            "contact" => {
                if let Place::Person(person) = self.place.clone() {
                    let sheet = Sheet::Contact {
                        person,
                        typed: String::new(),
                        found: Vec::new(),
                    };
                    self.open_sheet(sheet, seat);
                }
            }
            "open-invite" => {
                if let Place::Invite(id) = self.place.clone() {
                    self.open_invite(id, seat);
                }
            }
            "refuse-invite" => {
                if let Place::Invite(id) = self.place.clone() {
                    self.cancel_invite(&id);
                }
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]));
            }
            "full" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            _ => return self.act_on_device(name),
        }
        true
    }

    fn turn_to(&mut self, place: Place) {
        self.is_choosing = false;
        self.go(place);
        self.draw();
    }

    /// Whether the passphrase is needed for backups, too
    fn lock_backups(&mut self, is_on: bool) {
        let props = [val("backups", is_on.to_string())];
        self.ask(
            LINK,
            "remote-access",
            &props,
            Asked::Other("Can’t change what the passphrase is for"),
        );
    }

    fn change_backups(&mut self, is_on: bool) {
        if !is_on {
            return self.lock_backups(false);
        }
        let title = "Also require the passphrase for backups?";
        let text = "If you forget the passphrase, nobody can open your backups any more, also not with a recovery kit or trusted people. Without a device that still has your files, they are lost.";
        self.ask_here(Question::LockBackups, title, text, "Require");
    }

    fn pause(&mut self, is_on: bool) {
        let props = [val("on", is_on.to_string())];
        self.ask(LINK, "pause", &props, Asked::Other("Can’t change sharing"));
    }

    fn ask_to_remove(&mut self, name: &str) {
        let (question, title, text) = match self.place.clone() {
            Place::This => {
                let Some(id) = self.model.this().map(|d| d.id.clone()) else {
                    return;
                };
                let text = "It can no longer connect to your other devices, or to the people that you know. Files aren’t \
                            changed.";
                (
                    Question::RemoveDevice(id),
                    "Disconnect this device from all others?".to_owned(),
                    text,
                )
            }
            Place::Device(id) if self.model.device(&id).is_some_and(|d| d.is_unconfirmed) => {
                let text = "It gets nothing from this device then. Your other devices decide by themselves, so do the \
                            same on them.";
                (
                    Question::RemoveDevice(id),
                    format!("Remove “{name}” from your devices?"),
                    text,
                )
            }
            Place::Device(id) => {
                let text = "It can no longer connect to your devices, or use your account. Files that are already on it \
                            stay there. To add it again, you have to pair it.";
                (
                    Question::RemoveDevice(id),
                    format!("Remove “{name}” from your devices?"),
                    text,
                )
            }
            Place::Person(id) => {
                let text = "Your devices can no longer connect to those of this person. Shared folders are no longer \
                            shared, but copies stay with both of you.";
                (
                    Question::RemovePerson(id),
                    format!("Remove “{name}”?"),
                    text,
                )
            }
            Place::Group(id) => {
                let text = "The people in it stay connected, but can no longer do what only this list allowed.";
                (
                    Question::RemoveGroup(id),
                    format!("Remove the list “{name}”?"),
                    text,
                )
            }
            _ => return,
        };
        self.ask_first(question, &title, text, "Remove");
    }

    fn act_on_person(&mut self, name: &str) -> bool {
        let Place::Person(id) = self.place.clone() else {
            return false;
        };
        let person = val("person", id);
        match name {
            "accept" => self.ask(
                LINK,
                "confirm",
                &[person],
                Asked::Other("Can’t accept the request"),
            ),
            "decline" => self.ask(
                LINK,
                "cancel",
                &[person],
                Asked::Other("Can’t decline the request"),
            ),
            _ => {
                let props = [person, val("on", "false")];
                self.ask(
                    LINK,
                    "block",
                    &props,
                    Asked::Other("Can’t unblock this person"),
                );
            }
        }
        true
    }

    /// Someone who is known already, but was never compared with
    fn compare(&mut self, person: &str, seat: &str) {
        self.open_sheet(Sheet::Pair(Pair::new(true, Way::Nearby)), seat);
        let turn = self.turn;
        if let Some(Sheet::Pair(pair)) = &mut self.sheet {
            pair.turn = turn;
            pair.is_check = true;
            pair.is_busy = true;
        }
        let props = [
            val("purpose", "person"),
            val("way", "compare"),
            val("person", person),
        ];
        self.ask(LINK, "invite", &props, Asked::Invited(turn));
        self.draw();
    }

    /// Go on with pairing that someone else has begun.
    fn open_invite(&mut self, id: String, seat: &str) {
        let Some(invite) = self.model.invite(&id) else {
            return;
        };
        let mut pair = Pair::new(invite.is_for_person, Way::Nearby);
        if invite.is_for_child {
            pair.child = Some((String::new(), String::new()));
        }
        // That is the number it has once the sheet is there.
        pair.turn = self.turn + 1;
        pair.see(invite);
        pair.invite = Some(id);
        self.open_sheet(Sheet::Pair(pair), seat);
    }

    /// The device that is shown, for what other programs do with it
    fn act_on_device(&mut self, name: &str) -> bool {
        let Place::Device(id) = self.place.clone() else {
            return false;
        };
        let Some(action) = actions::find(name) else {
            return false;
        };
        if let actions::How::Files { .. } = action.how {
            let title = format!("Send Files to “{}”", self.name_of_place());
            self.sending = Some(id);
            let props = [
                val("mode", "open"),
                val("title", title),
                val("accept", "Send"),
                val("parent", "w"),
                flag("multiple"),
            ];
            self.page(|page| page.put("file-dialog", "files", &props));
            return true;
        }
        self.do_with(action, &id, "")
    }

    fn do_with(&mut self, action: &actions::Action, device: &str, paths: &str) -> bool {
        let request = action.request(device, paths, self.opener.as_deref());
        let Some((target, kind, props)) = request else {
            return false;
        };
        self.ask(&target, kind, &props, Asked::Other(action.failed));
        true
    }

    fn put_into_group(&mut self, at: usize, is_in: bool) -> bool {
        let Place::Person(id) = &self.place else {
            return false;
        };
        let (Some(person), Some(group)) =
            (self.model.person(id), self.model.lists().get(at).copied())
        else {
            return false;
        };
        let mut groups: Vec<&str> = person.groups.iter().map(|g| &**g).collect();
        groups.retain(|g| *g != group.id);
        if is_in {
            groups.push(&group.id);
        }
        let props = [val("person", &**id), val("groups", groups.join(" "))];
        self.ask(LINK, "put", &props, Asked::Other("Can’t change the lists"));
        true
    }

    /// A guest pass that someone has scanned or opened. Nothing is done with it before they agree here.
    fn open_pass(&mut self, text: &str) {
        let is_fine = text.len() <= LONGEST && text.bytes().all(|b| b.is_ascii_graphic());
        // What someone is doing isn't closed because of an address.
        if !is_fine || self.sheet.is_some() || self.model.account.is_none() {
            return;
        }
        let mut pair = Pair::new(false, Way::Enter);
        pair.is_pass = true;
        pair.is_link = true;
        pair.typed = text.to_owned();
        self.open_sheet(Sheet::Pair(pair), "");
        if let Some(Sheet::Pair(pair)) = &mut self.sheet {
            pair.turn = self.turn;
        }
    }

    /// An address of ours, such as `byo-devices:ana` for a person or a device
    fn open_address(&mut self, url: &str) {
        let pass = url.strip_prefix("byo-devices:").unwrap_or(url);
        if sheets::is_pass(pass) {
            return self.open_pass(pass);
        }
        // It only opens the page. Someone still has to choose who gets the folder.
        if let Some(path) = url.strip_prefix("byo-devices:share-folder?path=") {
            self.is_choosing = false;
            self.go(Place::Folders);
            self.folders.share(Path::new(&byo_kit::uri::decode(path)));
            return self.draw();
        }
        let Some(id) = url.strip_prefix("byo-devices:") else {
            return;
        };
        // Nothing here begins to pair anything, wherever the address is from.
        let places = [
            Place::Device(id.to_owned()),
            Place::Person(id.to_owned()),
            Place::Invite(id.to_owned()),
            Place::Group(id.to_owned()),
            Place::Question(id.to_owned()),
        ];
        if let Some(place) = places.into_iter().find(|p| self.is_there(p)) {
            self.is_choosing = false;
            self.go(place);
            self.draw();
        }
    }

    // -- Events --------------------------------------------------------------------------------------

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match (id, kind) {
            ("main", "activate") => self.show(),
            ("main", "open") => {
                self.show();
                self.open_address(get(props, "url").unwrap_or_default());
            }
            ("main", "action") => {
                self.show();
                return self.act(get(props, "name").unwrap_or_default(), seat);
            }
            ("main", "quit") | ("w", "close") => self.close(),
            ("w", "configure") => {
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => self.page(|page| page.focus("places", seat)),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("body", "keydown") => return self.key(props, seat),
            ("nav", "back") => {
                self.is_choosing = true;
                self.draw();
            }
            ("places", "select") => {
                let at = get(props, "selected").and_then(|s| s.parse::<usize>().ok());
                let place = at.and_then(|at| draw::place_at(self, at));
                if let Some(place) = place {
                    self.is_choosing = false;
                    self.go(place);
                }
                self.draw();
            }
            ("ask", "press") => self.answered(Answer::of(props)),
            ("sheet", "close") => self.close_sheet(),
            ("sheet", "configure") => self.page(|page| page.resize("sheet", props)),
            ("sheet-body", "keydown") => match get(props, "key") {
                Some("Escape") => self.close_sheet(),
                // Nobody should agree to a new device by accident.
                Some("Enter") if self.sheet.is_some() => self.next_step(seat),
                _ => return false,
            },
            ("save", "select") => {
                let path = get(props, "paths").unwrap_or_default().to_owned();
                self.save_kit(path.lines().next().unwrap_or_default());
            }
            ("save", "close") | ("print", "print" | "close") => self.end_paper(),
            ("kit", "select" | "close") => {
                let paths = get(props, "paths").filter(|_| kind == "select");
                let path = paths.and_then(|p| p.lines().next()).unwrap_or_default();
                self.open_kit(path);
            }
            ("files", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "files"));
                let paths = get(props, "paths").unwrap_or_default();
                let (Some(device), "select") = (self.sending.take(), kind) else {
                    return true;
                };
                let action = actions::find("send");
                if let Some(action) = action.filter(|_| !paths.is_empty()) {
                    return self.do_with(action, &device, paths);
                }
            }
            (_, "change" | "input") => return self.change(id, props),
            (_, "press" | "activate") => return self.press(id, seat),
            _ => return false,
        }
        true
    }

    fn change(&mut self, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        let is_on = get(props, "checked") == Some("true");
        match id {
            "pause" => self.pause(is_on),
            "lock-backups" => self.change_backups(is_on),
            "passphrase-when" => {
                if !draw::WHEN.iter().any(|w| w.0 == value) {
                    return false;
                }
                let props = [val("ask", value)];
                let title = "Can’t change when the passphrase is asked for";
                self.ask(LINK, "remote-access", &props, Asked::Other(title));
            }
            "lasts" => {
                self.hours = value
                    .parse()
                    .ok()
                    .filter(|h| (0..=366 * 24).contains(h))
                    .unwrap_or(0);
                self.draw();
            }
            "who" => {
                self.is_for_children = value == "children" && self.children().is_some();
                self.draw();
            }
            "group-kind" => {
                if let Some(Sheet::Group(naming, _)) = &mut self.sheet
                    && family::KINDS.iter().any(|k| k.0 == value)
                {
                    value.clone_into(&mut naming.about);
                }
                self.draw();
            }
            "help-kind" => {
                if let Some(Sheet::GetHelp { can_control, .. }) = &mut self.sheet {
                    *can_control = value == "control";
                }
                self.draw();
            }
            "guest-until" => {
                if let Some(Sheet::Guest { is_tomorrow, .. }) = &mut self.sheet {
                    *is_tomorrow = value == "tomorrow";
                }
                self.draw();
            }
            "child-manage" => {
                if let Some(Sheet::Pair(pair)) = &mut self.sheet {
                    pair.is_managed = is_on;
                }
                self.draw();
            }
            // The service asks for the password of this device.
            "allow-erase" => {
                let props = [val("on", is_on.to_string())];
                let title = "Can’t change whether this device can be erased";
                self.ask(LINK, "allow-erase", &props, Asked::Other(title));
            }
            "server-kind" => {
                if let Some(Sheet::Server { has_one, error, .. }) = &mut self.sheet {
                    *has_one = value == "server";
                    error.clear();
                }
                self.draw();
            }
            "pair-way" => {
                let (Some(Sheet::Pair(pair)), Some(way)) = (&mut self.sheet, Way::read(value))
                else {
                    return false;
                };
                pair.way = way;
                self.invite();
                let field = match way {
                    Way::Enter => "in-code",
                    Way::Nearby if !self.model.nearby.is_empty() => "near-0",
                    _ => return true,
                };
                let seat = get(props, "seat").unwrap_or_default();
                self.page(|page| page.focus(field, seat));
            }
            _ => {
                if let Some(feature) = id.strip_prefix("grant-") {
                    return self.choose_grant(feature, value);
                }
                if let Some(what) = id.strip_prefix("limit-") {
                    return self.choose_limit(what, value);
                }
                if let Some(name) = id.strip_prefix("guest-") {
                    let feature = sheets::FOR_GUESTS.iter().find(|f| f.0 == name);
                    let (Some(feature), Some(Sheet::Guest { features, .. })) =
                        (feature, &mut self.sheet)
                    else {
                        return false;
                    };
                    features.retain(|f| *f != feature.0);
                    if is_on {
                        features.push(feature.0);
                    }
                    self.draw();
                    return true;
                }
                if let Some(at) = index_of(id, "known-") {
                    return self.make_known(at, is_on);
                }
                if let Some(at) = index_of(id, "managed-") {
                    return self.select(at, is_on);
                }
                if let Some(at) = index_of(id, "role-") {
                    return self.choose_role(at, value);
                }
                if let Some(at) = index_of(id, "in-group-") {
                    return self.put_into_group(at, is_on);
                }
                return match id.strip_prefix("in-") {
                    Some(field) => self.typed(field, value),
                    None => false,
                };
            }
        }
        true
    }

    fn press(&mut self, id: &str, seat: &str) -> bool {
        if let Some(at) = index_of(id, "choose-") {
            return self.choose_contact(at);
        }
        if let Some(at) = index_of(id, "pick-") {
            return self.pick(at);
        }
        if let Some(at) = index_of(id, "old-") {
            return self.replace(at);
        }
        if let Some(at) = index_of(id, "refused-") {
            return self.reconsider(at);
        }
        if let Some(at) = index_of(id, "refuse-change-") {
            return self.refuse_change(at);
        }
        if let Some(at) = index_of(id, "pass-") {
            return self.pass(at, false);
        }
        if let Some(at) = index_of(id, "end-pass-") {
            return self.pass(at, true);
        }
        if let Some(at) = index_of(id, "helper-") {
            return self.ask_helper(at);
        }
        if let Some(at) = index_of(id, "stop-help-") {
            let Some(help) = self.model.help.get(at).map(|h| h.id.clone()) else {
                return false;
            };
            let title = "Can’t stop the session";
            self.ask(
                LINK,
                "end-help",
                &[val("session", help)],
                Asked::Other(title),
            );
            return true;
        }
        if let Some(at) = index_of(id, "manager-") {
            return self.allow_management(at);
        }
        if let Some(at) = index_of(id, "forbid-") {
            return self.forbid_management(at);
        }
        if let Some(at) = index_of(id, "expel-") {
            return self.expel(at);
        }
        if let Some(at) = index_of(id, "trust-") {
            return self.trust(at);
        }
        if let Some(at) = index_of(id, "distrust-") {
            return self.distrust(at);
        }
        if let Some(at) = index_of(id, "near-") {
            let device = self.model.nearby.get(at).map(|(id, ..)| id.clone());
            if let Some(device) = device {
                self.join("device", &device);
                return true;
            }
            return false;
        }
        if let Some(at) = index_of(id, "show-") {
            let Some(place) = draw::shown_there(self).into_iter().nth(at) else {
                return false;
            };
            self.is_choosing = false;
            self.go(place);
            self.draw();
            return true;
        }
        match id.split_once('-') {
            Some(("sheet", name)) => self.act_in_sheet(name, seat),
            Some(("do" | "menu" | "go", name)) => self.act(name, seat),
            _ => false,
        }
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        if get(props, "key") == Some("Escape") && self.is_narrow() && !self.is_choosing {
            self.is_choosing = true;
            self.draw();
            return true;
        }
        false
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
                self.draw();
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Response { seq, props, .. } => {
                if let Some((asked, turn)) = self.asked.remove(&seq) {
                    self.answer(asked, turn, &props);
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = self.copied.answer(kind.as_str(), &target, &props);
                let answer = answer.unwrap_or_else(|| vec![val("error", "unhandled")]);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let id = id.rsplit(':').next().unwrap_or_default();
                let handled = self.event(kind.as_str(), id, &props);
                let answer = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return self.is_open;
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        let is_theirs = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => model::TYPES.iter().any(|t| *kind == **t),
            _ => false,
        };
        let theirs: Vec<_> = commands.iter().filter(|c| is_theirs(c)).cloned().collect();
        if !theirs.is_empty() {
            self.tree.apply(&theirs, str::to_owned, |_, _| ());
            self.learn();
        }
        let mut stays = true;
        for command in commands {
            stays = stays && (self.folders.hear(&command) || self.command(command));
        }
        if self.folders.has_changed() {
            self.draw();
        }
        stays
    }
}

/// The last second of today or tomorrow, which is as long as a guest can have a pass
fn end_of_day(now: i64, is_tomorrow: bool) -> Option<i64> {
    let zone = TimeZone::system();
    let today = Timestamp::from_second(now)
        .ok()?
        .to_zoned(zone.clone())
        .date();
    let mut next = today.tomorrow().ok()?;
    if is_tomorrow {
        next = next.tomorrow().ok()?;
    }
    Some(next.to_zoned(zone).ok()?.timestamp().as_second() - 1)
}

/// A short code, however it was typed
fn short_code(typed: &str) -> String {
    typed
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

fn purpose(pair: &Pair) -> Prop {
    let purpose = match pair.is_for_person {
        _ if pair.is_pass => "guest",
        _ if pair.child.is_some() => "child",
        true => "person",
        false => "device",
    };
    val("purpose", purpose)
}

/// Whether it can be the address of a server. If there is one, the service says so.
fn is_server(address: &str) -> bool {
    let name = address.strip_prefix("https://").unwrap_or(address);
    let is_fine = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | ':' | '/' | '[' | ']');
    !name.is_empty() && name.len() < 254 && name.chars().all(is_fine)
}

fn now() -> i64 {
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    time.map_or(0, |t| i64::try_from(t.as_secs()).unwrap_or(0))
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let folder = paper::folder();
    paper::remove(&folder);
    let (sender, inputs) = mpsc::channel();
    let out = SharedOut::new(io::stdout());
    byo_kit::formats::observe(&out);
    let mut app = App::new(out, folder);
    app.now = now();
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    app.show();
    // What it says about devices has to be there before anything can be shown or begun.
    let mut wanted = std::env::args().nth(1);
    loop {
        match inputs.recv_timeout(app.wait()) {
            Ok(commands) => {
                app.now = now();
                if !app.commands(commands) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => app.tick(now()),
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if app.model.account.is_some()
            && let Some(wanted) = wanted.take()
        {
            match wanted.strip_prefix("--") {
                Some(name @ ("add-device" | "add-person" | "get-help")) => {
                    app.act(name, "");
                }
                Some(_) => {}
                None => app.open_address(&wanted),
            }
        }
    }
}
