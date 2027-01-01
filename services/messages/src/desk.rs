//! What this is for other programs: objects, requests and notifications, see `MESSAGES.md`. Only this knows the threads.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::apps::Badge;
use byo_kit::objects::text;
use byo_kit::opening;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::flag_if;
use byo_kit::props::{get, has, number};
use byo_kit::{tr, trn};
use byo_peers::{Asker, Error};
use serde_json::{Value, json};

use crate::core::{self, Core};
use crate::door::{self, Dial, Job, Trip, lane};
use crate::files::{self, Files, Transfer, key};
use crate::id::line;
use crate::people;
use crate::store::{Message, Part};
use crate::wire::{Answer, Packet, Place, SERVICE};

const ALL: &str = "all";
const APP: &str = "org.byo.Chat";

/// How many messages one answer has, and about how long it can be
const USUAL: usize = 60;
const MOST: usize = 2000;
const LARGEST: usize = 4 * 1024 * 1024;
/// How much of the last message of a conversation, or of one that is answered, others see
const PREVIEW: usize = 160;
/// How many messages a notification has in it
const MOST_LINES: usize = 4;
/// What someone looks at has to be said again within this time, or else nobody does any more.
const LOOK: i64 = 60_000;
/// How often others hear that someone is writing
const WRITING_PACE: i64 = 4_000;
const HOUR: i64 = 3_600_000;

pub enum Input {
    Commands(Vec<Command>),
    /// From another device, and who wants the answer
    Packet(core::Sender, Packet, Sender<Answer>),
    /// What was in a letter, by its ID
    Letter(String, Result<Option<Packet>, Error>),
    Done(String, Job, Trip),
    End,
}

/// The way to one device
struct Lane {
    jobs: Sender<Job>,
    is_busy: bool,
    tries: u32,
    /// When to try again
    next: i64,
    /// It said that it is there, but couldn't be reached. Until then, letters go to its mailbox.
    lost_until: i64,
}

struct Settings {
    notifies: bool,
    /// Whether small pictures come by themselves
    downloads: bool,
}

type Answered = Result<Vec<Prop>, String>;
/// Starts the thread of a lane. Tests have none.
pub type Start = Box<dyn Fn(String, mpsc::Receiver<Job>)>;
/// Has a letter come in as [`Input::Letter`].
pub type Fetch = Box<dyn Fn(&str)>;

pub struct Desk {
    out: SharedOut,
    pub core: Core,
    asker: Asker,
    files: Box<dyn Files>,
    start: Start,
    fetch: Fetch,
    /// Letters that were asked for
    fetched: BTreeSet<String>,
    tree: ObjectTree,
    lanes: HashMap<String, Lane>,
    transfers: BTreeMap<(String, i64), Vec<Transfer>>,
    /// Files that someone wants, by message and number, and those that were asked for already
    wanted: BTreeSet<(String, i64)>,
    accepted: BTreeSet<String>,
    settings: Settings,
    /// What others know about conversations
    told: BTreeMap<String, Vec<Prop>>,
    badge: Badge,
    versions: HashMap<String, i64>,
    version: i64,
    unread: i64,
    /// Conversations that others have to hear about
    stale: BTreeSet<String>,
    /// Notifications, by conversation, with the messages in them
    shown: BTreeMap<String, Vec<String>>,
    look: Option<(String, i64)>,
    /// When others have heard that someone writes here
    said: HashMap<String, i64>,
    opener: Option<String>,
    tidied: i64,
}

fn bare(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

/// One value per line, for each of them
fn lines<T: AsRef<str>>(name: &str, all: impl IntoIterator<Item = T>) -> Prop {
    let line = |t: T| t.as_ref().replace(['\n', '\r'], " ");
    let all: Vec<_> = all.into_iter().map(line).collect();
    val(name, all.join("\n"))
}

/// How a message is written in one line
fn preview(message: &Message) -> String {
    let text = line(&message.text, PREVIEW);
    if message.is_gone {
        return tr!("Message deleted").into();
    }
    match &message.files[..] {
        _ if !text.is_empty() => text,
        [] => String::new(),
        [file] => file.name.clone(),
        all => trn!("{count} file", "{count} files", all.len()),
    }
}

/// How long to wait after so many failures, in milliseconds
fn pause(tries: u32) -> i64 {
    (5_000 << tries.min(8)).min(20 * 60_000)
}

impl Desk {
    pub fn new(
        out: SharedOut,
        core: Core,
        asker: Asker,
        files: Box<dyn Files>,
        (start, fetch): (Start, Fetch),
    ) -> Self {
        Self {
            out,
            core,
            asker,
            files,
            start,
            fetch,
            fetched: BTreeSet::new(),
            tree: ObjectTree::new(),
            lanes: HashMap::new(),
            transfers: BTreeMap::new(),
            wanted: BTreeSet::new(),
            accepted: BTreeSet::new(),
            settings: Settings {
                notifies: true,
                downloads: true,
            },
            told: BTreeMap::new(),
            badge: Badge::new("byo-chat"),
            versions: HashMap::new(),
            version: 0,
            unread: 0,
            stale: BTreeSet::new(),
            shown: BTreeMap::new(),
            look: None,
            said: HashMap::new(),
            opener: None,
            tidied: 0,
        }
    }

    /// The real one, with threads that bring what they have to `input`
    pub fn with_threads(out: SharedOut, core: Core, input: Sender<Input>) -> (Self, Asker) {
        let asker = door::asker(out.clone());
        let dial: Arc<dyn Dial> = Arc::new(asker.clone());
        let (letters, receiver) = mpsc::channel();
        let found = input.clone();
        door::fetch(asker.clone(), receiver, move |id, letter| {
            let _ = found.send(Input::Letter(id, letter));
        });
        let fetch: Fetch = Box::new(move |id| drop(letters.send(id.to_owned())));
        let start: Start = Box::new(move |device, jobs| {
            let input = input.clone();
            lane(dial.clone(), device, jobs, move |device, job, trip| {
                let _ = input.send(Input::Done(device.to_owned(), job, trip));
            });
        });
        let files = Box::new(asker.clone());
        let desk = Self::new(out, core, asker.clone(), files, (start, fetch));
        (desk, asker)
    }

    pub fn start(&mut self, now: i64) {
        byo_kit::formats::observe(&self.out);
        // After a restart, it is another version than before.
        self.version = now;
        self.out.batch(|em| {
            em.upsert(
                "messages",
                ALL,
                &[val("version", now.to_string()), val("unread", "0")],
            )?;
            for (key, default) in [
                ("receipts", "true"),
                ("writing", "true"),
                ("notify", "true"),
                ("download", "true"),
            ] {
                let props = [
                    val("domain", "chat"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", key, &props)?;
            }
            em.observe_many(&["opener", "transfer"])?;
            em.observe_many(&people::TYPES)
        });
        self.stale
            .extend(self.core.store.talks().unwrap_or_default());
    }

    // -- What others see ------------------------------------------------------------------------

    fn props_of(&self, talk: &str) -> Vec<Prop> {
        let core = &self.core;
        let (is_muted, is_pinned) = core.store.flags(talk).unwrap_or_default();
        let (unread, _) = core.store.unread(talk).unwrap_or_default();
        let last = core.store.last(talk).ok().flatten();
        let members = core.roster.members(talk);
        let version = self.versions.get(talk).copied().unwrap_or(self.version);
        let mut props = vec![
            val("title", core.title(talk)),
            lines("members", &members),
            lines("names", members.iter().map(|m| core.name(m))),
            val("unread", unread.to_string()),
            val("version", version.to_string()),
        ];
        match Place::of(talk) {
            Some(Place::Group(id)) => props.extend([val("kind", "group"), val("group", id)]),
            Some(Place::With(id)) => props.extend([val("kind", "person"), val("person", id)]),
            None => {}
        }
        flag_if(&mut props, "muted", is_muted);
        flag_if(&mut props, "pinned", is_pinned);
        flag_if(&mut props, "closed", !core.can_write(talk));
        let writing = core.who_writes(talk);
        if !writing.is_empty() {
            props.push(lines("writing", writing.iter().map(|p| core.name(p))));
        }
        match last {
            Some(last) => {
                props.push(val("time", (core.time_of(&last) / 1000).to_string()));
                props.push(val("last", preview(&last)));
                if last.author.is_empty() {
                    props.push(flag("last-own"));
                } else {
                    props.push(val("last-by", core.name(&last.author)));
                }
            }
            None => props.push(flag("empty")),
        }
        props
    }

    /// Tell others what is different.
    pub fn tell(&mut self, now: i64) {
        let changed = self.core.take_changed();
        self.stale.extend(changed);
        if self.stale.is_empty() {
            return;
        }
        self.version = now.max(self.version + 1);
        let stale = std::mem::take(&mut self.stale);
        let mut there: BTreeSet<_> = self.core.roster.talks().into_iter().collect();
        there.extend(self.core.store.talks().unwrap_or_default());
        let mut new = Vec::new();
        for talk in stale.iter().filter(|t| there.contains(*t)) {
            self.versions.insert(talk.clone(), self.version);
            new.push((talk.clone(), self.props_of(talk)));
        }
        let gone: Vec<_> = self
            .told
            .keys()
            .filter(|t| !there.contains(*t))
            .cloned()
            .collect();
        let unread = |props: &Vec<Prop>| {
            let is_muted = has(props, "muted");
            number(props, "unread").filter(|_| !is_muted).unwrap_or(0.0) as i64
        };
        self.out.batch(|em| {
            for talk in &gone {
                em.destroy("conversation", talk)?;
            }
            for (talk, props) in &new {
                em.upsert("conversation", talk, props)?;
            }
            Ok(())
        });
        self.told.retain(|talk, _| there.contains(talk));
        self.told.extend(new);
        self.unread = self.told.values().map(unread).sum();
        let props = [
            val("version", self.version.to_string()),
            val("unread", self.unread.to_string()),
        ];
        self.out.batch(|em| em.patch("messages", ALL, &props));
        self.badge.tell(self.unread.max(0) as usize, &self.out);
        self.forget_old_news(now);
    }

    // -- Requests -------------------------------------------------------------------------------

    fn request(&mut self, kind: &str, props: &[Prop], now: i64) -> Answered {
        let talk = bare(get(props, "conversation").unwrap_or_default()).to_owned();
        let id = get(props, "message").unwrap_or_default().to_owned();
        let on = get(props, "on") != Some("false");
        let nothing = |result: Result<(), String>| result.map(|()| Vec::new());
        match kind {
            "messages" => self.messages(&talk, props),
            "find" => self.find(&talk, props),
            "files" => self.all_files(&talk),
            "write" => self.write(&talk, props, now),
            "edit" => nothing(
                self.core
                    .edit(&id, get(props, "text").unwrap_or_default(), now),
            ),
            "delete" => nothing(self.core.delete(&id, now)),
            "react" => {
                let with = get(props, "with").unwrap_or_default();
                nothing(self.core.react(&id, with, !on, now))
            }
            "retry" => nothing(self.retry(&id, now)),
            "save" => nothing(self.save(&id, props)),
            "mark-read" => {
                if self.known(&talk)? {
                    self.mark_read(&talk, &id);
                }
                Ok(Vec::new())
            }
            "mute" | "pin" => {
                self.known(&talk)?;
                let flags = self.core.store.flags(&talk);
                let (muted, pinned) = flags.unwrap_or_default();
                let new = if kind == "mute" {
                    (on, pinned)
                } else {
                    (muted, on)
                };
                let done = self.core.store.set_flags(&talk, new);
                self.stale.insert(talk);
                done.map_err(|e| tr!("The conversation couldn’t be changed: {error}", error = e))?;
                Ok(Vec::new())
            }
            "look" => {
                self.look = match self.known(&talk) {
                    Ok(_) => Some((talk, now + LOOK)),
                    Err(_) => None,
                };
                self.forget_old_news(now);
                Ok(Vec::new())
            }
            "writing" => {
                self.say_writing(&talk, now);
                Ok(Vec::new())
            }
            _ => Err("unhandled".into()),
        }
    }

    /// Whether there is anything in a conversation. It is an error if there can't be one.
    fn known(&self, talk: &str) -> Result<bool, String> {
        let last = self.core.store.last(talk).ok().flatten();
        match last.is_some() || self.core.roster.talks().iter().any(|t| t == talk) {
            true => Ok(last.is_some()),
            false => Err(tr!("This conversation doesn’t exist.").into()),
        }
    }

    fn messages(&self, talk: &str, props: &[Prop]) -> Answered {
        self.known(talk)?;
        let id = |name| {
            get(props, name)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
        };
        let limit = number(props, "limit").map_or(USUAL, |l| l.clamp(1.0, MOST as f64) as usize);
        let (part, most) = match (id("before"), id("from")) {
            (Some(id), _) => (Part::Before(id), limit),
            (None, Some(id)) => (Part::From(id), MOST),
            (None, None) => (Part::Newest, limit),
        };
        let (all, mut is_more) = self.core.messages(talk, &part, most)?;
        // The newest ones count if there is too much.
        let (mut found, mut size) = (Vec::new(), 0);
        for message in all.iter().rev() {
            size += message.text.len() + 500;
            if size > LARGEST {
                is_more = true;
                break;
            }
            found.push(self.describe(message));
        }
        found.reverse();
        let mut answer = vec![val("messages", Value::Array(found).to_string())];
        flag_if(&mut answer, "more", is_more);
        if let Ok((count, Some(first))) = self.core.store.unread(talk) {
            answer.extend([val("unread", count.to_string()), val("first-unread", first)]);
        }
        Ok(answer)
    }

    fn describe(&self, message: &Message) -> Value {
        let core = &self.core;
        let mut found = json!({
            "id": message.id,
            "conversation": message.talk,
            "time": core.time_of(message) / 1000,
            "text": message.text,
        });
        let mut put = |name: &str, value: Value| {
            let is_nothing = match &value {
                Value::Null | Value::Bool(false) => true,
                Value::String(text) => text.is_empty(),
                Value::Array(all) => all.is_empty(),
                _ => false,
            };
            if !is_nothing {
                found[name] = value;
            }
        };
        put("own", message.author.is_empty().into());
        put("by", message.author.as_str().into());
        if !message.author.is_empty() {
            put("name", core.name(&message.author).into());
        }
        put("edited", message.is_edited.into());
        put("gone", message.is_gone.into());
        if let Some(reply) = &message.reply {
            let there = core.store.message(reply).ok().flatten();
            let there = there.filter(|m| m.talk == message.talk);
            let who = there.as_ref().filter(|m| !m.author.is_empty());
            put(
                "reply",
                json!({
                    "id": reply,
                    "name": who.map(|m| core.name(&m.author)),
                    "own": there.as_ref().is_some_and(|m| m.author.is_empty()),
                    "text": there.as_ref().map(preview),
                }),
            );
        }
        put("files", self.describe_files(message).into());
        // Those that are the same are together, in the order in which the first came.
        let mut signs: Vec<(String, Vec<String>, bool)> = Vec::new();
        for (person, sign) in core.store.reactions(&message.id).unwrap_or_default() {
            let at = signs.iter().position(|(s, ..)| *s == sign);
            let at = at.unwrap_or_else(|| {
                signs.push((sign, Vec::new(), false));
                signs.len() - 1
            });
            match person.is_empty() {
                true => signs[at].2 = true,
                false => signs[at].1.push(core.name(&person)),
            }
        }
        let signs = signs
            .into_iter()
            .map(|(sign, names, own)| json!({"with": sign, "names": names, "own": own}));
        put("reactions", signs.collect::<Vec<_>>().into());
        let progress = core.progress(message);
        if let Some(state) = progress.state {
            put("state", state.word().into());
            put("reason", progress.reason.into());
            let names = progress.people.iter().map(|p| core.name(p));
            put("for", names.collect::<Vec<_>>().into());
        }
        if message.author.is_empty() {
            let read = core.read_by(message);
            let names = read.iter().map(|p| core.name(p));
            put("read-by", names.collect::<Vec<_>>().into());
        }
        found
    }

    fn describe_files(&self, message: &Message) -> Vec<Value> {
        let paths = self.core.store.paths(&message.id).unwrap_or_default();
        let all = (0_i64..).zip(&message.files);
        let all = all.map(|(n, file)| {
            let mut found = json!({"name": file.name, "size": file.size, "kind": file.kind});
            // It may have been moved or deleted since.
            let path = paths.get(&n).filter(|p| Path::new(p).exists());
            if let Some(path) = path {
                found["path"] = path.as_str().into();
            }
            let transfers = self.transfers.get(&(message.id.clone(), n));
            let transfers = transfers.map_or(&[][..], Vec::as_slice);
            let coming = transfers.iter().find(|t| t.is_incoming);
            if let Some(transfer) = coming.filter(|_| path.is_none()) {
                found["state"] = transfer.state.as_str().into();
                found["done"] = transfer.done.into();
            } else if transfers
                .iter()
                .any(|t| !t.is_incoming && matches!(&*t.state, "preparing" | "active" | "waiting"))
            {
                found["state"] = "sending".into();
            }
            found
        });
        all.collect()
    }

    fn find(&self, talk: &str, props: &[Prop]) -> Answered {
        let text = get(props, "text").unwrap_or_default();
        let limit = number(props, "limit").map_or(50.0, |l| l.clamp(1.0, 500.0)) as usize;
        let talk = Some(talk).filter(|t| !t.is_empty());
        let found = self.core.store.search(text, talk, limit).map_err(|e| {
            tracing::error!("can't search: {e}");
            tr!("The messages couldn’t be searched.").to_owned()
        })?;
        let found = found.iter().map(|message| {
            json!({
                "id": message.id,
                "conversation": message.talk,
                "title": self.core.title(&message.talk),
                "own": message.author.is_empty(),
                "name": self.core.name(&message.author),
                "time": self.core.time_of(message) / 1000,
                "text": around(&message.text, text),
            })
        });
        Ok(vec![val(
            "messages",
            Value::Array(found.collect()).to_string(),
        )])
    }

    /// The messages of a conversation that have files
    fn all_files(&self, talk: &str) -> Answered {
        let found = self.core.store.with_files(talk, 200).unwrap_or_default();
        let found = found.iter().map(|m| self.describe(m)).collect();
        Ok(vec![val("messages", Value::Array(found).to_string())])
    }

    fn write(&mut self, talk: &str, props: &[Prop], now: i64) -> Answered {
        let paths = get(props, "paths").unwrap_or_default().lines();
        let paths: Vec<PathBuf> = paths.filter(|p| !p.is_empty()).map(PathBuf::from).collect();
        let all = files::look_at(&paths)?;
        let text = get(props, "text").unwrap_or_default();
        let id = self.core.write(talk, text, all, get(props, "reply"), now)?;
        self.said.remove(talk);
        let roster = &self.core.roster;
        let people = roster.audience(talk);
        let devices = people.iter().flat_map(|p| roster.devices_of(p));
        let devices: Vec<_> = devices
            .chain(roster.own_others())
            .map(str::to_owned)
            .collect();
        for (n, path) in paths.iter().enumerate() {
            let text = path.to_string_lossy();
            if let Err(e) = self.core.store.set_path(&id, n as i64, &text) {
                tracing::error!("a path can't be kept: {e}");
            }
            if !devices.is_empty() {
                self.files.send(&key(&id, n), path, &devices);
            }
        }
        Ok(vec![val("message", id)])
    }

    fn retry(&mut self, id: &str, now: i64) -> Result<(), String> {
        self.core.retry(id, now)?;
        for lane in self.lanes.values_mut() {
            (lane.next, lane.tries) = (0, 0);
        }
        Ok(())
    }

    fn mark_read(&mut self, talk: &str, id: &str) {
        let id = match id {
            "" => self.core.store.last(talk).ok().flatten().map(|m| m.id),
            id => Some(id.to_owned()),
        };
        if let Some(id) = id {
            self.core.mark_read(talk, &id);
        }
    }

    // -- Files ----------------------------------------------------------------------------------

    /// Someone wants a file.
    fn save(&mut self, message: &str, props: &[Prop]) -> Result<(), String> {
        let n = number(props, "file").map_or(0, |n| n as i64);
        let place = (message.to_owned(), n);
        let all = self.transfers.get(&place);
        if !all.is_some_and(|all| all.iter().any(|t| t.is_incoming)) {
            let message = self.core.store.message(message).ok().flatten();
            let device = message.and_then(|m| self.core.roster.device_name(&m.spot.1));
            return Err(match device {
                Some(device) => tr!("“{device}” doesn’t offer this file anymore.", device),
                None => tr!("The other device doesn’t offer this file anymore.").to_owned(),
            });
        }
        self.wanted.insert(place);
        self.accept();
        Ok(())
    }

    fn accept(&mut self) {
        for ((message, n), all) in &self.transfers {
            for transfer in all.iter().filter(|t| t.is_incoming) {
                let place = (message.clone(), *n);
                if transfer.state != "asks" || self.accepted.contains(&transfer.id) {
                    continue;
                }
                let known = || self.core.store.message(message).ok().flatten();
                let is_small = || {
                    let file = known().and_then(|m| m.files.get(*n as usize).cloned());
                    file.is_some_and(|f| files::comes_by_itself(&f) && f.size >= transfer.total)
                };
                if self.wanted.contains(&place) || self.settings.downloads && is_small() {
                    self.accepted.insert(transfer.id.clone());
                    self.files.accept(&transfer.id);
                }
            }
        }
    }

    /// Objects of `byo-transfer` are different.
    fn read_transfers(&mut self) {
        let new = files::transfers(&self.tree);
        if new == self.transfers {
            return;
        }
        let old = std::mem::replace(&mut self.transfers, new);
        for (place, all) in &self.transfers {
            if old.get(place) == Some(all) {
                continue;
            }
            let (id, n) = place;
            let message = self.core.store.message(id).ok().flatten();
            let Some(message) = message.filter(|m| !m.is_gone) else {
                continue;
            };
            let done = all.iter().find(|t| t.is_incoming && t.state == "done");
            if let Some(path) = done.and_then(|t| t.path.as_ref()?.to_str())
                && let Err(e) = self.core.store.set_path(id, *n, path)
            {
                tracing::error!("a path can't be kept: {e}");
            }
            self.stale.insert(message.talk);
        }
        let there: BTreeSet<_> = self
            .transfers
            .values()
            .flatten()
            .map(|t| t.id.clone())
            .collect();
        self.accepted.retain(|id| there.contains(id));
        self.accept();
    }

    // -- Notifications --------------------------------------------------------------------------

    fn looks_at(&self, talk: &str, now: i64) -> bool {
        let look = self.look.as_ref();
        look.is_some_and(|(open, until)| open == talk && *until > now)
    }

    fn announce(&mut self, now: i64) {
        for id in self.core.take_news() {
            let Some(message) = self.core.store.message(&id).ok().flatten() else {
                continue;
            };
            let talk = message.talk.clone();
            let is_muted = self.core.store.flags(&talk).unwrap_or_default().0;
            if message.is_gone || is_muted || !self.settings.notifies || self.looks_at(&talk, now) {
                continue;
            }
            self.shown.entry(talk.clone()).or_default().push(id);
            self.notify(&talk);
        }
    }

    /// Show all about a conversation that is new, in one notification.
    fn notify(&mut self, talk: &str) {
        let Some(ids) = self.shown.get(talk) else {
            return;
        };
        let is_group = talk.starts_with("g-");
        let from = ids.len().saturating_sub(MOST_LINES);
        let messages = ids[from..]
            .iter()
            .filter_map(|id| self.core.store.message(id).ok()?);
        let body = messages.map(|m| match is_group {
            true => format!("{}: {}", self.core.name(&m.author), preview(&m)),
            false => preview(&m),
        });
        let mut body: Vec<_> = body.collect();
        if from > 0 {
            body.insert(
                0,
                trn!("{count} message earlier", "{count} messages earlier", from),
            );
        }
        let mut props = vec![
            val("app", tr!("Chat")),
            val("app-id", APP),
            val("summary", self.core.title(talk)),
            val("body", body.join("\n")),
            val("category", "im.received"),
            flag("default"),
        ];
        // It is shown on all devices of this person, and one of them is enough.
        if let Some(last) = ids.last() {
            props.push(val("same", format!("message-{last}")));
        }
        let id = format!("new-{talk}");
        self.out.batch(|em| {
            em.upsert_with("notification", &id, &props, |em| {
                em.upsert(
                    "action",
                    &format!("reply-{talk}"),
                    &[val("label", tr!("Reply"))],
                )?;
                em.upsert(
                    "action",
                    &format!("read-{talk}"),
                    &[val("label", tr!("Mark as Read"))],
                )
            })
        });
    }

    /// Take back notifications about what someone has read by now, here or on another device.
    fn forget_old_news(&mut self, now: i64) {
        let is_old = |talk: &String| {
            self.looks_at(talk, now)
                || self
                    .core
                    .store
                    .unread(talk)
                    .is_ok_and(|(count, _)| count == 0)
        };
        let old: Vec<_> = self.shown.keys().filter(|t| is_old(t)).cloned().collect();
        for talk in old {
            self.take_down(&talk);
        }
    }

    fn take_down(&mut self, talk: &str) {
        if self.shown.remove(talk).is_some() {
            let id = format!("new-{talk}");
            self.out.batch(|em| em.destroy("notification", &id));
        }
    }

    /// Someone has done something with a notification.
    fn noticed(&mut self, kind: &str, id: &str, props: &[Prop]) {
        let Some((what, talk)) = id.split_once('-') else {
            return;
        };
        match (kind, what) {
            ("activate", "read") => self.mark_read(talk, ""),
            ("activate", _) => {
                let mut wish = vec![val("url", format!("byo-chat:{talk}"))];
                wish.extend(opening::asked_by(props));
                if let Some(opener) = &self.opener {
                    self.asker.say("open", opener, &wish);
                }
            }
            _ => {}
        }
        self.take_down(talk);
    }

    // -- Other devices --------------------------------------------------------------------------

    /// Someone writes here. The others hear of it if they are there.
    fn say_writing(&mut self, talk: &str, now: i64) {
        let is_recent = self
            .said
            .get(talk)
            .is_some_and(|at| at + WRITING_PACE > now);
        let Some(place) = Place::of(talk) else { return };
        if !self.core.options.writing || is_recent || !self.core.can_write(talk) {
            return;
        }
        self.said.insert(talk.to_owned(), now);
        let roster = &self.core.roster;
        let people = roster.audience(talk);
        let devices = people.iter().flat_map(|p| roster.devices_of(p));
        let is_online = |d: &&str| roster.devices.get(*d).is_some_and(|d| d.is_online);
        let devices: Vec<_> = devices.filter(is_online).map(str::to_owned).collect();
        for device in devices {
            let packet = Packet {
                writing: Some(place.clone()),
                ..Packet::default()
            };
            let is_free = |lane: &Lane| !lane.is_busy && lane.lost_until <= now;
            if self.lanes.get(&device).is_none_or(is_free) {
                self.send(&device, packet, false);
            }
        }
    }

    fn send(&mut self, device: &str, packet: Packet, is_letter: bool) {
        let start = &self.start;
        let lane = self.lanes.entry(device.to_owned()).or_insert_with(|| {
            let (jobs, receiver) = mpsc::channel();
            start(device.to_owned(), receiver);
            Lane {
                jobs,
                is_busy: false,
                tries: 0,
                next: 0,
                lost_until: 0,
            }
        });
        lane.is_busy = lane.jobs.send(Job { packet, is_letter }).is_ok();
    }

    /// Give all devices what there is for them.
    fn pump(&mut self, now: i64) {
        for device in self.core.wanted() {
            let lane = self.lanes.get(&device);
            if lane.is_some_and(|l| l.is_busy || l.next > now) {
                continue;
            }
            let is_lost = lane.is_some_and(|l| l.lost_until > now);
            let known = self.core.roster.devices.get(&device);
            let is_direct = known.is_some_and(|d| d.is_online) && !is_lost;
            if let Some(packet) = self.core.packet(&device, is_direct, now) {
                self.send(&device, packet, !is_direct);
            }
        }
        // The threads of devices that are gone end with their lanes.
        let devices = &self.core.roster.devices;
        self.lanes
            .retain(|d, lane| lane.is_busy || devices.contains_key(d));
    }

    fn done(&mut self, device: &str, job: Job, trip: Trip, now: i64) {
        let Some(lane) = self.lanes.get_mut(device) else {
            return;
        };
        lane.is_busy = false;
        match trip {
            Trip::Answered(answer) => {
                (lane.tries, lane.next, lane.lost_until) = (0, 0, 0);
                self.core.answered(device, &job.packet, answer, now);
            }
            Trip::Posted => {
                (lane.tries, lane.next) = (0, 0);
                self.core.posted(device, &job.packet, now);
            }
            Trip::Failed(error) => {
                tracing::debug!("{device} can't be reached: {error}");
                if job.packet.writing.is_some() {
                    return;
                }
                // One that was reported as lost gets nothing in its mailbox, either.
                let has_mailbox =
                    !matches!(error, Error::Busy | Error::NotReady | Error::ReportedLost);
                if !job.is_letter && has_mailbox {
                    // Then the mailbox is next, at once.
                    lane.lost_until = now + pause(lane.tries);
                    lane.tries += 1;
                    return;
                }
                lane.next = now + pause(lane.tries);
                lane.tries += 1;
            }
        }
    }

    // -- What comes in --------------------------------------------------------------------------

    fn set(&mut self, key: &str, props: &[Prop]) {
        let is_on = get(props, "value") != Some("false");
        match key {
            "receipts" => {
                self.core.options.receipts = is_on;
                self.stale.extend(self.told.keys().cloned());
            }
            "writing" => self.core.options.writing = is_on,
            "notify" => self.settings.notifies = is_on,
            "download" => {
                self.settings.downloads = is_on;
                self.accept();
            }
            _ => {}
        }
    }

    fn command(&mut self, command: Command, now: i64) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let kind = kind.as_str();
                let answer = match targets.first().is_some_and(|t| bare(t) == ALL) {
                    true => self.request(kind, &props, now),
                    false => Err("unhandled".into()),
                };
                let answer = answer.unwrap_or_else(|why| vec![val("error", why)]);
                self.out.batch(|em| em.response(kind, seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if bare(&target) == ALL => {
                if let Err(why) = self.request(kind.as_str(), &props, now) {
                    tracing::debug!("{} didn't work: {why}", kind.as_str());
                }
            }
            answer @ Command::Response { .. } => {
                self.asker.hear(&answer);
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                self.out
                    .batch(|em| em.ack(kind, seq, &[val("handled", "true")]));
                match kind {
                    "change" => self.set(bare(&id), &props),
                    "activate" | "close" => self.noticed(kind, bare(&id), &props),
                    _ => {}
                }
            }
            Command::Upsert { kind, id, .. } if &*kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if &*kind == "opener" => self.opener = None,
            _ => {}
        }
    }

    /// Ask for the letters that are there.
    fn collect(&mut self) {
        if !self.core.roster.is_ready {
            return;
        }
        let all = self.tree.objects_of_type("mail-item").into_iter();
        let all = all.filter(|o| text(o, "service") == SERVICE);
        let there: BTreeSet<String> = all.map(|o| o.id.clone()).collect();
        for id in there.difference(&self.fetched) {
            (self.fetch)(id);
        }
        self.fetched = there;
    }

    fn open_letter(&mut self, id: &String, letter: Result<Option<Packet>, Error>, now: i64) {
        // It may have been thrown away meanwhile.
        let Some(item) = self.tree.get(id) else {
            return;
        };
        let packet = match letter {
            Ok(packet) => packet,
            Err(e) => {
                // It is asked for again later.
                tracing::debug!("a letter can't be read: {e}");
                return;
            }
        };
        // `byo-devices` says who has sealed it, never the letter.
        let device = bare(text(item, "device")).to_owned();
        let person = self
            .core
            .roster
            .devices
            .get(&device)
            .map(|d| d.person.clone());
        if let (Some(packet), Some(person)) = (packet, person) {
            let from = core::Sender { device, person };
            self.core.receive(&from, packet, true, now);
            self.accept();
        }
        // Whoever has sent it still has all of it until we say that we got it. So nothing is lost, whatever went wrong.
        door::letter_done(&self.out, id);
    }

    pub fn take(&mut self, input: Input, now: i64) {
        match input {
            Input::Commands(commands) => {
                // What was deleted, and those without a name
                if byo_kit::formats::is_new(&commands) {
                    self.stale.extend(self.told.keys().cloned());
                }
                // Only objects of others go into the tree. All else is for us.
                let is_object = |c: &Command| {
                    !matches!(
                        c,
                        Command::Event { .. }
                            | Command::Request { .. }
                            | Command::Response { .. }
                            | Command::Message { .. }
                            | Command::Ack { .. }
                            | Command::Pragma(_)
                    )
                };
                let theirs: Vec<_> = commands.iter().filter(|c| is_object(c)).cloned().collect();
                if !theirs.is_empty() {
                    self.tree.apply(&theirs, |id| id.to_owned(), |_, _| ());
                    let roster = people::Roster::read(&self.tree);
                    for (id, device) in roster.devices.iter().filter(|(_, d)| d.is_online) {
                        let old = self.core.roster.devices.get(id);
                        // Whatever has failed before is worth another try now.
                        if old.is_none_or(|old| old.is_online != device.is_online)
                            && let Some(lane) = self.lanes.get_mut(id)
                        {
                            (lane.tries, lane.next, lane.lost_until) = (0, 0, 0);
                        }
                    }
                    self.core.set_roster(roster, now);
                    self.read_transfers();
                    self.collect();
                }
                commands.into_iter().for_each(|c| self.command(c, now));
            }
            Input::Letter(id, letter) => self.open_letter(&id, letter, now),
            Input::Packet(from, packet, asked) => {
                let answer = self.core.receive(&from, packet, false, now);
                let _ = asked.send(answer);
                // Files can be there before their message.
                self.accept();
            }
            Input::Done(device, job, trip) => self.done(&device, job, trip, now),
            Input::End => {}
        }
    }

    /// Do what is due. Returns in how many milliseconds to look again at the latest.
    pub fn tick(&mut self, now: i64) -> i64 {
        if self.tidied + HOUR <= now {
            self.tidied = now;
            self.core.tidy(now);
            self.fetched.clear();
            self.collect();
        }
        let writing = self.core.end_writing(now);
        self.announce(now);
        self.pump(now);
        let lanes = self.lanes.values().filter(|l| !l.is_busy);
        let next = lanes.map(|l| l.next.max(l.lost_until)).filter(|n| *n > now);
        let next = next.chain(writing).min().unwrap_or(now + 30_000);
        (next - now).clamp(50, 30_000)
    }
}

/// A part of a text with the first of the words that were searched, so that one sees it
fn around(text: &str, words: &str) -> String {
    let simple = byo_kit::find::simplify;
    let words = simple(words);
    let first = words.split_whitespace().next().unwrap_or_default();
    let mut all = text.split_whitespace().collect::<Vec<_>>();
    let place = all
        .iter()
        .position(|w| simple(w).contains(first))
        .unwrap_or(0);
    let is_cut = place > 8;
    if is_cut {
        all.drain(..place - 4);
    }
    let text = line(&all.join(" "), PREVIEW);
    if is_cut { format!("…{text}") } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_it_was_found() {
        assert_eq!(around("Hello there", "there"), "Hello there");
        let long = format!("{}Éclair and coffee", "word ".repeat(100));
        assert_eq!(
            around(&long, "eclair"),
            "…word word word word Éclair and coffee"
        );
    }

    #[test]
    fn pauses() {
        assert_eq!(pause(0), 5_000);
        assert_eq!(pause(3), 40_000);
        assert_eq!(pause(4000), 20 * 60_000);
    }
}
