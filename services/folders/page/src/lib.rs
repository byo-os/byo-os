//! The page for shared folders: which there are, with whom, where they are kept, and links for people without BYO/OS. It is for
//! any app that has the profile `shared-folders`, such as Devices, see “The page” in `FOLDERS.md`.
//!
//! `byo-folders` and `byo-transfer` do all of it. This only shows their objects, and asks them for things.
//!
//! ```ignore
//! // In the beginning
//! let page = SharedFolders::new(out.clone(), "w");
//! // For each command. If it is `true`, it was about this page, and is answered.
//! if page.hear(&command) { … }
//! // After them
//! if page.has_changed() { parts.update("all", page.parts(), &mut to); }
//! ```
//!
//! The IDs of all that it makes begin with `fp-`.

mod draw;
mod model;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::Path;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::opening;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Part;
use byo_kit::props::get;
use byo_kit::tr;

use model::{Kind, Model, clean, id_of};

pub use model::TYPES;

const FOLDERS: &str = "folders:folders";
const TRANSFERS: &str = "transfer:files";
/// The setting of `byo-transfer` for other systems nearby
const SETTING: &str = "fp-localsend";
const ASK: &str = "fp-ask";
const DIALOG: &str = "fp-dialog";
/// Requests of the app itself have lower numbers.
const FIRST: u64 = 1 << 44;
/// How many files of a folder are listed. There can be thousands.
const MOST_LISTED: usize = 50;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Place {
    #[default]
    All,
    Folder(String),
    /// A folder that was chosen, but isn't shared yet
    New(String),
}

/// Which files are listed
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum List {
    Conflicts,
    LeftOut,
}

#[derive(Debug, PartialEq)]
enum Asked {
    Shared,
    Kept,
    /// The files of this folder
    Listed(String, List),
    /// The recovery sheet, and the name of the folder
    Recovery(String),
    /// Something of which one only hears if it fails
    Other(&'static str),
}

/// What the alert is about
enum Question {
    /// To share it with nobody any more
    End(String),
    /// Not to keep it here any more
    Release(String),
    /// To delete the copy that someone else has here
    Drop(String),
    /// The same for one that another device has of ours
    Unstore(String, String),
    StopLink(String),
    Recovery {
        name: String,
        text: String,
    },
    Told,
}

enum Choosing {
    Folder,
    /// Where to save the recovery sheet
    Sheet(String),
}

pub struct SharedFolders {
    out: SharedOut,
    /// The window that dialogs belong to
    window: String,
    tree: ObjectTree,
    model: Model,
    place: Place,
    /// Whom to share with, and what they may do, as it is chosen now
    to: String,
    may: String,
    /// Who should keep an encrypted copy, as it is chosen now
    host: String,
    /// Files of the folder that is shown, once someone wanted to see them
    list: Option<(List, Vec<String>)>,
    /// Whether devices with LocalSend can send something. `None` until the settings have said so
    is_open_to_local: Option<bool>,
    question: Option<Question>,
    choosing: Option<Choosing>,
    asked: HashMap<u64, Asked>,
    next: u64,
    has_changed: bool,
}

/// What someone may do, unless someone chooses something else. One's own devices are all used by the same person.
fn usual(to: &str) -> &'static str {
    match to == "own" || to.starts_with("own:") {
        true => "change",
        false => "view",
    }
}

impl SharedFolders {
    /// `window` is the ID of the `app-window`. The app has to observe [`TYPES`], if it doesn't already.
    pub fn new(out: SharedOut, window: &str) -> Self {
        let props = [
            val("domain", "transfer"),
            val("key", "localsend"),
            val("default", "false"),
        ];
        out.batch(|em| em.upsert("setting", SETTING, &props));
        Self {
            out,
            window: window.to_owned(),
            tree: ObjectTree::new(),
            model: Model::default(),
            place: Place::All,
            to: String::new(),
            may: String::new(),
            host: String::new(),
            list: None,
            is_open_to_local: None,
            question: None,
            choosing: None,
            asked: HashMap::new(),
            next: FIRST,
            has_changed: true,
        }
    }

    /// Whether to draw it again. It is `true` only once for each change.
    pub fn has_changed(&mut self) -> bool {
        std::mem::take(&mut self.has_changed)
    }

    /// What is on the page now
    pub fn parts(&self) -> Vec<Part> {
        draw::parts(self)
    }

    /// Show the settings of one folder, such as for Files. `id` is that of the `shared-folder`.
    pub fn show(&mut self, id: &str) {
        self.go(Place::Folder(id_of(id).to_owned()));
    }

    /// Begin to share a folder of this computer.
    pub fn share(&mut self, path: &Path) {
        if let Some(path) = path.to_str().filter(|_| path.is_absolute()) {
            let known = |f: &&model::Folder| f.kind == Kind::Mine && f.place == path;
            let place = match self.model.folders.iter().find(known) {
                Some(folder) => Place::Folder(folder.id.clone()),
                None => Place::New(path.to_owned()),
            };
            self.go(place);
        }
    }

    fn go(&mut self, place: Place) {
        self.place = place;
        self.list = None;
        self.host.clear();
        self.to.clear();
        self.has_changed = true;
        self.settle();
    }

    /// What was chosen may be gone, or be a member already.
    fn settle(&mut self) {
        if let Place::Folder(id) = &self.place
            && self.model.folder(id).is_none()
        {
            self.place = Place::All;
            self.list = None;
        }
        let others = self.others();
        if others.iter().all(|(to, _)| *to != self.to) {
            self.to = others
                .into_iter()
                .next()
                .map(|(to, _)| to)
                .unwrap_or_default();
            self.may = usual(&self.to).to_owned();
        }
        let hosts = self.hosts();
        if hosts.iter().all(|(id, _)| *id != self.host) {
            self.host = hosts
                .into_iter()
                .next()
                .map(|(id, _)| id)
                .unwrap_or_default();
        }
    }

    fn here(&self) -> Option<&model::Folder> {
        match &self.place {
            Place::Folder(id) => self.model.folder(id),
            _ => None,
        }
    }

    fn others(&self) -> Vec<(String, String)> {
        let with = self.here().map(|f| &f.with[..]).unwrap_or_default();
        self.model.others(with)
    }

    /// Devices of others that could have an encrypted copy
    fn hosts(&self) -> Vec<(String, String)> {
        let stored = self.here().map(|f| &f.stored[..]).unwrap_or_default();
        let all = self
            .model
            .devices
            .iter()
            .filter(|d| !d.is_own && !stored.contains(&d.id));
        all.map(|d| (d.id.clone(), d.name.clone())).collect()
    }

    /// Returns whether this was only about the page. Objects aren't, as the app may need them, too.
    pub fn hear(&mut self, command: &Command) -> bool {
        match command {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. }
                if TYPES.iter().any(|t| *kind == **t) =>
            {
                self.tree
                    .apply(std::slice::from_ref(command), str::to_owned, |_, _| ());
                let model = Model::read(&self.tree);
                if model != self.model {
                    self.model = model;
                    self.has_changed = true;
                    self.settle();
                }
                false
            }
            Command::Response { seq, props, .. } => match self.asked.remove(seq) {
                Some(asked) => {
                    self.answered(asked, props);
                    true
                }
                None => false,
            },
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let id = id_of(id);
                if !id.starts_with("fp-") {
                    return false;
                }
                self.event(kind.as_str(), id, props);
                self.out
                    .batch(|em| em.ack(kind.as_str(), *seq, &[val("handled", "true")]));
                true
            }
            _ => false,
        }
    }

    // -- Asking ---------------------------------------------------------------------------------------

    fn request(&mut self, target: &str, kind: &str, props: &[Prop], asked: Asked) {
        self.next += 1;
        self.asked.insert(self.next, asked);
        self.out
            .batch(|em| em.request(kind, self.next, target, props));
    }

    /// Ask for something about the folder that is shown.
    fn about(&mut self, kind: &str, more: &[(&str, &str)], asked: Asked) {
        let Some(id) = self.here().map(|f| f.id.clone()) else {
            return;
        };
        self.about_one(&id, kind, more, asked);
    }

    fn about_one(&mut self, id: &str, kind: &str, more: &[(&str, &str)], asked: Asked) {
        let mut props = vec![val("folder", format!("folders:{id}"))];
        props.extend(more.iter().map(|(name, value)| val(name, *value)));
        self.request(FOLDERS, kind, &props, asked);
    }

    fn answered(&mut self, asked: Asked, props: &[Prop]) {
        if get(props, "error").is_some() {
            // The switches show how it still is.
            self.has_changed = true;
            let title = match &asked {
                Asked::Shared => tr!("The folder couldn’t be shared"),
                Asked::Kept => tr!("The folder can’t be kept on this device"),
                Asked::Listed(..) => tr!("The files can’t be shown"),
                Asked::Recovery(_) => tr!("The recovery sheet can’t be shown"),
                Asked::Other(title) => *title,
            };
            let text = match get(props, "error") {
                Some("unhandled") => tr!("The service for shared folders isn’t running."),
                _ => get(props, "text").unwrap_or_default(),
            };
            return self.tell(title, text);
        }
        match asked {
            Asked::Shared | Asked::Kept => {
                // The object of it comes before the answer.
                let id = id_of(get(props, "folder").unwrap_or_default()).to_owned();
                if self.model.folder(&id).is_some() {
                    self.go(Place::Folder(id));
                }
            }
            Asked::Listed(folder, list) => {
                if self.here().is_some_and(|f| f.id == folder) {
                    let all = get(props, "paths").unwrap_or_default().lines();
                    let all = all.filter(|p| p.starts_with('/')).take(MOST_LISTED);
                    self.list = Some((list, all.map(str::to_owned).collect()));
                    self.has_changed = true;
                }
            }
            Asked::Recovery(name) => {
                let text = get(props, "text").unwrap_or_default().to_owned();
                let alert = Alert::new(&tr!("Recovery sheet for “{name}”", name))
                    .text(&text)
                    .button("yes", tr!("Save…"))
                    .button("cancel", tr!("Done"))
                    .with("only-people", "true");
                self.ask(Question::Recovery { name, text }, alert);
            }
            Asked::Other(_) => {}
        }
    }

    fn ask(&mut self, question: Question, alert: Alert) {
        let window = self.window.clone();
        self.out.page(|page| alert.parent(&window).put(ASK, page));
        self.question = Some(question);
    }

    fn tell(&mut self, title: &str, text: &str) {
        self.ask(Question::Told, Alert::new(title).text(text));
    }

    fn ask_first(&mut self, question: Question, title: &str, text: &str, yes: &str) {
        let alert = Alert::new(title).text(text).danger("yes", yes).cancel();
        self.ask(question, alert.with("only-people", "true"));
    }

    fn chosen(&mut self, is_yes: bool) {
        let question = self.question.take();
        self.out.batch(|em| em.destroy("alert", ASK));
        let (Some(question), true) = (question, is_yes) else {
            return;
        };
        match question {
            Question::End(id) => {
                self.about_one(
                    &id,
                    "unshare",
                    &[],
                    Asked::Other(tr!("The folder is still shared")),
                );
            }
            Question::Release(id) | Question::Drop(id) => {
                let failed = Asked::Other(tr!("The folder is still kept on this device"));
                self.about_one(&id, "release", &[], failed);
            }
            Question::Unstore(id, device) => {
                let failed = Asked::Other(tr!("The encrypted copy couldn’t be removed"));
                self.about_one(&id, "unstore", &[("device", &device)], failed);
            }
            Question::StopLink(id) => self.link("stop-link", &id, ""),
            Question::Recovery { name, text } => {
                // Translators: The name of a file
                let name = tr!(
                    "Recovery Sheet for {name}.txt",
                    name = name.replace('/', "-")
                );
                let props = [
                    val("mode", "save"),
                    val("title", tr!("Save Recovery Sheet")),
                    val("name", name),
                    val("parent", &*self.window),
                ];
                self.choose(Choosing::Sheet(text), &props);
            }
            Question::Told => {}
        }
    }

    fn choose(&mut self, what: Choosing, props: &[Prop]) {
        self.out.batch(|em| em.upsert("file-dialog", DIALOG, props));
        self.choosing = Some(what);
    }

    fn link(&self, verb: &str, id: &str, seat: &str) {
        let mut props = vec![val("link", format!("transfer:{id}"))];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.out.batch(|em| em.message(verb, TRANSFERS, &props));
    }

    // -- Events ---------------------------------------------------------------------------------------

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) {
        match (id, kind) {
            (ASK, "press") => self.chosen(Answer::of(props).button == "yes"),
            (ASK, "close") => self.chosen(false),
            (DIALOG, "select") => self.picked(get(props, "paths").unwrap_or_default()),
            (DIALOG, "close") => {
                self.choosing = None;
                self.out.batch(|em| em.destroy("file-dialog", DIALOG));
            }
            (SETTING, "change") => {
                self.is_open_to_local = Some(get(props, "value") == Some("true"));
                self.has_changed = true;
            }
            (_, "change") => self.change(id, props),
            (_, "press" | "activate") => self.press(id, props),
            _ => {}
        }
    }

    fn picked(&mut self, paths: &str) {
        self.out.batch(|em| em.destroy("file-dialog", DIALOG));
        let Some(path) = paths
            .lines()
            .next()
            .filter(|p| p.starts_with('/'))
            .map(Path::new)
        else {
            self.choosing = None;
            return;
        };
        match self.choosing.take() {
            Some(Choosing::Folder) => self.share(path),
            // Only this user can read it, as it has a password in it.
            Some(Choosing::Sheet(text)) => {
                if let Err(e) = byo_kit::files::store(path, text) {
                    self.tell(
                        tr!("The recovery sheet couldn’t be saved"),
                        &format!("{e}."),
                    );
                }
            }
            None => {}
        }
    }

    fn change(&mut self, id: &str, props: &[Prop]) {
        let value = get(props, "value").unwrap_or_default().to_owned();
        let is_on = get(props, "checked") == Some("true");
        let on = if is_on { "true" } else { "false" };
        // A switch that doesn't lead to anything has to go back.
        self.has_changed = true;
        match id {
            "fp-to" => {
                self.may = usual(&value).to_owned();
                self.to = value;
            }
            "fp-may" => self.may = value,
            "fp-host" => self.host = value,
            "fp-local" => {
                self.is_open_to_local = Some(is_on);
                self.out
                    .batch(|em| em.message("set", SETTING, &[val("value", on)]));
            }
            "fp-pause" => {
                self.about(
                    "pause",
                    &[("on", on)],
                    Asked::Other(tr!("The folder couldn’t be paused")),
                );
            }
            "fp-repositories" => {
                let failed = Asked::Other(tr!("This couldn’t be changed"));
                self.about("repositories", &[("on", on)], failed);
            }
            _ => {
                let Some(at) = number(id, "fp-may-") else {
                    return;
                };
                let Some(folder) = self.here().filter(|f| f.kind == Kind::Mine) else {
                    return;
                };
                if let Some((to, _)) = folder.with.get(at) {
                    self.share_with(folder.place.clone(), to.clone(), value);
                }
            }
        }
    }

    fn share_with(&mut self, path: String, to: String, may: String) {
        let props = [val("path", path), val("to", to), val("may", may)];
        self.request(FOLDERS, "share", &props, Asked::Shared);
    }

    fn press(&mut self, id: &str, props: &[Prop]) {
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        if let Some(folder) = id.strip_prefix("fp-more-") {
            return self.show(folder);
        }
        if let Some(folder) = id.strip_prefix("fp-open-") {
            let place = self.model.folder(folder).map(|f| f.place.clone());
            return self.open(&place.unwrap_or_default(), props);
        }
        for (start, verb) in [("fp-copy-", "copy-link"), ("fp-look-", "show-link")] {
            if let Some(link) = id.strip_prefix(start) {
                return self.link(verb, link, &seat);
            }
        }
        if let Some(link) = id.strip_prefix("fp-stop-") {
            let Some(name) = self
                .model
                .links
                .iter()
                .find(|l| l.id == link)
                .map(|l| &l.name)
            else {
                return;
            };
            let title = tr!("Stop sharing {name} with a link?", name);
            let text = tr!("The link no longer works, also for people who have it already.");
            return self.ask_first(
                Question::StopLink(link.to_owned()),
                &title,
                text,
                tr!("Stop Sharing"),
            );
        }
        match id {
            "fp-back" => self.go(Place::All),
            "fp-new" => {
                let props = [
                    val("mode", "folder"),
                    val("title", tr!("Share a Folder")),
                    val("accept", tr!("Choose")),
                    val("parent", &*self.window),
                ];
                self.choose(Choosing::Folder, &props);
            }
            "fp-ask-files" => {
                self.out
                    .batch(|em| em.message("web-link", TRANSFERS, &[flag("ask")]));
            }
            "fp-add" => {
                let path = match &self.place {
                    Place::New(path) => Some(path.clone()),
                    _ => self
                        .here()
                        .filter(|f| f.kind == Kind::Mine)
                        .map(|f| f.place.clone()),
                };
                if let (Some(path), false) = (path, self.to.is_empty()) {
                    self.share_with(path, self.to.clone(), self.may.clone());
                }
            }
            "fp-keep" => self.about("keep", &[], Asked::Kept),
            "fp-store" => {
                let device = self.host.clone();
                if !device.is_empty() {
                    let failed = Asked::Other(tr!("The encrypted copy couldn’t be added"));
                    self.about("store", &[("device", &device)], failed);
                }
            }
            "fp-conflicts" => self.list(List::Conflicts),
            "fp-left-out" => self.list(List::LeftOut),
            "fp-end" => self.end(),
            _ => self.press_one(id, props),
        }
    }

    /// Buttons of which there is one in each row
    fn press_one(&mut self, id: &str, props: &[Prop]) {
        let Some(folder) = self.here().cloned() else {
            return;
        };
        if let Some(at) = number(id, "fp-off-") {
            let Some((to, _)) = folder.with.get(at) else {
                return;
            };
            // That was the last one, which ends all of it.
            if folder.with.len() == 1 {
                return self.end();
            }
            let failed = Asked::Other(tr!("The folder is still shared"));
            self.about("unshare", &[("to", to)], failed);
        } else if let Some(at) = number(id, "fp-sheet-") {
            if let Some(device) = folder.stored.get(at) {
                let asked = Asked::Recovery(folder.name.clone());
                self.about("recovery", &[("device", device)], asked);
            }
        } else if let Some(at) = number(id, "fp-unstore-") {
            if let Some(device) = folder.stored.get(at) {
                let title = tr!(
                    "Remove the encrypted copy on “{device}”?",
                    device = self.model.device(device)
                );
                let text = tr!(
                    "This folder can no longer be recovered from there. Its files on your devices stay."
                );
                let question = Question::Unstore(folder.id.clone(), device.clone());
                self.ask_first(question, &title, text, tr!("Remove"));
            }
        } else if let Some(at) = number(id, "fp-file-") {
            let file = self.list.as_ref().and_then(|(_, all)| all.get(at));
            let folder = file
                .and_then(|f| Path::new(f).parent())
                .and_then(Path::to_str);
            if let Some(folder) = folder.map(str::to_owned) {
                self.open(&folder, props);
            }
        }
    }

    fn list(&mut self, list: List) {
        if self.list.as_ref().is_some_and(|(l, _)| *l == list) {
            self.list = None;
            self.has_changed = true;
            return;
        }
        let Some(id) = self.here().map(|f| f.id.clone()) else {
            return;
        };
        let kind = match list {
            List::Conflicts => "conflicts",
            List::LeftOut => "left-out",
        };
        self.about(kind, &[], Asked::Listed(id, list));
    }

    fn end(&mut self) {
        let Some(folder) = self.here().cloned() else {
            return;
        };
        let (id, name) = (folder.id, folder.name);
        match folder.kind {
            Kind::Mine => {
                let title = tr!("Stop sharing “{name}”?", name);
                let text = tr!(
                    "The folder stays on this device. Copies on other devices stay there, but are no longer updated."
                );
                self.ask_first(Question::End(id), &title, text, tr!("Stop Sharing"));
            }
            Kind::Kept => {
                let title = tr!("Stop updating “{name}” on this device?", name);
                let text = tr!("The files stay on this device, but are no longer updated.");
                self.ask_first(Question::Release(id), &title, text, tr!("Stop Updating"));
            }
            Kind::Hosted => {
                let who = self.model.device(&folder.device);
                let title = tr!("Delete the encrypted copy for “{name}”?", name = who);
                let text = tr!(
                    "If its owner has no other copy, the files are lost. You can’t undo this action."
                );
                self.ask_first(Question::Drop(id), &title, text, tr!("Delete"));
            }
            Kind::Afar => {}
        }
    }

    fn open(&mut self, place: &str, event: &[Prop]) {
        if place.is_empty() {
            return;
        }
        let mut props = opening::asked_by(event);
        props.extend([val("paths", place), val("type", "inode/directory")]);
        self.request(
            "apps:opener",
            "open",
            &props,
            Asked::Other(tr!("The folder couldn’t be opened")),
        );
    }
}

fn number(id: &str, start: &str) -> Option<usize> {
    id.strip_prefix(start)?.parse().ok()
}

/// The last part of a path, as it can be shown
fn name_of(path: &str) -> String {
    clean(
        path.trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default(),
    )
}
