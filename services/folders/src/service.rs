//! What others see of shared folders, and what they can ask for: objects, requests, questions and notifications.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::objects::{is, text};
use byo_kit::opening;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::get;
use byo_kit::{tr, trn};
use byo_transfer::door::{Peer, key_of};
use byo_transfer::names::line;
use byo_transfer::outside::is_metered;

use crate::afar::Shared;
use crate::afar::client::{Online, place_of};
use crate::config::{Folders, Groups, Kept, May, With};
use crate::leave::Copies;
use crate::manager::{Do, Known, Seen, Tell, is_large};
use crate::store::{Wish, question, sheet};
use crate::sync::model::State;

/// The object that takes requests
const MAIN: &str = "folders";
/// `byo-devices` may only be starting again, and says one thing after the other.
const SETTLE: Duration = Duration::from_secs(2);
const GONE: Duration = Duration::from_secs(30);
/// How often to try again to delete copies that weren't there
const AGAIN: Duration = Duration::from_secs(60);
/// What is over sooner than that has no `task`.
const MOMENT: Duration = Duration::from_secs(2);
/// How many paths are in an answer
const MOST_PATHS: usize = 1000;

pub enum Input {
    Commands(Vec<Command>),
    /// The list of folders is another one.
    Changed,
    /// What a device lets us open, or nothing if nobody knows
    Shares(String, Option<Vec<Shared>>),
    Tell(Tell),
    End,
}

/// What does the work. None of this waits for anything.
pub trait Work {
    fn manage(&self, what: Do);
    fn set_online(&self, all: Vec<Online>);
    /// The password of an encrypted copy, by the folder and the device
    fn password(&self, folder: &str, device: &str) -> Option<String>;
    /// Delete an encrypted copy of someone else.
    fn delete(&self, path: PathBuf);
}

/// What an object stands for
#[derive(Debug, Clone, PartialEq)]
enum What {
    Mine(String),
    Kept(String),
    /// It is on this device, and isn't kept here.
    Afar(String, Shared),
    Hosted(String),
}

struct Task {
    since: Instant,
    props: Option<Vec<Prop>>,
}

pub struct Service<W: Work> {
    out: SharedOut,
    work: W,
    folders: Arc<Folders>,
    /// The shares of others that people have heard of
    told_file: PathBuf,
    told: BTreeSet<String>,
    tree: ObjectTree,
    /// When something about devices has changed that the others don't know yet
    changed: Option<Instant>,
    devices: Vec<Known>,
    shares: BTreeMap<String, Vec<Shared>>,
    seen: BTreeMap<String, Seen>,
    is_metered: bool,
    /// By their objects
    whats: BTreeMap<String, What>,
    shown: BTreeMap<String, Vec<Prop>>,
    tasks: BTreeMap<String, Task>,
    /// Questions about encrypted copies: the device and the folder
    questions: BTreeMap<String, (String, String)>,
    /// Folders from which many files were deleted, and since when
    vanished: BTreeMap<String, u64>,
    copies: Copies,
    /// When the copies here were last deleted, as this device was signed out
    left: Option<Instant>,
    next: u64,
}

fn id_of(object: &str) -> &str {
    object.rsplit(':').next().unwrap_or_default()
}

type Result = std::result::Result<Vec<Prop>, String>;

impl<W: Work> Service<W> {
    pub fn new(
        out: SharedOut,
        work: W,
        folders: Arc<Folders>,
        told_file: PathBuf,
        copies: Copies,
    ) -> Self {
        out.batch(|em| {
            let all = [
                "linked-device",
                "linked-person",
                "link-account",
                "group-member",
                "network",
            ];
            em.observe_many(&all)?;
            em.upsert("folders", MAIN, &[] as &[Prop])
        });
        let told = fs::read_to_string(&told_file).unwrap_or_default();
        let mut new = Self {
            out,
            work,
            folders,
            told_file,
            told: told.lines().map(str::to_owned).collect(),
            tree: ObjectTree::new(),
            changed: None,
            devices: Vec::new(),
            shares: BTreeMap::new(),
            seen: BTreeMap::new(),
            is_metered: false,
            whats: BTreeMap::new(),
            shown: BTreeMap::new(),
            tasks: BTreeMap::new(),
            questions: BTreeMap::new(),
            vanished: BTreeMap::new(),
            copies,
            left: None,
            next: 0,
        };
        new.show();
        new
    }

    pub fn hear(&mut self, input: Input, now: Instant) {
        match input {
            Input::Commands(commands) => {
                for command in commands {
                    self.command(command, now);
                }
            }
            Input::Changed => {
                // Whoever takes a copy out of the file has an ordinary folder.
                if !self.is_signed_out() && self.left.is_none() {
                    let kept = self.folders.all().kept;
                    self.copies.retain(|id| kept.iter().any(|k| k.id == id));
                }
                self.show();
            }
            Input::Shares(device, all) => {
                self.work.manage(Do::Shares(device.clone(), all.clone()));
                match all {
                    Some(all) => {
                        self.tell_shares(&device, &all);
                        self.shares.insert(device, all);
                    }
                    None => drop(self.shares.remove(&device)),
                }
                self.show();
            }
            Input::Tell(Tell::Seen(seen)) => {
                self.seen = seen;
                self.show();
                self.show_tasks(now);
            }
            Input::Tell(Tell::Asked(peer, wish)) => self.asked(&peer, &wish),
            Input::Tell(Tell::Vanished(folder, count, since)) => {
                self.tell_vanished(&folder, count, since);
            }
            Input::Tell(Tell::Restored(folder, result)) => {
                let name = self.name_of(&folder);
                let (title, text) = match result {
                    Ok(count) => (
                        tr!("Files Restored"),
                        trn!(
                            "{count} file came back to “{folder}”.",
                            "{count} files came back to “{folder}”.",
                            count,
                            folder = name
                        ),
                    ),
                    Err(e) => (
                        tr!("The files couldn’t be restored"),
                        tr!(
                            "They are still in the folder “.stversions” in “{folder}”: {error}",
                            folder = name,
                            error = line(&e, 200)
                        ),
                    ),
                };
                self.note(&format!("restored-{folder}"), title, &text, &[]);
            }
            Input::Tell(Tell::Left(gone)) => {
                self.copies.retain(|id| !gone.iter().any(|g| g == id));
            }
            Input::End => {}
        }
    }

    pub fn tick(&mut self, now: Instant) {
        if self.is_signed_out() {
            return self.leave(now);
        }
        self.left = None;
        self.settle(now);
        self.show_tasks(now);
    }

    fn command(&mut self, command: Command, now: Instant) {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                self.out
                    .batch(|em| em.ack(kind, seq, &[val("handled", "true")]));
                self.event(kind, id_of(&id), &props);
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let is_ours = targets.iter().any(|t| id_of(t) == MAIN);
                let answer = match is_ours {
                    true => self.request(kind.as_str(), &props),
                    false => Err(tr!("There is no such folder.").into()),
                };
                let answer =
                    answer.unwrap_or_else(|why| vec![val("error", "failed"), val("text", why)]);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            other @ (Command::Upsert { .. } | Command::Patch { .. } | Command::Destroy { .. }) => {
                self.tree.apply(&[other], str::to_owned, |_, _| ());
                self.changed.get_or_insert(now);
                let is_metered = is_metered(&self.tree);
                if is_metered != self.is_metered {
                    self.is_metered = is_metered;
                    self.work.manage(Do::Metered(is_metered));
                }
            }
            _ => {}
        }
    }

    /// Whether an own device has signed this one out, as it was lost. Only `byo-devices` can know that, and has to say both.
    /// If it isn't there, or there is no account for any other reason, nothing is deleted.
    fn is_signed_out(&self) -> bool {
        let all = self.tree.objects_of_type("link-account");
        let mut all = all.into_iter().filter(|a| a.id.starts_with("devices:"));
        let (one, more) = (all.next(), all.next());
        one.is_some_and(|a| text(a, "state") == "removed" && is(a, "signed-out")) && more.is_none()
    }

    /// Delete all that was synchronized. If a disk isn't there, it is tried again.
    fn leave(&mut self, now: Instant) {
        let is_due = |left: Instant| !self.copies.is_empty() && now.duration_since(left) >= AGAIN;
        if !self.left.is_none_or(is_due) {
            return;
        }
        self.left = Some(now);
        self.changed = None;
        self.devices.clear();
        self.shares.clear();
        self.told.clear();
        let _ = fs::remove_file(&self.told_file);
        self.work.set_online(Vec::new());
        self.work.manage(Do::Leave(self.copies.all()));
        self.show();
        self.show_tasks(now);
    }

    // -- Devices --------------------------------------------------------------------------------------

    /// Tell the others which devices, people and groups there are, once nothing more comes.
    fn settle(&mut self, now: Instant) {
        let Some(since) = self.changed else {
            return;
        };
        let people = self.tree.objects_of_type("linked-person").into_iter();
        let people: HashMap<String, String> = people
            .map(|p| (id_of(&p.id).to_owned(), line(text(p, "name"), 60)))
            .collect();
        let (mut all, mut online) = (Vec::new(), Vec::new());
        for device in self.tree.objects_of_type("linked-device") {
            if is(device, "this") {
                continue;
            }
            let person = id_of(text(device, "person")).to_owned();
            let peer = Peer {
                device: id_of(&device.id).to_owned(),
                name: line(text(device, "name"), 60),
                person_name: people.get(&person).cloned().unwrap_or_default(),
                person,
                own: is(device, "own"),
                ..Peer::default()
            };
            let is_online = text(device, "state") == "online";
            if is_online {
                online.push(Online {
                    id: peer.device.clone(),
                    name: peer.name.clone(),
                    latency: text(device, "rtt").parse().ok(),
                });
            }
            all.push(Known { peer, is_online });
        }
        if all.is_empty() {
            // `byo-devices` has ended. What was decided still counts, but nobody can be reached.
            if now.duration_since(since) >= GONE {
                self.changed = None;
                self.work.set_online(online);
                self.devices.iter_mut().for_each(|d| d.is_online = false);
                if !self.devices.is_empty() {
                    self.work.manage(Do::Devices(self.devices.clone()));
                }
            }
            return;
        }
        // The first ones count at once if they are only online or not.
        let is_same = |k: &Known| self.devices.iter().any(|d| d.peer == k.peer);
        let is_harmless = all.len() == self.devices.len() && all.iter().all(is_same);
        if !is_harmless && now.duration_since(since) < SETTLE {
            return;
        }
        self.changed = None;
        self.folders.set_groups(self.groups());
        self.work.set_online(online);
        if all != self.devices {
            self.devices.clone_from(&all);
            self.work.manage(Do::Devices(all));
        }
        self.show();
    }

    /// In which groups everyone is, and as what
    fn groups(&self) -> Groups {
        let mut groups = Groups::new();
        for person in self.tree.objects_of_type("linked-person") {
            let lists = text(person, "groups").split([',', ' ', '\n']);
            let lists = lists.map(id_of).filter(|g| !g.is_empty());
            let lists = lists.map(|g| (g.to_owned(), String::new()));
            groups
                .entry(id_of(&person.id).to_owned())
                .or_default()
                .extend(lists);
        }
        for member in self.tree.objects_of_type("group-member") {
            // Nobody is one before they have accepted that.
            if text(member, "state") != "member" {
                continue;
            }
            let group = id_of(text(member, "group")).to_owned();
            let its = groups
                .entry(id_of(text(member, "person")).to_owned())
                .or_default();
            // The role counts, not that `byo-devices` may also list the group.
            its.retain(|(g, _)| *g != group);
            its.push((group, text(member, "role").to_owned()));
        }
        groups
    }

    fn device(&self, id: &str) -> Option<&Peer> {
        let mut all = self.devices.iter();
        all.find(|d| d.peer.device == id).map(|d| &d.peer)
    }

    // -- Objects --------------------------------------------------------------------------------------

    fn name_of(&self, folder: &str) -> String {
        let all = self.folders.all();
        let mine = all.folders.iter().map(|f| (&f.id, &f.name));
        let kept = all.kept.iter().map(|k| (&k.id, &k.name));
        let mut both = mine.chain(kept);
        both.find(|(id, _)| *id == folder)
            .map_or_else(String::new, |(_, name)| line(name, 60))
    }

    fn state_of(&self, id: &str, props: &mut Vec<Prop>) {
        let Some(seen) = self.seen.get(id) else {
            // Others open it from here, and nobody keeps it.
            props.push(val("state", "shared"));
            return;
        };
        props.push(val("state", seen.state.word()));
        props.push(val("text", &*seen.text));
        props.push(val("items", seen.status.files.to_string()));
        props.push(val("bytes", seen.status.bytes.to_string()));
        if !seen.conflicts.is_empty() {
            props.push(val("conflicts", seen.conflicts.len().to_string()));
        }
        if !seen.left_out.is_empty() {
            props.push(val("left-out", seen.left_out.len().to_string()));
        }
        if is_large(seen) {
            props.push(flag("large"));
        }
    }

    /// Say what is different.
    fn show(&mut self) {
        let mut new: BTreeMap<String, (What, Vec<Prop>)> = BTreeMap::new();
        let all = self.folders.all();
        for folder in &all.folders {
            let with = folder
                .with
                .iter()
                .map(|w| format!("{}={}", w.to, w.may.word()));
            let with: Vec<String> = with.collect();
            let mut props = vec![
                val("kind", "mine"),
                val("name", &*folder.name),
                val("path", folder.path.to_string_lossy()),
                val("with", with.join("\n")),
            ];
            if !folder.stored.is_empty() {
                props.push(val("stored", folder.stored.join("\n")));
            }
            props.extend(folder.paused.then(|| flag("paused")));
            props.extend(folder.repositories.then(|| flag("repositories")));
            self.state_of(&folder.id, &mut props);
            new.insert(
                format!("f-{}", folder.id),
                (What::Mine(folder.id.clone()), props),
            );
        }
        for kept in &all.kept {
            let mut props = vec![
                val("kind", "kept"),
                val("name", &*kept.name),
                val("path", kept.path.to_string_lossy()),
                val("device", &*kept.from),
                val("may", kept.may.word()),
            ];
            if let Some(peer) = self.device(&kept.from) {
                props.push(val("person", &*peer.person));
            }
            props.extend(kept.paused.then(|| flag("paused")));
            self.state_of(&kept.id, &mut props);
            new.insert(
                format!("k-{}", kept.id),
                (What::Kept(kept.id.clone()), props),
            );
        }
        for (device, shares) in &self.shares {
            for shared in shares {
                if all
                    .kept
                    .iter()
                    .any(|k| k.id == shared.id && k.from == *device)
                {
                    continue;
                }
                let mut props = vec![
                    val("kind", "afar"),
                    val("name", &*shared.name),
                    val("place", place_of(device, &shared.name)),
                    val("device", &**device),
                    val("may", shared.may.word()),
                    val("state", "shared"),
                ];
                if let Some(peer) = self.device(device) {
                    props.push(val("person", &*peer.person));
                }
                props.extend(shared.keep.then(|| flag("keepable")));
                let what = What::Afar(device.clone(), shared.clone());
                new.insert(
                    format!("a-{}", key_of(&[device, &shared.id])),
                    (what, props),
                );
            }
        }
        for hosted in &all.hosted {
            let mut props = vec![
                val("kind", "hosted"),
                val(
                    "name",
                    tr!("Encrypted copy for {name}", name = line(&hosted.name, 60)),
                ),
                val("device", &*hosted.from),
                val("quota", hosted.quota.to_string()),
            ];
            self.state_of(&hosted.id, &mut props);
            new.insert(
                format!("h-{}", hosted.id),
                (What::Hosted(hosted.id.clone()), props),
            );
        }
        self.out.batch(|em| {
            for id in self.shown.keys().filter(|id| !new.contains_key(*id)) {
                em.destroy("shared-folder", id)?;
            }
            for (id, (_, props)) in &new {
                if self.shown.get(id) != Some(props) {
                    em.upsert("shared-folder", id, props)?;
                }
            }
            Ok(())
        });
        self.whats = new
            .iter()
            .map(|(id, (what, _))| (id.clone(), what.clone()))
            .collect();
        self.shown = new
            .into_iter()
            .map(|(id, (_, props))| (id, props))
            .collect();
    }

    fn show_tasks(&mut self, now: Instant) {
        let is_active = |seen: &Seen| seen.state == State::Active;
        let over: Vec<String> = self
            .tasks
            .keys()
            .filter(|id| !self.seen.get(*id).is_some_and(is_active))
            .cloned()
            .collect();
        for id in over {
            if self.tasks.remove(&id).is_some_and(|t| t.props.is_some()) {
                self.out
                    .batch(|em| em.destroy("task", &format!("sync-{id}")));
            }
        }
        let active = self.seen.iter().filter(|(_, seen)| is_active(seen));
        let active: Vec<_> = active
            .map(|(id, seen)| (id.clone(), seen.clone()))
            .collect();
        for (id, seen) in active {
            let name = self.name_of(&id);
            let task = self.tasks.entry(id.clone()).or_insert(Task {
                since: now,
                props: None,
            });
            if now.duration_since(task.since) < MOMENT || name.is_empty() {
                continue;
            }
            let total = seen.status.bytes;
            let props = vec![
                val("title", tr!("Updating “{name}”", name)),
                val("status", seen.text),
                val(
                    "done",
                    total.saturating_sub(seen.status.need_bytes).to_string(),
                ),
                val("total", total.to_string()),
                val("unit", "bytes"),
                val("state", "running"),
                val("can", "pause"),
                val(
                    "icon",
                    "sf:arrow.triangle.2.circlepath.circle fd:folder-sync",
                ),
            ];
            if task.props.as_ref() != Some(&props) {
                self.out
                    .batch(|em| em.upsert("task", &format!("sync-{id}"), &props));
                task.props = Some(props);
            }
        }
    }

    // -- Requests -------------------------------------------------------------------------------------

    fn request(&mut self, kind: &str, props: &[Prop]) -> Result {
        if kind == "share" {
            let to = get(props, "to").unwrap_or_default().to_owned();
            let may = get(props, "may").unwrap_or("view");
            let may = May::of(may).ok_or(tr!("This isn’t something that people may do."))?;
            let path = Path::new(get(props, "path").unwrap_or_default());
            if !path.is_absolute() {
                return Err(tr!("This folder isn’t on this computer.").into());
            }
            let id = self
                .folders
                .share(path, get(props, "name"), With { to, may })?;
            self.show();
            return Ok(vec![val("folder", format!("folders:f-{id}"))]);
        }
        let object = id_of(get(props, "folder").unwrap_or_default()).to_owned();
        let what = self.whats.get(&object).cloned();
        let what = what.ok_or(tr!("This folder isn’t shared any more."))?;
        let on = get(props, "on") != Some("false");
        let device = id_of(get(props, "device").unwrap_or_default()).to_owned();
        match (kind, &what) {
            ("unshare", What::Mine(id)) => self.folders.unshare(id, get(props, "to"))?,
            ("keep", What::Afar(from, shared)) => {
                let id = self.keep(from, shared, get(props, "path"))?;
                self.show();
                return Ok(vec![val("folder", format!("folders:k-{id}"))]);
            }
            // The files stay. Whoever doesn't want them any more can delete them as always.
            ("release", What::Kept(id)) => {
                self.folders
                    .change(|all| all.kept.retain(|k| k.id != *id))?;
                // It is an ordinary folder from now on.
                self.copies.retain(|copy| copy != id.as_str());
            }
            ("release", What::Hosted(id)) => {
                let all = self.folders.all();
                let path = all.hosted.into_iter().find(|h| h.id == *id).map(|h| h.path);
                self.folders
                    .change(|all| all.hosted.retain(|h| h.id != *id))?;
                if let Some(path) = path {
                    self.work.delete(path);
                }
            }
            ("pause", What::Mine(id) | What::Kept(id)) => self.pause(id, on)?,
            ("repositories", What::Mine(id)) => self.folders.change(|all| {
                for folder in all.folders.iter_mut().filter(|f| f.id == *id) {
                    folder.repositories = on;
                }
            })?,
            ("store", What::Mine(id)) => {
                let peer = self
                    .device(&device)
                    .ok_or(tr!("This device isn’t linked any more."))?;
                if peer.own {
                    return Err(tr!("Your own devices can keep the folder itself.").into());
                }
                self.folders.change(|all| {
                    for folder in all.folders.iter_mut().filter(|f| f.id == *id) {
                        if !folder.stored.contains(&device) {
                            folder.stored.push(device.clone());
                        }
                    }
                })?;
            }
            ("unstore", What::Mine(id)) => self.folders.change(|all| {
                for folder in all.folders.iter_mut().filter(|f| f.id == *id) {
                    folder.stored.retain(|d| *d != device);
                }
            })?,
            ("recovery", What::Mine(id)) => {
                let password = self.work.password(id, &device);
                let password =
                    password.ok_or(tr!("There is no encrypted copy on this device yet."))?;
                let name = self
                    .device(&device)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                let text = sheet(&self.name_of(id), &name, id, &password);
                return Ok(vec![flag("secret"), val("text", text)]);
            }
            ("conflicts", What::Mine(id) | What::Kept(id)) => {
                let seen = self
                    .seen
                    .get(id)
                    .map(|s| &s.conflicts[..])
                    .unwrap_or_default();
                return Ok(vec![val("paths", self.below(id, seen))]);
            }
            ("left-out", What::Mine(id) | What::Kept(id)) => {
                let seen = self
                    .seen
                    .get(id)
                    .map(|s| &s.left_out[..])
                    .unwrap_or_default();
                return Ok(vec![val("paths", self.below(id, seen))]);
            }
            _ => return Err(tr!("This isn’t possible with this folder.").into()),
        }
        self.show();
        Ok(Vec::new())
    }

    /// Full paths of things in a folder
    fn below(&self, id: &str, paths: &[String]) -> String {
        let all = self.folders.all();
        let mine = all.folders.iter().find(|f| f.id == id).map(|f| &f.path);
        let kept = all.kept.iter().find(|k| k.id == id).map(|k| &k.path);
        let Some(root) = mine.or(kept) else {
            return String::new();
        };
        let all = paths.iter().take(MOST_PATHS);
        let all = all.map(|p| root.join(p).to_string_lossy().into_owned());
        all.collect::<Vec<_>>().join("\n")
    }

    fn pause(&self, id: &str, is_paused: bool) -> std::result::Result<(), String> {
        self.folders.change(|all| {
            let mine = all.folders.iter_mut().filter(|f| f.id == id);
            mine.for_each(|f| f.paused = is_paused);
            let kept = all.kept.iter_mut().filter(|k| k.id == id);
            kept.for_each(|k| k.paused = is_paused);
        })
    }

    fn keep(
        &mut self,
        from: &str,
        shared: &Shared,
        path: Option<&str>,
    ) -> std::result::Result<String, String> {
        if !shared.keep {
            return Err(tr!("This folder can only be opened from afar.").into());
        }
        let all = self.folders.all();
        let mut ids = all
            .folders
            .iter()
            .map(|f| &f.id)
            .chain(all.kept.iter().map(|k| &k.id));
        if ids.any(|id| *id == shared.id) {
            return Err(tr!("This folder is on this device already.").into());
        }
        let peer = self
            .device(from)
            .ok_or(tr!("This device isn’t linked any more."))?;
        let failed = |e: std::io::Error| tr!("The folder can’t be made: {error}.", error = e);
        let path = match path {
            Some(path) if Path::new(path).is_absolute() => {
                fs::create_dir_all(path).map_err(failed)?;
                PathBuf::from(path)
            }
            Some(_) => return Err(tr!("This folder isn’t on this computer.").into()),
            None => {
                let synced = self.folders.home().join("Synced");
                fs::create_dir_all(&synced).map_err(failed)?;
                let path = byo_kit::files::free(&synced, &shared.name);
                fs::create_dir(&path).map_err(failed)?;
                path
            }
        };
        // What is in it already would be mixed up with what comes, and sent to all others.
        let mut entries = fs::read_dir(&path).map_err(failed)?;
        if entries.next().is_some() {
            return Err(
                tr!("There is something in this folder already. Choose an empty one.").into(),
            );
        }
        let path = self.folders.check_new(&path)?;
        let kept = Kept {
            id: shared.id.clone(),
            name: shared.name.clone(),
            path,
            from: from.to_owned(),
            own: peer.own,
            may: shared.may,
            which: None,
            paused: false,
        };
        let path = kept.path.clone();
        self.folders.change(|all| all.kept.push(kept))?;
        self.copies.add(&shared.id, &path);
        Ok(shared.id.clone())
    }

    // -- What people are told and asked ---------------------------------------------------------------

    /// Someone else has shared something new.
    fn tell_shares(&mut self, device: &str, all: &[Shared]) {
        let Some(peer) = self.device(device).filter(|p| !p.own).cloned() else {
            return;
        };
        let new: Vec<(String, &Shared)> = all
            .iter()
            .map(|s| (key_of(&[device, &s.id]), s))
            .filter(|(key, _)| !self.told.contains(key))
            .collect();
        if new.is_empty() {
            return;
        }
        self.told.extend(new.iter().map(|(key, _)| key.clone()));
        let told: Vec<&str> = self.told.iter().map(String::as_str).collect();
        if let Err(e) = byo_kit::files::store(&self.told_file, told.join("\n")) {
            tracing::warn!("can't remember what is shared: {e}");
        }
        let who = match &*peer.person_name {
            "" => peer.name,
            name => name.to_owned(),
        };
        match &new[..] {
            [(key, shared)] => {
                let title = tr!(
                    "{name} shared “{folder}” with you",
                    name = who,
                    folder = line(&shared.name, 60)
                );
                let what = match shared.may {
                    May::Change => tr!("You can open and change it."),
                    May::Add => tr!("You can open it and add files."),
                    _ => tr!("You can open it."),
                };
                let mut actions = vec![("show", tr!("Show in Files"))];
                actions.extend(shared.keep.then_some(("keep", tr!("Keep on This Device"))));
                self.note(&format!("a-{key}"), &title, what, &actions);
            }
            some => {
                let title = trn!(
                    "{name} shared {count} folder with you",
                    "{name} shared {count} folders with you",
                    some.len(),
                    name = who
                );
                let names: Vec<String> = some.iter().map(|(_, s)| line(&s.name, 60)).collect();
                self.note(
                    &format!("many-{}", key_of(&[device])),
                    &title,
                    &byo_kit::formats::names(&names, 5),
                    &[],
                );
            }
        }
    }

    fn tell_vanished(&mut self, folder: &str, count: u64, since: u64) {
        self.vanished.insert(folder.to_owned(), since);
        let title = trn!(
            "{count} file was deleted from “{folder}”",
            "{count} files were deleted from “{folder}”",
            count,
            folder = self.name_of(folder)
        );
        let text = tr!("Someone deleted them on another device. They can be restored for 30 days.");
        self.note(
            &format!("gone-{folder}"),
            &title,
            text,
            &[("restore", tr!("Restore"))],
        );
    }

    fn asked(&mut self, peer: &Peer, wish: &Wish) {
        let key = key_of(&[&peer.device, &wish.folder]);
        let who = match &*peer.person_name {
            "" => &peer.name[..],
            name => name,
        };
        let (title, text) = question(who, wish);
        self.questions
            .insert(key.clone(), (peer.device.clone(), wish.folder.clone()));
        self.out.page(|page| {
            Alert::new(&title)
                .text(&text)
                .button("accept", tr!("Allow"))
                .button("cancel", tr!("Don’t Allow"))
                .with("only-people", "true")
                .put(&format!("host-{key}"), page);
        });
    }

    fn note(&mut self, name: &str, title: &str, body: &str, actions: &[(&str, &str)]) {
        let props = [
            val("app", tr!("Shared Folders")),
            val("icon", "sf:folder.badge.person.crop fd:folder-publicshare"),
            val("summary", title),
            val("body", body),
            val("category", "folder.shared"),
        ];
        self.out.batch(|em| {
            em.upsert_with("notification", &format!("note-{name}"), &props, |em| {
                for (action, label) in actions {
                    em.upsert(
                        "action",
                        &format!("{action}-{name}"),
                        &[val("label", *label)],
                    )?;
                }
                Ok(())
            })
        });
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) {
        let Some((what, name)) = id.split_once('-') else {
            return;
        };
        match (kind, what) {
            ("press" | "close", "host") => {
                let Some((device, folder)) = self.questions.remove(name) else {
                    return;
                };
                self.out.batch(|em| em.destroy("alert", id));
                let is_yes = kind == "press" && Answer::of(props).button == "accept";
                self.work.manage(Do::Host(device, folder, is_yes));
            }
            ("pause", "sync") => {
                if let Err(e) = self.pause(name, true) {
                    self.note("pause", tr!("The folder couldn’t be paused"), &e, &[]);
                }
            }
            ("close" | "activate", "note") => self.close_note(name),
            ("activate", "restore") => {
                self.close_note(name);
                let folder = name.strip_prefix("gone-").unwrap_or_default();
                if let Some(since) = self.vanished.remove(folder) {
                    self.work.manage(Do::Restore(folder.to_owned(), since));
                }
            }
            ("activate", "show" | "keep") => {
                self.close_note(name);
                let found = self.whats.get(name).cloned();
                let Some(What::Afar(device, shared)) = found else {
                    return;
                };
                let kept = (what == "keep").then(|| self.keep(&device, &shared, None));
                match kept {
                    Some(Err(e)) => {
                        self.note("keep", tr!("The folder can’t be kept here"), &e, &[])
                    }
                    Some(Ok(_)) => self.show(),
                    None => {
                        let mut asked = opening::asked_by(props);
                        asked.push(val("paths", place_of(&device, &shared.name)));
                        self.next += 1;
                        let seq = (1 << 40) + self.next;
                        self.out
                            .batch(|em| em.request("launch", seq, "apps:byo-explorer", &asked));
                    }
                }
            }
            _ => {}
        }
    }

    fn close_note(&self, name: &str) {
        self.out
            .batch(|em| em.destroy("notification", &format!("note-{name}")));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use byo::parser::parse;

    use super::*;
    use crate::tests::Folder;

    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<Vec<String>>>);

    impl Work for Fake {
        fn manage(&self, what: Do) {
            let text = match what {
                Do::Devices(all) => format!("devices {}", all.len()),
                Do::Host(device, _, is_yes) => format!("host {device} {is_yes}"),
                Do::Restore(folder, since) => format!("restore {folder} {since}"),
                Do::Leave(copies) => format!("leave {}", copies.len()),
                _ => return,
            };
            self.0.borrow_mut().push(text);
        }

        fn set_online(&self, all: Vec<Online>) {
            self.0.borrow_mut().push(format!("online {}", all.len()));
        }

        fn password(&self, _: &str, device: &str) -> Option<String> {
            (device == "anas").then(|| "0123456789abcdef".into())
        }

        fn delete(&self, _: PathBuf) {}
    }

    struct Test {
        service: Service<Fake>,
        folder: Folder,
        folders: Arc<Folders>,
        log: Fake,
        take: Box<dyn Fn() -> String>,
        now: Instant,
    }

    impl Test {
        fn new() -> Self {
            let folder = Folder::new("service");
            let home = folder
                .at("home/Photos/x")
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .to_owned();
            let folders = Arc::new(Folders::open(folder.at("folders.toml"), home));
            let (out, take) = byo_kit::out::test_out();
            let log = Fake::default();
            let told = folder.at("told");
            let copies = Copies::open(folder.at("copies.json"));
            let mut test = Self {
                service: Service::new(out, log.clone(), folders.clone(), told, copies),
                folder,
                folders,
                log,
                take: Box::new(take),
                now: Instant::now(),
            };
            test.say(
                "+linked-device devices:office name=Office own state=online \
                 +linked-device devices:here name=Here own this state=online \
                 +linked-device devices:anas name=\"Ana’s laptop\" person=devices:ana state=online \
                 +linked-person devices:ana name=Ana groups=friends \
                 +group-member devices:m1 group=devices:g1 person=devices:ana role=child state=member \
                 +group-member devices:m2 group=devices:g2 person=devices:ana role=adult state=invited",
            );
            test.now += Duration::from_secs(3);
            test.service.tick(test.now);
            test
        }

        fn say(&mut self, commands: &str) -> String {
            let commands = parse(commands).unwrap();
            self.service.hear(Input::Commands(commands), self.now);
            (self.take)()
        }

        fn hear(&mut self, input: Input) -> String {
            self.service.hear(input, self.now);
            (self.take)()
        }

        fn photos(&self) -> String {
            self.folder
                .0
                .join("home/Photos")
                .to_string_lossy()
                .into_owned()
        }
    }

    fn shared(name: &str, keep: bool) -> Shared {
        Shared {
            id: byo_transfer::door::new_id(),
            name: name.into(),
            may: May::Change,
            keep,
        }
    }

    fn object_in(out: &str, prefix: &str) -> String {
        let from = out
            .find(prefix)
            .unwrap_or_else(|| panic!("no {prefix} in {out}"));
        let rest = &out[from..];
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'));
        rest[..end.unwrap_or(rest.len())].to_owned()
    }

    #[test]
    fn devices_and_groups() {
        let test = Test::new();
        assert_eq!(*test.log.0.borrow(), ["online 2", "devices 2"]);
        let groups = test.service.groups();
        let mut its = groups["ana"].clone();
        its.sort();
        assert_eq!(
            its,
            [
                ("friends".into(), String::new()),
                ("g1".into(), "child".into())
            ]
        );
    }

    #[test]
    fn a_short_absence_changes_nothing() {
        let mut test = Test::new();
        test.log.0.borrow_mut().clear();
        test.say("-linked-device devices:office -linked-device devices:anas");
        test.now += Duration::from_secs(10);
        test.service.tick(test.now);
        assert!(test.log.0.borrow().is_empty());
        test.now += Duration::from_secs(30);
        test.service.tick(test.now);
        assert_eq!(*test.log.0.borrow(), ["online 0", "devices 2"]);
    }

    #[test]
    fn sharing() {
        let mut test = Test::new();
        let path = test.photos();
        let out = test.say(&format!(
            "?share 1 folders:folders path=\"{path}\" to=person:ana may=change"
        ));
        assert!(
            out.contains("+shared-folder f-") && out.contains("person:ana=change"),
            "{out}"
        );
        let id = object_in(&out, "f-");
        for wrong in [
            format!("?share 2 folders:folders path=\"{path}\" to=everyone may=change"),
            format!("?share 2 folders:folders path=\"{path}\" to=person:ana may=all"),
            "?share 2 folders:folders path=Photos to=person:ana".into(),
            "?share 2 folders:folders path=/ to=person:ana".into(),
            "?keep 2 folders:folders folder=f-no".into(),
            format!("?keep 2 folders:folders folder={id}"),
            format!("?store 2 folders:folders folder={id} device=devices:office"),
            format!("?recovery 2 folders:folders folder={id} device=devices:office"),
        ] {
            let out = test.say(&wrong);
            assert!(
                out.contains("error=failed") && out.contains("text="),
                "{wrong}: {out}"
            );
        }
        test.say(&format!("?pause 3 folders:folders folder=folders:{id}"));
        assert!(test.folders.all().folders[0].paused);
        let out = test.say(&format!(
            "?recovery 4 folders:folders folder={id} device=devices:anas"
        ));
        assert!(
            out.contains("secret") && out.contains("01234567 89abcdef"),
            "{out}"
        );
        let out = test.say(&format!("?unshare 5 folders:folders folder={id}"));
        assert!(out.contains("-shared-folder f-"), "{out}");
    }

    #[test]
    fn keeping() {
        let mut test = Test::new();
        let (one, two) = (shared("Trip", true), shared("Work", false));
        let out = test.hear(Input::Shares("anas".into(), Some(vec![one.clone()])));
        assert!(
            out.contains("Ana shared “Trip” with you") && out.contains("kind=afar"),
            "{out}"
        );
        let id = object_in(&out, "a-");
        // Only once
        let both = vec![one.clone(), two];
        let out = test.hear(Input::Shares("anas".into(), Some(both.clone())));
        assert!(
            !out.contains("“Trip” with you") && out.contains("“Work” with you"),
            "{out}"
        );
        let out = test.say(&format!("!activate 1 folders:show-{id}"));
        assert!(
            out.contains("?launch") && out.contains("shared://"),
            "{out}"
        );
        let out = test.say(&format!("?keep 1 folders:folders folder={id}"));
        assert!(
            out.contains("+shared-folder k-") && out.contains("-shared-folder a-"),
            "{out}"
        );
        let kept = test.folders.all().kept[0].clone();
        assert!(kept.path.ends_with("home/Synced/Trip") && kept.path.is_dir() && !kept.own);
        let work = key_of(&["anas", &both[1].id]);
        let out = test.say(&format!("?keep 2 folders:folders folder=a-{work}"));
        assert!(out.contains("only be opened from afar"), "{out}");
        // The files stay.
        fs::write(kept.path.join("a"), "a").unwrap();
        let out = test.say(&format!("?release 3 folders:folders folder=k-{}", kept.id));
        assert!(out.contains("-shared-folder k-"), "{out}");
        assert!(kept.path.join("a").exists());
        // Nothing is mixed with what is there already.
        let path = kept.path.to_string_lossy();
        let out = test.say(&format!(
            "?keep 4 folders:folders folder={id} path=\"{path}\""
        ));
        assert!(out.contains("Choose an empty one"), "{out}");
    }

    #[test]
    fn questions() {
        let mut test = Test::new();
        let peer = Peer {
            device: "anas".into(),
            person: "ana".into(),
            person_name: "Ana".into(),
            ..Peer::default()
        };
        let wish = Wish {
            folder: byo_transfer::door::new_id(),
            ..Wish::default()
        };
        let out = test.hear(Input::Tell(Tell::Asked(peer, wish)));
        assert!(
            out.contains("only-people") && out.contains("10.0 GB"),
            "{out}"
        );
        let id = object_in(&out, "host-");
        test.say(&format!("!press 1 folders:{id} button=accept"));
        test.say(&format!("!press 2 folders:{id} button=cancel"));
        test.hear(Input::Tell(Tell::Vanished("kabc".into(), 60, 7)));
        test.say("!activate 1 folders:restore-gone-kabc");
        let log = test.log.0.borrow();
        assert_eq!(log[2..], ["host anas true", "restore kabc 7"]);
    }

    #[test]
    fn signed_out() {
        let mut test = Test::new();
        let one = shared("Trip", true);
        let out = test.hear(Input::Shares("anas".into(), Some(vec![one.clone()])));
        let id = object_in(&out, "a-");
        test.say(&format!("?keep 1 folders:folders folder={id}"));
        test.hear(Input::Changed);
        test.log.0.borrow_mut().clear();
        let left = |test: &mut Test, commands: &str| {
            test.say(commands);
            test.service.tick(test.now);
            let log = test.log.0.borrow();
            log.iter().filter(|l| l.starts_with("leave")).count()
        };
        // Anything that isn't exactly that deletes nothing.
        for harmless in [
            "+link-account devices:account state=ready",
            "+link-account devices:account state=removed",
            "+link-account devices:account state=none",
            "+link-account devices:account state=ready signed-out",
            "-link-account devices:account",
            "+link-account other:account state=removed signed-out",
            "-link-account other:account -linked-device devices:office -linked-device devices:anas",
        ] {
            assert_eq!(left(&mut test, harmless), 0, "{harmless}");
        }
        let signed_out = "+link-account devices:account state=removed signed-out";
        assert_eq!(left(&mut test, signed_out), 1);
        assert_eq!(test.log.0.borrow().last().unwrap(), "leave 1");
        assert_eq!(left(&mut test, signed_out), 1);
        // The disk wasn't there.
        test.now += AGAIN;
        assert_eq!(left(&mut test, signed_out), 2);
        test.hear(Input::Tell(Tell::Left(vec![one.id])));
        test.now += AGAIN;
        assert_eq!(left(&mut test, signed_out), 2);
    }
}
