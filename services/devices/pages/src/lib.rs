//! What Devices and Settings show about connected devices, the account, family and people, with the sheets for all of that.
//!
//! `byo-devices` decides everything, see `services/devices/CONNECTED.md`. This only shows its objects, and asks it for things.
//! It draws itself into a page of the app, and is told what the app hears. All its IDs start with `dp-`, and its requests
//! have numbers that the app doesn't reach. See `PAGES.md`.

mod actions;
mod acts;
mod answers;
mod begin;
mod draw;
mod events;
mod family;
mod features;
mod grants;
mod groups;
mod management;
pub mod model;
mod pairing;
mod paper;
mod people;
mod place;
mod questions;
mod rare;
mod recovery;
mod sheets;
mod state;
mod steps;
mod tasks;
#[cfg(test)]
mod tests;
pub mod words;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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

pub use actions::ACTIONS;
pub use draw::link;
pub use place::{Home, Place};
pub use sheets::name_of;

use begin::Begin;
use features::{Allow, Feature, Grants};
use model::Model;
use pairing::short_code;
use sheets::{Found, Helping, Joining, Lost, Naming, Pair, Secret, Sheet};
use tasks::{Outcome, Task};

const LINK: &str = "devices:link";
/// What all of our IDs start with
const FRONT: &str = "dp-";
/// The numbers of our requests start here, so that they are never those of the app, or of the page for shared folders.
const FIRST: u64 = 1 << 45;
/// How long “Visible to everyone” is
const VISIBLE: i64 = 600;
/// Pictures of contacts, in pixels
const PHOTO: u32 = 128;
/// Longer codes and addresses are nothing that we know.
const LONGEST: usize = 4096;
/// How many seconds there are at least between two invites for others nearby
const AGAIN: i64 = 3;
/// How many seconds something can come after its address
const SOON: i64 = 5;

/// What was asked for
enum Asked {
    /// Whether there is a provider at an address
    Provider,
    /// The first account, while setting it up, and then its provider
    Begun,
    InCloud,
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
    /// A new shared group, or a family for someone who should become a member of it
    Grouped {
        is_for_member: bool,
    },
    /// Someone was invited to a group. If one of the two is there, they should also help with recovery.
    Member(Option<String>),
    /// Help for this person
    Helped(String),
    /// A code, or whether that of another device is right, for the pairing with this number
    Invited(u64),
    /// The same for being found by devices nearby
    Window(u64),
    /// Whether something was allowed with it
    Confirmed(u64, bool),
    /// The name for the first account, while pairing with this number
    Named(u64),
    /// The numbers were compared on a new device after signing in.
    Approved,
    /// The code for whoever helps
    HelpCode,
    /// A code for devices that a team should manage
    TeamCode,
    /// A pass for guests
    Passed,
    /// Something for a lost device
    Lost,
    /// What this device says to a task
    Managed(String),
    Log,
    Grants(String),
    Granted(String),
    /// Whether this device may show notifications of ours
    Notices(String),
    Server,
    Contacts(String),
    Photo(String),
    /// The other app shows it.
    Elsewhere,
    /// Something of which one only hears if it fails
    Other(&'static str),
}

/// What an `alert` is about
#[derive(Debug, Clone, PartialEq)]
enum Question {
    RenameAccount,
    RenameDevice(String),
    RemoveDevice(String),
    RemovePerson(String),
    Block(String),
    NewList,
    /// A shared one, and its kind
    NewGroup(&'static str),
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
    SignOut,
    /// Somebody else wants to get in to this account.
    RefuseRecovery,
    Note,
}

/// A recovery kit that is just being saved or printed
struct Printed {
    kit: paper::Kit,
    /// The type and ID of the dialog for that
    dialog: [&'static str; 2],
    /// The page to print is there for as long as this is.
    _kept: Option<byo_kit::paper::Kept>,
}

/// The picture of the code that is shown
struct Qr {
    text: String,
    image: Image,
    width: usize,
}

/// Someone or something new that isn't there yet, although pairing is done
#[derive(Debug, Default)]
struct Expected {
    /// They should get into a group.
    member: Option<Joining>,
    /// Someone has done something else since then, so the page stays.
    is_late: bool,
}

pub struct Pages {
    out: SharedOut,
    home: Home,
    /// What sheets and questions belong to, in the dock and so on
    app_id: &'static str,
    /// The window that sheets and dialogs belong to
    window: String,
    /// The path of the picture of whoever uses this computer, if the app knows it
    pub picture: Option<String>,
    /// What the account is called at first, if it isn't after whoever uses this computer now
    pub name: Option<String>,
    /// Seconds since 1970. The app keeps it right.
    pub now: i64,
    /// One of our pages is there.
    is_open: bool,
    is_observing: bool,
    tree: ObjectTree,
    model: Model,
    /// The tree has changed since the model was made of it.
    is_stale: bool,
    has_changed: bool,
    place: Place,
    /// An address that leads nowhere yet, as the objects haven't come, and since when
    awaited: Option<(String, i64)>,
    /// Where the page went by itself, which the app has to follow
    moved: Option<Place>,
    grants: Option<Grants>,
    /// What is different for children in a shared group
    child_grants: Option<Grants>,
    /// They are what is shown.
    is_for_children: bool,
    /// They were asked for, but the answer was nothing that makes sense.
    has_no_grants: bool,
    /// Which own devices may show notifications of this one
    notices: HashMap<String, bool>,
    /// What administrators did here, once that is known, or why it isn't
    log: Option<Result<Vec<tasks::Entry>, String>>,
    /// Devices in the list of those that one manages, for a task on all of them
    selected: Vec<String>,
    /// For how many hours a new choice counts, or 0 for always
    hours: i64,
    sheet: Option<Sheet>,
    /// Setting up an account, while there is another sheet for a part of it
    begun: Option<Begin>,
    /// Counts sheets and pairings, see [`Pair::turn`]
    turn: u64,
    /// The devices and people from before the pairing, to find the new one
    before: Vec<String>,
    expected: Option<Expected>,
    qr: Option<Qr>,
    question: Option<Question>,
    /// The device that files are chosen for
    sending: Option<String>,
    paper: Option<Printed>,
    /// There is a camera, as far as we know.
    has_camera: Arc<AtomicBool>,
    copied: Copied,
    opener: Option<String>,
    /// The service with contacts
    contacts: Option<String>,
    /// By the ID of the contact. Those without one aren't asked for again.
    photos: HashMap<String, Option<Image>>,
    /// With what [`Self::turn`] was then
    asked: HashMap<u64, (Asked, u64)>,
    next: u64,
    drawn: sheets::Drawn,
    /// Once it was observed
    folders: Option<SharedFolders>,
}

fn index_of(id: &str, start: &str) -> Option<usize> {
    id.strip_prefix(start)?.parse().ok()
}

/// People can't do anything with such a word, but whoever looks for the reason can.
fn log_unknown(error: &str) {
    if words::reason(error).is_none() {
        tracing::warn!("unknown error: {:?}", model::clean(error));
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

pub fn now() -> i64 {
    let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    time.map_or(0, |t| i64::try_from(t.as_secs()).unwrap_or(0))
}

impl Pages {
    /// For an app that is neither of the two, but shows these pages, too, such as the installer
    pub fn within(mut self, app_id: &'static str) -> Self {
        self.app_id = app_id;
        self
    }

    /// `window` is the ID of the `app-window`. The app has to observe `opener` and `link-account` itself. All else is
    /// observed with [`Self::observe`] or [`Self::show`].
    pub fn new(out: SharedOut, window: &str, home: Home) -> Self {
        Self {
            out,
            home,
            app_id: home.app_id(),
            window: window.to_owned(),
            picture: None,
            name: None,
            now: now(),
            is_open: false,
            is_observing: false,
            tree: ObjectTree::new(),
            model: Model::default(),
            is_stale: false,
            has_changed: false,
            place: home.start(),
            awaited: None,
            moved: None,
            grants: None,
            child_grants: None,
            is_for_children: false,
            has_no_grants: false,
            notices: HashMap::new(),
            log: None,
            selected: Vec::new(),
            hours: 0,
            sheet: None,
            begun: None,
            turn: 0,
            before: Vec::new(),
            expected: None,
            qr: None,
            question: None,
            sending: None,
            paper: None,
            has_camera: Arc::new(AtomicBool::new(false)),
            copied: Copied::default(),
            opener: None,
            contacts: None,
            photos: HashMap::new(),
            asked: HashMap::new(),
            next: FIRST,
            drawn: sheets::Drawn::default(),
            folders: None,
        }
    }

    /// Get to know everything, not only whether there is an account.
    pub fn observe(&mut self) {
        if std::mem::replace(&mut self.is_observing, true) {
            return;
        }
        // A page that wasn't removed, as the app has crashed
        byo_kit::folders::tidy(paper::FOLDER);
        // It has to be there before the objects are, as they only come once.
        self.folders = Some(SharedFolders::new(self.out.clone(), &self.window));
        let mut all: Vec<&str> = model::TYPES.to_vec();
        // The app has that from the beginning.
        all.retain(|t| *t != "link-account");
        all.extend(byo_folders_page::TYPES);
        all.sort_unstable();
        all.dedup();
        self.out.batch(|em| em.observe_many(&all));
    }

    /// The objects as they are now
    pub fn model(&self) -> &Model {
        &self.model
    }

    /// Whether someone is in the middle of something: there is a sheet or a question.
    pub fn is_busy(&self) -> bool {
        self.sheet.is_some() || self.question.is_some()
    }

    /// Whether to draw the page again. It is `true` only once for each change. Sheets are drawn by themselves.
    pub fn has_changed(&mut self) -> bool {
        self.catch_up();
        let folders = self.folders.as_mut();
        let is_new = folders.is_some_and(SharedFolders::has_changed);
        std::mem::take(&mut self.has_changed) || is_new
    }

    /// The language is another one, so what is there is drawn again.
    pub fn speak(&mut self) {
        self.draw();
    }

    /// None of our pages is there any more.
    pub fn close(&mut self) {
        self.sending = None;
        self.expected = None;
        self.end_question();
        self.begun = None;
        self.close_sheet();
        self.is_open = false;
        self.drawn = sheets::Drawn::default();
    }

    /// Time goes on, as the app has said in [`Self::now`].
    pub fn tick(&mut self) {
        if self.is_open {
            self.draw();
            self.keep_codes();
        }
    }

    /// How long nothing changes by itself, if anything does at all
    pub fn wait(&self) -> Option<Duration> {
        let is_counting = matches!(&self.sheet, Some(Sheet::Pair(_)));
        let seconds = if is_counting { 1 } else { 20 };
        self.is_open.then(|| Duration::from_secs(seconds))
    }

    /// Returns whether this was only about us. Objects aren't, as the app may need them, too.
    pub fn hear(&mut self, command: &Command) -> bool {
        if self.folders.as_mut().is_some_and(|f| f.hear(command)) {
            return true;
        }
        match command {
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
                self.has_changed = true;
                false
            }
            Command::Destroy { kind, .. } if kind == "opener" => {
                self.opener = None;
                false
            }
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. }
                if model::TYPES.iter().any(|t| *kind == **t) =>
            {
                let one = std::slice::from_ref(command);
                self.tree.apply(one, str::to_owned, |_, _| ());
                self.is_stale = true;
                false
            }
            Command::Response { seq, props, .. } => {
                let Some((asked, turn)) = self.asked.remove(seq) else {
                    return false;
                };
                self.catch_up();
                self.answer(asked, turn, props);
                true
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let Some(answer) = self.copied.answer(kind.as_str(), &target, props) else {
                    return false;
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), *seq, &answer));
                true
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let id = id.rsplit(':').next().unwrap_or_default();
                let Some(id) = id.strip_prefix(FRONT) else {
                    return false;
                };
                self.catch_up();
                self.awaited = None;
                if let Some(expected) = &mut self.expected {
                    expected.is_late = true;
                }
                let handled = self.event(kind.as_str(), id, props);
                let answer = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), *seq, &answer));
                true
            }
            _ => false,
        }
    }

    /// The window with our pages is there now. Everything is asked for that they need.
    pub fn open(&mut self) {
        self.observe();
        if !std::mem::replace(&mut self.is_open, true) {
            self.draw();
        }
    }

    /// Many objects can come at once, and only what they are in the end matters.
    fn catch_up(&mut self) {
        if std::mem::take(&mut self.is_stale) {
            self.learn();
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    /// The sheet at once, and the page when the app asks for it
    fn draw(&mut self) {
        self.has_changed = true;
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
            Some(Sheet::Pair(pair)) if !pair.is_joining => {
                let invite = pair.invite.as_ref().and_then(|id| self.model.invite(id));
                invite
                    .map(|i| sheets::text_of(i).to_owned())
                    .filter(|t| !t.is_empty())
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
            let code = byo_kit::qr::code(&text)?;
            let image = self.out.lock().upload(&code.picture());
            // Short ones can be small, and there is more in the sheet for pairing than in the others.
            let most = match &self.sheet {
                _ if text.len() < 40 => 132,
                Some(Sheet::Pair(_)) => 200,
                _ => 264,
            };
            let width = code.width(most);
            Some(Qr { text, image, width })
        });
        std::mem::replace(&mut self.qr, new)
    }
}
