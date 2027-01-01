//! “Send with a Link…” and “Ask for Files…”: for everyone with a browser. See “With a link” in `TRANSFER.md`.
//!
//! What is sent is sealed here, and then either on the server of the account, or read from the disk whenever someone in the
//! same network wants it. The key is only in the link.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_drops::answer::{self, Ask};
use byo_drops::cipher::Key;
use byo_drops::http::{self, Listening};
use byo_drops::store::{Limits, Live, Refusal, Store, Wish};
use byo_drops::{File, List, PART, parts_of};
use byo_kit::files::store;
use byo_kit::folders::make_private;
use byo_kit::out::{flag, val};
use byo_kit::props::get;
use byo_kit::tr;
use byo_kit::{component, web};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::door::{Asker, LINK, is_id, key_of, lock, new_id};
use crate::landing::Landing;
use crate::names::{is_possible, line};
use crate::outside::RESERVE;
use crate::send::list::{Item, Trouble as Unread, scan};
use crate::send::{DEEPEST, now};

const DAY: u64 = 86400;
/// No link is good for longer.
pub const MOST_DAYS: u64 = 30;
pub const MOST_USES: u32 = 1000;
/// How many links there can be at once
const MOST: usize = 50;
/// How much others can send to one link
const ANSWERS: u64 = 5 << 30;
/// How often files can change while they are read
const TRIES: usize = 5;
/// How many connections there are at once in the local network
const CONNECTIONS: usize = 24;

/// Where a drop is
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// The address of the page. Without one, it is on this computer.
    pub url: Option<String>,
    pub drop: String,
    /// What shows that it is ours
    pub key: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// The account has no server, or one that doesn't do this.
    NoServer,
    /// It passes.
    Unreachable,
    /// A word of [`Refusal`]
    Refused(String),
}

/// The server of the account. All of this waits.
pub trait Shelf: Send + Sync {
    fn reserve(&self, wish: &Wish) -> Result<Place, Trouble>;
    /// Ask at the address of a page.
    fn call(&self, url: &str, ask: &Ask<'_>) -> Result<Vec<u8>, Trouble>;
}

/// What a link should be for
#[derive(Debug, Clone, Default)]
pub struct Wanted {
    pub ask: bool,
    pub paths: Vec<PathBuf>,
    pub text: Option<String>,
    pub url: Option<String>,
    pub note: String,
    /// The name of whoever sends it
    pub from: String,
    pub days: u64,
    pub uses: u32,
    /// Only in this network, although there is a server
    pub is_near: bool,
}

/// What someone has sent to one of our links
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Got {
    pub id: String,
    /// As they call themselves
    pub from: String,
    /// None if it made no sense
    pub paths: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    #[default]
    Preparing,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    ask: bool,
    paths: Vec<PathBuf>,
    text: Option<String>,
    url: Option<String>,
    note: String,
    from: String,
    is_near: bool,
    until: u64,
    uses: u32,
    secret: String,
    place: Option<Place>,
    /// Which versions of the files it has
    version: String,
    /// How many parts are there already
    sent: u32,
    parts: u32,
    bytes: u64,
    files: usize,
    phase: Phase,
    problem: String,
    got: Vec<Got>,
}

#[derive(Default)]
struct State {
    saved: Saved,
    is_stopped: bool,
    /// Its parts are read from the disk, and that was set up since we run.
    is_live: bool,
    /// Why it doesn't go on right now
    waits: String,
}

struct Link {
    id: String,
    state: Mutex<State>,
    changed: Condvar,
    /// Held while something is fetched, so that nothing is there twice
    fetching: Mutex<()>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub id: String,
    pub ask: bool,
    /// The names of what is chosen, or none for a text or link
    pub names: Vec<String>,
    pub files: usize,
    pub phase: Phase,
    pub problem: String,
    pub waits: String,
    /// The whole link. Whoever has it has everything.
    pub link: Option<String>,
    /// It only works in the same network.
    pub is_near: bool,
    pub until: u64,
    pub uses: u32,
    pub done: u64,
    pub total: u64,
    pub got: Vec<Got>,
}

enum End {
    /// Nobody wants it any more.
    Stopped,
    Failed(String),
    /// It can go on later.
    Again(String),
}

impl From<Trouble> for End {
    fn from(trouble: Trouble) -> Self {
        let Trouble::Refused(word) = trouble else {
            return Self::Again(tr!("Waiting for the server").into());
        };
        match &*word {
            "full" => Self::Failed(tr!("There isn’t enough space for this on your server.").into()),
            "gone" => Self::Failed(tr!("The link has expired.").into()),
            "failed" => Self::Again(tr!("Waiting for the server").into()),
            _ => Self::Failed(tr!("Your server refused this.").into()),
        }
    }
}

type Room = Box<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

pub struct Links {
    folder: PathBuf,
    /// Where files go that others send
    to: Mutex<PathBuf>,
    shelf: Box<dyn Shelf>,
    /// Those that are on this computer
    own: Arc<Store>,
    listening: Mutex<Option<Listening>>,
    all: Mutex<BTreeMap<String, Arc<Link>>>,
    room: Room,
    tell: Box<dyn Fn() + Send + Sync>,
}

/// The address of this computer in its network. Nothing is sent for that.
pub fn own_address() -> Option<Ipv4Addr> {
    let find = |to: &str| {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        socket.connect(to).ok()?;
        match socket.local_addr().ok()?.ip() {
            std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
            _ => None,
        }
    };
    // The first is only an address outside, and the second one is for networks without a way there.
    find("192.0.2.1:9").or_else(|| find("224.0.0.167:53317"))
}

impl Links {
    pub fn open(
        folder: PathBuf,
        to: PathBuf,
        shelf: Box<dyn Shelf>,
        room: Room,
        tell: Box<dyn Fn() + Send + Sync>,
    ) -> io::Result<Arc<Self>> {
        let drops = folder.join("drops");
        make_private(&drops)?;
        make_private(&folder.join("links"))?;
        let limits = Limits {
            bytes: 1 << 40,
            total: 1 << 40,
            longest: MOST_DAYS * DAY,
        };
        let new = Arc::new(Self {
            own: Arc::new(Store::open(drops, limits)?),
            folder,
            to: Mutex::new(to),
            shelf,
            listening: Mutex::default(),
            all: Mutex::default(),
            room,
            tell,
        });
        new.own.tidy(now());
        for entry in fs::read_dir(new.folder.join("links"))?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".json").filter(|id| is_id(id)) else {
                continue;
            };
            match fs::read(entry.path()).map(|t| serde_json::from_slice::<Saved>(&t)) {
                Ok(Ok(saved)) if saved.until > now() => new.begin(id.to_owned(), saved),
                _ => drop(fs::remove_file(entry.path())),
            }
        }
        Ok(new)
    }

    pub fn set_folder(&self, to: PathBuf) {
        *lock(&self.to) = to;
    }

    /// `None` if there are too many already
    pub fn create(self: &Arc<Self>, wanted: Wanted) -> Option<String> {
        if lock(&self.all).len() >= MOST {
            return None;
        }
        let saved = Saved {
            ask: wanted.ask,
            paths: wanted.paths,
            text: wanted.text,
            url: wanted.url,
            note: wanted.note,
            from: wanted.from,
            is_near: wanted.is_near,
            until: now() + wanted.days.clamp(1, MOST_DAYS) * DAY,
            uses: wanted.uses.clamp(1, MOST_USES),
            secret: Key::new().text(),
            ..Saved::default()
        };
        let id = new_id();
        self.begin(id.clone(), saved);
        Some(id)
    }

    fn begin(self: &Arc<Self>, id: String, saved: Saved) {
        let link = Arc::new(Link {
            id: id.clone(),
            state: Mutex::new(State {
                saved,
                ..State::default()
            }),
            changed: Condvar::new(),
            fetching: Mutex::default(),
        });
        self.save(&link);
        lock(&self.all).insert(id, link.clone());
        let links = self.clone();
        thread::spawn(move || links.run(&link));
        (self.tell)();
    }

    /// Nobody can use it any more. The rest happens later.
    pub fn stop(&self, id: &str) {
        if let Some(link) = lock(&self.all).get(id) {
            lock(&link.state).is_stopped = true;
            link.changed.notify_all();
        }
    }

    pub fn views(&self) -> Vec<View> {
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        let port = lock(&self.listening).as_ref().map(|l| l.port);
        all.iter().map(|link| view(link, port)).collect()
    }

    fn save(&self, link: &Link) {
        let state = lock(&link.state);
        let path = self.folder.join("links").join(format!("{}.json", link.id));
        let text = serde_json::to_vec(&state.saved).unwrap_or_default();
        if let Err(e) = store(&path, text) {
            tracing::warn!("can't remember a link: {e}");
        }
    }

    /// Change what is known about one, and tell others.
    fn set(&self, link: &Link, change: impl FnOnce(&mut State)) {
        change(&mut lock(&link.state));
        self.save(link);
        (self.tell)();
    }

    // -- For as long as there is a link -----------------------------------------------------------------

    fn run(self: &Arc<Self>, link: &Link) {
        let mut pause = Duration::from_secs(2);
        // Someone who was just asked may send something soon.
        let (mut count, mut since) = (0, Instant::now());
        loop {
            let until = lock(&link.state).saved.until;
            if until <= now() {
                break;
            }
            let end = self.go_on(link);
            let (is_over, problem) = match end {
                Ok(()) => (false, String::new()),
                Err(End::Stopped) => break,
                Err(End::Failed(why)) => (true, why),
                Err(End::Again(why)) => (false, why),
            };
            let is_fine = problem.is_empty();
            let is_known = {
                let state = lock(&link.state);
                (is_over && state.saved.phase == Phase::Failed)
                    || (!is_over && state.waits == problem)
            };
            if !is_known {
                self.set(link, |state| match is_over {
                    true => (state.saved.phase, state.saved.problem) = (Phase::Failed, problem),
                    false => state.waits = problem,
                });
            }
            let left = Duration::from_secs(until.saturating_sub(now()));
            let (is_ask, got) = {
                let state = lock(&link.state);
                (state.saved.ask, state.saved.got.len())
            };
            if got != count {
                (count, since) = (got, Instant::now());
            }
            let time = match is_fine {
                _ if is_over => left,
                true if is_ask => {
                    pause = Duration::from_secs(2);
                    Duration::from_secs(if since.elapsed().as_secs() < 900 {
                        15
                    } else {
                        120
                    })
                }
                true => left,
                false => {
                    pause = (pause * 2).min(Duration::from_secs(120));
                    pause
                }
            };
            // Clocks can be set, so nothing is waited for without looking again.
            if !link.rest(time.min(left).min(Duration::from_secs(3600))) {
                break;
            }
        }
        self.end(link);
    }

    fn end(&self, link: &Link) {
        let place = lock(&link.state).saved.place.clone();
        lock(&self.all).remove(&link.id);
        let _ = fs::remove_file(self.folder.join("links").join(format!("{}.json", link.id)));
        (self.tell)();
        if let Some(place) = place {
            // Without a network, it is there until it expires. Nobody can read it without the link.
            for pause in [1, 10, 60, 600, 0] {
                match self.call(&place, "POST", "/drop/delete", "", &[]) {
                    Err(Trouble::Unreachable) => thread::sleep(Duration::from_secs(pause)),
                    _ => break,
                }
            }
        }
        // One without a place may be about to have one here.
        let has_own = |link: &Arc<Link>| {
            let state = lock(&link.state);
            state.saved.place.as_ref().is_none_or(|p| p.url.is_none())
        };
        let all: Vec<_> = lock(&self.all).values().cloned().collect();
        if !all.iter().any(has_own) {
            // Nobody has to be able to connect if there is nothing.
            *lock(&self.listening) = None;
        }
        self.own.tidy(now());
    }

    fn go_on(self: &Arc<Self>, link: &Link) -> Result<(), End> {
        let (phase, ask, place) = {
            let state = lock(&link.state);
            (
                state.saved.phase,
                state.saved.ask,
                state.saved.place.clone(),
            )
        };
        let is_live = place.is_some_and(|p| p.url.is_none());
        match phase {
            Phase::Failed => return Err(End::Failed(String::new())),
            Phase::Ready if is_live => {
                self.listen()?;
                // What is read from the disk has to be looked at again after a restart.
                if !ask && !lock(&link.state).is_live {
                    self.prepare(link)?;
                }
            }
            Phase::Ready => {}
            Phase::Preparing if ask => self.ask(link)?,
            Phase::Preparing => self.prepare(link)?,
        }
        if ask {
            self.collect(link)?;
        }
        Ok(())
    }

    /// Get a place for it, on the server if there is one.
    fn reserve(self: &Arc<Self>, link: &Link, bytes: u64) -> Result<Place, End> {
        let (wish, is_near) = {
            let saved = &lock(&link.state).saved;
            if let Some(place) = &saved.place {
                return Ok(place.clone());
            }
            let wish = Wish {
                ask: saved.ask,
                bytes,
                until: saved.until,
                uses: saved.uses,
            };
            (wish, saved.is_near)
        };
        let there = match is_near {
            true => Err(Trouble::NoServer),
            false => self.shelf.reserve(&wish),
        };
        let place = match there {
            Err(Trouble::NoServer) => {
                self.listen()?;
                let wish = match wish.ask {
                    true => {
                        let room = (self.room)(&self.folder)
                            .unwrap_or(0)
                            .saturating_sub(RESERVE);
                        Wish {
                            bytes: wish.bytes.min(room),
                            ..wish
                        }
                    }
                    // It isn't kept a second time.
                    false => Wish { bytes: 0, ..wish },
                };
                let made = self.own.create("here", &wish, now());
                let (drop, key) = made.map_err(|e| Trouble::Refused(e.word().into()))?;
                Place {
                    url: None,
                    drop,
                    key,
                }
            }
            there => there?,
        };
        self.set(link, |state| state.saved.place = Some(place.clone()));
        Ok(place)
    }

    fn call(
        &self,
        place: &Place,
        method: &str,
        path: &str,
        more: &str,
        body: &[u8],
    ) -> Result<Vec<u8>, Trouble> {
        self.call_for(place, &place.drop, method, path, more, body)
    }

    /// The same about something that was sent to our link
    fn call_for(
        &self,
        place: &Place,
        drop: &str,
        method: &str,
        path: &str,
        more: &str,
        body: &[u8],
    ) -> Result<Vec<u8>, Trouble> {
        let query = format!("id={drop}{more}");
        let ask = Ask {
            method,
            path,
            query: &query,
            key: &place.key,
            body,
        };
        match &place.url {
            Some(url) => self.shelf.call(url, &ask),
            None => {
                let reply = answer::answer(&self.own, &ask, now());
                understand(reply.status, reply.body)
            }
        }
    }

    // -- Sending ----------------------------------------------------------------------------------------

    fn prepare(self: &Arc<Self>, link: &Link) -> Result<(), End> {
        for _ in 0..TRIES {
            match self.send(link) {
                // A file was changed while it was read. All of it has to be from one time.
                Err(End::Again(why)) if why.is_empty() => link.rest(Duration::from_secs(1)),
                end => return end,
            };
        }
        Err(End::Failed(
            tr!("The files are being changed. Try again once that is done.").into(),
        ))
    }

    /// An `Again` without a reason is about a file that has changed.
    fn send(self: &Arc<Self>, link: &Link) -> Result<(), End> {
        let saved = lock(&link.state).saved.clone();
        let paths = saved.paths.clone();
        let list = scan(&paths, &|| !link.is_stopped()).map_err(|e| match e.kind() {
            io::ErrorKind::Interrupted => End::Stopped,
            io::ErrorKind::NotFound => End::Failed(tr!("The files don’t exist any more.").into()),
            _ => End::Failed(tr!("The files can’t be read: {error}.", error = e)),
        })?;
        let items: Vec<Item> = list.items.into_iter().filter(|i| !i.entry.folder).collect();
        let file = |item: &Item| File {
            path: item.entry.path.clone(),
            size: item.entry.size,
            first: 0,
        };
        let mut about = List {
            from: saved.from.clone(),
            note: saved.note.clone(),
            text: saved.text.clone(),
            url: saved.url.clone(),
            files: items.iter().map(file).collect(),
        };
        if items.is_empty() && about.text.is_none() && about.url.is_none() {
            return Err(End::Failed(
                tr!("There is nothing in it that can be sent.").into(),
            ));
        }
        let parts = about.number();
        let parts = parts.ok_or_else(|| End::Failed(tr!("This is too much for a link.").into()))?;
        let text = serde_json::to_vec(&about).unwrap_or_default();
        if text.len() as u64 > PART {
            return Err(End::Failed(
                tr!("There are too many files for a link.").into(),
            ));
        }
        let facts = items
            .iter()
            .flat_map(|i| [i.entry.path.join("/"), i.entry.stamp.clone()]);
        let facts: Vec<String> = facts.collect();
        let version = key_of(&facts.iter().map(String::as_str).collect::<Vec<_>>());
        if saved.phase == Phase::Ready && saved.version != version {
            // Someone could have half of the old ones already.
            return Err(End::Failed(
                tr!("The files were changed. Make a new link.").into(),
            ));
        }
        let sealed =
            about.bytes() + u64::from(parts) * byo_drops::cipher::MORE as u64 + text.len() as u64;
        let place = self.reserve(link, sealed + PART)?;
        let secret = Key::parse(&saved.secret)
            .ok_or_else(|| End::Failed(tr!("The link is damaged.").into()))?;
        let first = if saved.version == version {
            saved.sent
        } else {
            0
        };
        self.set(link, |state| {
            let saved = &mut state.saved;
            (saved.version, saved.sent, saved.parts) = (version, first, parts);
            (saved.bytes, saved.files) = (about.bytes(), items.len());
        });
        let firsts: Vec<u32> = about.files.iter().map(|f| f.first).collect();
        let source = Source {
            list: text,
            items,
            firsts,
            secret,
            drop: place.drop.clone(),
        };
        if place.url.is_none() {
            let live: Live = Arc::new(move |number| match source.part(number) {
                Err(Unread::Changed) => Err(Refusal::Changed),
                Err(Unread::Unreadable) => Err(Refusal::Gone),
                Ok(part) => Ok(part),
            });
            let set = self.own.set_live(&place.drop, parts, live);
            set.map_err(|e| Trouble::Refused(e.word().into()))?;
            lock(&link.state).is_live = true;
        } else {
            for number in first..parts {
                if link.is_stopped() {
                    return Err(End::Stopped);
                }
                let part = source.part(number).map_err(|e| match e {
                    Unread::Changed => End::Again(String::new()),
                    Unread::Unreadable => {
                        End::Failed(tr!("The files can’t be read any more.").into())
                    }
                })?;
                self.call(&place, "POST", "/drop/part", &format!("&n={number}"), &part)?;
                self.set(link, |state| {
                    state.saved.sent = number + 1;
                    state.waits.clear();
                });
            }
            self.call(&place, "POST", "/drop/end", &format!("&parts={parts}"), &[])?;
        }
        self.set(link, |state| {
            state.saved.phase = Phase::Ready;
            state.saved.sent = parts;
        });
        Ok(())
    }

    // -- Asking -----------------------------------------------------------------------------------------

    fn ask(self: &Arc<Self>, link: &Link) -> Result<(), End> {
        let place = self.reserve(link, ANSWERS)?;
        let saved = lock(&link.state).saved.clone();
        let secret = Key::parse(&saved.secret)
            .ok_or_else(|| End::Failed(tr!("The link is damaged.").into()))?;
        let about = List {
            from: saved.from,
            note: saved.note,
            ..List::default()
        };
        let text = serde_json::to_vec(&about).unwrap_or_default();
        self.call(
            &place,
            "POST",
            "/drop/part",
            "&n=0",
            &secret.seal(&place.drop, 0, &text),
        )?;
        self.set(link, |state| state.saved.phase = Phase::Ready);
        Ok(())
    }

    /// Get what others have sent.
    fn collect(&self, link: &Link) -> Result<(), End> {
        let _one = lock(&link.fetching);
        let (place, secret, known) = {
            let saved = &lock(&link.state).saved;
            let known: Vec<String> = saved.got.iter().map(|g| g.id.clone()).collect();
            (saved.place.clone(), Key::parse(&saved.secret), known)
        };
        let (Some(place), Some(secret)) = (place, secret) else {
            return Ok(());
        };
        let answer = self.call(&place, "GET", "/drop/all", "", &[])?;
        let answer: Value = serde_json::from_slice(&answer).unwrap_or_default();
        let all = answer["drops"].as_array().cloned().unwrap_or_default();
        for one in all.iter().take(MOST_USES as usize) {
            let (Some(id), Some(parts)) = (one[0].as_str(), one[1].as_u64()) else {
                continue;
            };
            if !is_id(id) {
                continue;
            }
            if !known.iter().any(|k| k == id) {
                let got = self.fetch(link, &place, &secret, id, parts)?;
                self.set(link, |state| {
                    state.saved.got.push(got);
                    state.waits.clear();
                });
            }
            match self.call_for(&place, id, "POST", "/drop/delete", "", &[]) {
                Ok(_) | Err(Trouble::Refused(_)) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    fn fetch(
        &self,
        link: &Link,
        place: &Place,
        secret: &Key,
        id: &str,
        parts: u64,
    ) -> Result<Got, End> {
        let part = |number: u32| -> Result<Option<Vec<u8>>, End> {
            if link.is_stopped() {
                return Err(End::Stopped);
            }
            let sealed =
                self.call_for(place, id, "GET", "/drop/part", &format!("&n={number}"), &[])?;
            Ok(secret.open(id, number, &sealed))
        };
        let mut got = Got {
            id: id.to_owned(),
            ..Got::default()
        };
        let list = part(0)?.and_then(|text| serde_json::from_slice::<List>(&text).ok());
        let is_fine = |file: &File| {
            (1..=DEEPEST).contains(&file.path.len()) && file.path.iter().all(|p| is_possible(p))
        };
        let list =
            list.filter(|l| l.parts().map(u64::from) == Some(parts) && l.files.iter().all(is_fine));
        let Some(list) = list.filter(|l| !l.files.is_empty()) else {
            return Ok(got);
        };
        got.from = line(list.from.trim(), 60);
        let to = lock(&self.to).clone();
        let failed =
            |e: io::Error| End::Again(tr!("The files can’t be saved: {error}.", error = e));
        fs::create_dir_all(&to).map_err(failed)?;
        let room = (self.room)(&to);
        if room.is_some_and(|room| room < list.bytes().saturating_add(RESERVE)) {
            return Err(End::Again(
                tr!("There isn’t enough space for files that were sent to you.").into(),
            ));
        }
        let landing = Landing::new(&to, &key_of(&[&place.drop, id])).map_err(failed)?;
        for file in &list.files {
            let (_, mut out) = landing.file(&file.path).map_err(failed)?;
            for i in 0..parts_of(file.size) {
                let length = PART.min(file.size - u64::from(i) * PART);
                match part(file.first + i)? {
                    Some(data) if data.len() as u64 == length => {
                        out.write_all(&data).map_err(failed)?
                    }
                    _ => return Ok(got),
                }
            }
        }
        got.paths = landing.finish().map_err(failed)?;
        Ok(got)
    }

    // -- In the local network ------------------------------------------------------------------------------

    /// Be there for others in the network. The port stays the same if it can, so that links still work after a restart.
    fn listen(&self) -> Result<(), End> {
        let mut listening = lock(&self.listening);
        if listening.is_some() {
            return Ok(());
        }
        let file = self.folder.join("port");
        let port = fs::read_to_string(&file)
            .ok()
            .and_then(|p| p.trim().parse::<u16>().ok());
        let bind = |port| TcpListener::bind((Ipv4Addr::UNSPECIFIED, port));
        let listener = bind(port.unwrap_or(0)).or_else(|_| bind(0));
        let failed = |e: io::Error| {
            End::Again(tr!(
                "Others can’t connect to this computer: {error}.",
                error = e
            ))
        };
        let listener = listener.map_err(failed)?;
        let own = self.own.clone();
        let new = Listening::new(listener, CONNECTIONS, move |stream, _| {
            let _ = http::serve(stream, &mut |head, body| page(&own, head, body));
        });
        let new = new.map_err(failed)?;
        if port != Some(new.port)
            && let Err(e) = store(&file, new.port.to_string())
        {
            tracing::warn!("can't remember a port: {e}");
        }
        *listening = Some(new);
        Ok(())
    }
}

/// Answer a browser in the same network.
fn page(own: &Store, head: &http::Head, body: &mut dyn io::Read) -> http::Answer {
    let (method, path) = (head.method(), head.path());
    // Only this one has something in it.
    let most = if (method, path) == ("POST", "/drop/part") {
        answer::LONGEST
    } else {
        0
    };
    let is_known = answer::PATHS.contains(&(method, path));
    let reply = match http::whole(body, most) {
        Ok(body) if is_known => {
            let ask = Ask {
                method,
                path,
                query: head.query(),
                key: head.header(answer::KEY),
                body: &body,
            };
            answer::answer(own, &ask, now())
        }
        Ok(_) => answer::Reply::refusal(Refusal::Gone),
        Err(_) => answer::Reply::refusal(Refusal::Invalid),
    };
    http::Answer {
        status: reply.status,
        kind: reply.kind,
        headers: answer::HEADERS,
        body: reply.body,
    }
}

/// Reads and seals the parts of a drop
struct Source {
    list: Vec<u8>,
    items: Vec<Item>,
    /// The first part of each file
    firsts: Vec<u32>,
    secret: Key,
    drop: String,
}

impl Source {
    fn part(&self, number: u32) -> Result<Vec<u8>, Unread> {
        if number == 0 {
            return Ok(self.secret.seal(&self.drop, 0, &self.list));
        }
        // Empty files have the number of the next one, so the last with this number is the right one.
        let index = self
            .firsts
            .partition_point(|first| *first <= number)
            .checked_sub(1);
        let index = index.ok_or(Unread::Unreadable)?;
        let mut data = Vec::new();
        let place = u64::from(number - self.firsts[index]) * PART;
        self.items[index].read_at(place, PART, &mut data)?;
        Ok(self.secret.seal(&self.drop, number, &data))
    }
}

impl Link {
    fn is_stopped(&self) -> bool {
        lock(&self.state).is_stopped
    }

    /// Returns whether it can go on after that.
    fn rest(&self, time: Duration) -> bool {
        let end = Instant::now() + time;
        let mut state = lock(&self.state);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if state.is_stopped || left.is_zero() {
                return !state.is_stopped;
            }
            let waited = self.changed.wait_timeout(state, left);
            state = waited.expect("nobody panics with it").0;
        }
    }
}

fn view(link: &Link, port: Option<u16>) -> View {
    let state = lock(&link.state);
    let saved = &state.saved;
    let base = saved.place.as_ref().and_then(|place| match &place.url {
        Some(url) => Some(url.clone()),
        None => Some(format!("http://{}:{}/drop", own_address()?, port?)),
    });
    let drop = saved.place.as_ref().map_or("", |p| &p.drop);
    let is_ready = saved.phase == Phase::Ready;
    let name = |path: &PathBuf| line(&path.file_name().unwrap_or_default().to_string_lossy(), 60);
    View {
        id: link.id.clone(),
        ask: saved.ask,
        names: saved.paths.iter().take(3).map(name).collect(),
        files: saved.files.max(saved.paths.len()),
        phase: saved.phase,
        problem: saved.problem.clone(),
        waits: state.waits.clone(),
        link: base
            .filter(|_| is_ready)
            .map(|base| format!("{base}#{drop}.{}", saved.secret)),
        is_near: saved.place.as_ref().is_some_and(|p| p.url.is_none()),
        until: saved.until,
        uses: saved.uses,
        done: (u64::from(saved.sent) * PART).min(saved.bytes),
        total: saved.bytes,
        got: saved.got.clone(),
    }
}

fn understand(status: u16, body: Vec<u8>) -> Result<Vec<u8>, Trouble> {
    // A server has to say 200 before it has heard everything, so what counts is what comes then. It is always short.
    let short = &body[..body.len().min(200)];
    let answer: Value = serde_json::from_slice(short).unwrap_or_default();
    match answer["error"].as_str() {
        None if status == 200 => Ok(body),
        Some(word) => Err(Trouble::Refused(line(word, 20))),
        // Something before the server, such as a proxy that is starting
        None => Err(Trouble::Unreachable),
    }
}

// -- The server ---------------------------------------------------------------------------------------------

/// `byo-devices` asks its server for a place, as that knows it. What is in it goes there with `curl`.
pub struct Server {
    asker: Asker,
    /// For what is sent right now
    folder: PathBuf,
    next: AtomicU64,
}

impl Server {
    pub fn new(asker: Asker, folder: PathBuf) -> io::Result<Self> {
        // What was left by a crash
        let _ = fs::remove_dir_all(&folder);
        make_private(&folder)?;
        Ok(Self {
            asker,
            folder,
            next: AtomicU64::new(0),
        })
    }
}

/// Whether it can be the address of the page of a server
fn is_page(url: &str) -> bool {
    let host = url
        .strip_prefix("https://")
        // The server for trying things out, which is on this computer
        .or_else(|| {
            url.strip_prefix("http://")
                .filter(|rest| rest.starts_with("127.0.0.1:7840/"))
        })
        .and_then(|rest| rest.strip_suffix("/drop"));
    let is_fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':');
    host.is_some_and(|h| !h.is_empty() && h.len() <= 260 && h.chars().all(is_fine))
}

impl Shelf for Server {
    fn reserve(&self, wish: &Wish) -> Result<Place, Trouble> {
        let mut props: Vec<Prop> = vec![
            val("bytes", wish.bytes.to_string()),
            val("until", wish.until.to_string()),
            val("uses", wish.uses.to_string()),
        ];
        if wish.ask {
            props.push(flag("ask"));
        }
        let answer = self
            .asker
            .ask("web-drop", LINK, &props)
            .map_err(|_| Trouble::NoServer)?;
        match get(&answer, "error") {
            None => {}
            Some("offline") => return Err(Trouble::Unreachable),
            Some("full" | "busy") => return Err(Trouble::Refused("full".into())),
            Some(_) => return Err(Trouble::NoServer),
        }
        let some = |name: &str| get(&answer, name).unwrap_or_default().to_owned();
        let place = Place {
            url: Some(some("url")),
            drop: some("id"),
            key: some("key"),
        };
        let is_fine = is_page(&some("url")) && is_id(&place.drop) && !place.key.is_empty();
        is_fine.then_some(place).ok_or(Trouble::NoServer)
    }

    fn call(&self, url: &str, ask: &Ask<'_>) -> Result<Vec<u8>, Trouble> {
        let lost = |e: &dyn std::fmt::Display| {
            tracing::warn!("can't ask the server for a link: {e}");
            Trouble::Unreachable
        };
        let base = url.strip_suffix("/drop").ok_or(Trouble::NoServer)?;
        let body = match ask.method {
            "POST" => {
                let next = self.next.fetch_add(1, Ordering::Relaxed);
                let draft = Draft(self.folder.join(next.to_string()));
                store(&draft.0, ask.body).map_err(|e| lost(&e))?;
                Some(draft)
            }
            _ => None,
        };
        let request = web::Request {
            // It answers at once, so nothing waits for its permission to send more.
            headers: vec![format!("{}: {}", answer::KEY, ask.key), "Expect:".into()],
            largest: answer::LONGEST as u64,
            connect: Duration::from_secs(20),
            time: Duration::from_secs(280),
            ..web::Request::new(format!("{base}{}?{}", ask.path, ask.query), "BYO-OS")
        };
        let mut lines = request.settings();
        if let Some(draft) = &body {
            lines.push(format!(
                "upload-file = {}",
                web::quoted(&draft.0.to_string_lossy())
            ));
            lines.push("request = \"POST\"".into());
        }
        lines.push("write-out = \"\\n%{http_code}\"".into());
        let curl = component::program("curl").ok_or_else(|| lost(&"curl isn't installed"))?;
        let mut child = Command::new(curl)
            .args(["-q", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| lost(&e))?;
        // The key is in there, so it must not be in the arguments.
        let said = child
            .stdin
            .take()
            .map(|mut to| to.write_all(lines.join("\n").as_bytes()));
        let mut answer = Vec::new();
        let heard = child.stdout.take().map(|from| {
            let most = answer::LONGEST as u64 + 100;
            from.take(most).read_to_end(&mut answer)
        });
        let end = child.wait();
        let is_fine =
            matches!((said, heard, end), (Some(Ok(())), Some(Ok(_)), Ok(end)) if end.success());
        let at = answer.iter().rposition(|b| *b == b'\n').filter(|_| is_fine);
        let at = at.ok_or(Trouble::Unreachable)?;
        let status = std::str::from_utf8(&answer[at + 1..])
            .ok()
            .and_then(|s| s.parse().ok());
        answer.truncate(at);
        understand(status.unwrap_or(0), answer)
    }
}

/// Gone when it is dropped
struct Draft(PathBuf);

impl Drop for Draft {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
#[path = "links/tests.rs"]
mod tests;
