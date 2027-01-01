//! Has the Syncthings do what people have chosen, and knows how it is with each folder. It has a thread of its own, as much of
//! this takes a moment.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use std::{fs, io};

use byo_transfer::door::{self, Dial, Error, Peer, What, lock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::afar::Shared;
use crate::config::{All, Folder, Folders, Hosted, May};
use crate::leave::{self, Outcome};
use crate::store::{self, Answer, Keys, Wish};
use crate::sync::ignores::{self, Found, MANY};
use crate::sync::model::{Guard, Situation, State, Status, describe};
use crate::sync::plan::{Facts, Other, Plan, Stored, Want, about, device_json, plan, right};
use crate::sync::process::{Program, Running};
use crate::sync::rest::Rest;
use crate::sync::tunnel::{Cables, Door, receive};
use crate::sync::{First, Hello, Which, is_syncthing_id};
use byo_kit::tr;

/// How often folders are looked through for what to leave out
const LOOK: Duration = Duration::from_secs(3600);
/// What Syncthing tells us as it happens
const EVENTS: &str = "FolderSummary,StateChanged,DeviceConnected,DeviceDisconnected,FolderErrors,FolderWatchStateChanged,\
                      LocalIndexUpdated";

/// A device that `byo-devices` knows
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub peer: Peer,
    pub is_online: bool,
}

pub enum Do {
    /// Another folder or member, or another setting
    Again,
    Devices(Vec<Known>),
    /// What a device lets us open now, or nothing if nobody knows
    Shares(String, Option<Vec<Shared>>),
    Metered(bool),
    Hello(Peer, Hello),
    /// Our last hello didn't get there, so it has to be said again.
    Unsaid(String),
    Wish(Peer, Wish, Sender<Answer>),
    /// What people have answered to that, by the device and the folder
    Host(String, String, bool),
    /// Bring files back that were deleted in a folder since a time.
    Restore(String, u64),
    /// This device was signed out. Delete these copies, by the IDs of their folders, and all else that we know.
    Leave(Vec<(String, PathBuf)>),
    Stop,

    // From threads of our own
    Started(Which, io::Result<Running>),
    Events(Which, u64, io::Result<Vec<Value>>),
    Found(String, Found),
    Stored(String, String, Result<Answer, Error>),
}

/// How it is with a folder that is synchronized
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub state: State,
    pub text: String,
    pub status: Status,
    pub conflicts: Vec<String>,
    /// Repositories that are left out
    pub left_out: Vec<String>,
}

/// What the service hears
#[derive(Debug, Clone)]
pub enum Tell {
    Seen(BTreeMap<String, Seen>),
    /// Many files were deleted in a folder: how many, and since when.
    Vanished(String, u64, u64),
    Restored(String, Result<usize, String>),
    /// Someone asks whether they can keep an encrypted copy here.
    Asked(Peer, Wish),
    /// These copies are gone, or stay for good.
    Left(Vec<String>),
}

/// What stays over a restart. Without it, Syncthing would forget folders until others have said hello again, and then read all
/// of their files once more.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Remembered {
    /// By the devices, with whether they are one's own, and else whose they are
    hellos: BTreeMap<String, (bool, String, Hello)>,
    /// The folder, the device, and the ID of its Syncthing
    stored: Vec<(String, String, String)>,
}

/// Where streams for a Syncthing may go, by the device that they are from
type Gates = Mutex<HashMap<(String, Which), (u16, Option<Arc<AtomicU64>>)>>;

#[derive(Default)]
struct Instance {
    running: Option<Running>,
    is_starting: bool,
    /// After an error, when to try again
    retry: Option<Instant>,
    trouble: Option<String>,
    /// Counts how often it was started, so that events of an older one don't matter
    round: u64,
    /// What it has been told
    has: Plan,
    /// For each device that we connect to, by the ID of its Syncthing
    doors: BTreeMap<String, Door>,
    connected: HashSet<String>,
    statuses: BTreeMap<String, Status>,
}

/// What we know about a folder besides what Syncthing says
#[derive(Default)]
struct Watched {
    found: Option<Found>,
    looked: Option<Instant>,
    is_looking: bool,
    /// Something has changed while we were looking.
    is_outdated: bool,
    told: Vec<String>,
    guard: Guard,
    /// Bytes to go, and when that was
    speed: Option<(Instant, u64)>,
    rate: u64,
    /// When something has last come or gone, in seconds since 1970
    last: Option<u64>,
}

pub struct Manager {
    folders: Arc<Folders>,
    dial: Arc<dyn Dial>,
    cables: Arc<Cables>,
    gates: Arc<Gates>,
    state: PathBuf,
    keys: Keys,
    sender: Sender<Do>,
    tell: Box<dyn Fn(Tell) + Send>,
    program: Option<Program>,
    looked_for_program: Option<Instant>,
    instances: BTreeMap<Which, Instance>,
    others: BTreeMap<String, Other>,
    online: HashSet<String>,
    said: HashMap<String, Hello>,
    /// Those that have said hello since they are online
    heard: HashSet<String>,
    stored: BTreeMap<(String, String), Stored>,
    /// Why there is no encrypted copy at a device
    refused: BTreeMap<(String, String), String>,
    asked_store: HashMap<(String, String), Instant>,
    /// Those that people were asked about already
    wishes: BTreeMap<(String, String), (Peer, Wish)>,
    denied: HashSet<(String, String)>,
    watched: BTreeMap<String, Watched>,
    is_metered: bool,
    seen: BTreeMap<String, Seen>,
    remembered: Remembered,
    /// Before `byo-devices` has said who is there, nobody knows what should be.
    has_devices: bool,
    /// Copies to delete, once no Syncthing runs any more
    leaving: Option<Vec<(String, PathBuf)>>,
    /// Those that are ending right now
    ending: Vec<JoinHandle<()>>,
}

/// What the rest of the daemon needs of it
#[derive(Clone)]
pub struct Handle {
    pub sender: Sender<Do>,
    cables: Arc<Cables>,
    gates: Arc<Gates>,
}

impl Handle {
    pub fn tell(&self, what: Do) {
        let _ = self.sender.send(what);
    }

    /// A stream of the service `sync` or `sync-store` that another device has opened
    pub fn answer(&self, peer: &Peer, what: What, mut stream: UnixStream) {
        let result = self.answer_first(peer, what, &mut stream);
        let result = result.and_then(|tunnel| match tunnel {
            Some((which, (port, budget))) => {
                stream.set_read_timeout(None)?;
                let who = (&*peer.device, which);
                receive(&self.cables, who, stream, port, budget)
            }
            None => Ok(()),
        });
        if let Err(e) = result {
            tracing::debug!("a stream for Syncthing has ended: {e}");
        }
    }

    #[expect(clippy::type_complexity)]
    fn answer_first(
        &self,
        peer: &Peer,
        what: What,
        stream: &mut UnixStream,
    ) -> io::Result<Option<(Which, (u16, Option<Arc<AtomicU64>>))>> {
        stream.set_read_timeout(Some(Duration::from_secs(60)))?;
        let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
        // Each feature only gets to what it is about.
        match (door::read(stream)?, what) {
            (First::Hello(hello), What::Sync) => {
                self.tell(Do::Hello(peer.clone(), hello.checked()));
                Ok(None)
            }
            (First::Store(wish), What::Store) => {
                let (sender, answer) = channel();
                self.tell(Do::Wish(peer.clone(), wish, sender));
                let answer = answer.recv_timeout(Duration::from_secs(30));
                door::write(stream, &answer.unwrap_or(Answer::Waiting))?;
                Ok(None)
            }
            (First::Tunnel(which), _) => {
                let is_right = match which {
                    Which::Own => what == What::Sync && peer.own,
                    Which::Others => what == What::Sync,
                    Which::Store => what == What::Store,
                };
                let key = (peer.device.clone(), which);
                let gate = lock(&self.gates).get(&key).cloned();
                match gate.filter(|_| is_right) {
                    Some(gate) => Ok(Some((which, gate))),
                    None => Err(denied()),
                }
            }
            _ => Err(denied()),
        }
    }
}

/// Begin with nothing running. It only starts a Syncthing once a folder needs one. After [`Do::Stop`], the thread ends once
/// all of them have.
pub fn start(
    folders: Arc<Folders>,
    dial: Arc<dyn Dial>,
    state: PathBuf,
    tell: Box<dyn Fn(Tell) + Send>,
) -> (Handle, JoinHandle<()>) {
    let (sender, todo) = channel();
    let (cables, gates) = (Arc::new(Cables::default()), Arc::new(Gates::default()));
    let handle = Handle {
        sender: sender.clone(),
        cables: cables.clone(),
        gates: gates.clone(),
    };
    let changes = sender.clone();
    folders.listen(move || changes.send(Do::Again).is_ok());
    let mut manager = Manager {
        folders,
        dial,
        cables,
        gates,
        keys: Keys(state.join("keys")),
        state,
        sender,
        tell,
        program: None,
        looked_for_program: None,
        instances: Which::ALL.map(|w| (w, Instance::default())).into(),
        others: BTreeMap::new(),
        online: HashSet::new(),
        said: HashMap::new(),
        heard: HashSet::new(),
        stored: BTreeMap::new(),
        refused: BTreeMap::new(),
        asked_store: HashMap::new(),
        wishes: BTreeMap::new(),
        denied: HashSet::new(),
        watched: BTreeMap::new(),
        is_metered: false,
        seen: BTreeMap::new(),
        remembered: Remembered::default(),
        has_devices: false,
        leaving: None,
        ending: Vec::new(),
    };
    manager.load();
    let thread = thread::spawn(move || manager.run(&todo));
    (handle, thread)
}

fn now() -> u64 {
    byo_transfer::send::now()
}

impl Manager {
    fn run(&mut self, todo: &Receiver<Do>) {
        loop {
            match todo.recv_timeout(Duration::from_secs(5)) {
                Ok(Do::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(what) => self.hear(what),
                Err(RecvTimeoutError::Timeout) => {}
            }
            // Whatever has come meanwhile is one change.
            while let Ok(what) = todo.try_recv() {
                if matches!(what, Do::Stop) {
                    return;
                }
                self.hear(what);
            }
            self.go_on();
        }
    }

    fn hear(&mut self, what: Do) {
        match what {
            Do::Again | Do::Stop => {}
            Do::Devices(all) => self.devices(all),
            Do::Shares(device, all) => {
                let other = self.others.entry(device).or_default();
                // Without a connection, what was known still counts.
                other.has_said = all.is_some();
                if let Some(all) = all {
                    other.shares = all.into_iter().map(|s| (s.id, s.may)).collect();
                }
            }
            Do::Metered(is_metered) => self.is_metered = is_metered,
            Do::Hello(peer, hello) => self.hello(peer, hello),
            Do::Unsaid(device) => drop(self.said.remove(&device)),
            Do::Wish(peer, wish, answer) => {
                let _ = answer.send(self.wish(peer, wish));
            }
            Do::Host(device, folder, is_yes) => self.host(&device, &folder, is_yes),
            Do::Restore(folder, since) => {
                let result = self.restore(&folder, since).map_err(|e| e.to_string());
                (self.tell)(Tell::Restored(folder, result));
            }
            Do::Leave(copies) => self.leaving = Some(copies),
            Do::Started(which, result) => self.started(which, result),
            Do::Events(which, round, events) => self.events(which, round, events),
            Do::Found(folder, found) => {
                let watched = self.watched.entry(folder).or_default();
                watched.is_looking = false;
                let is_outdated = std::mem::take(&mut watched.is_outdated);
                watched.looked = (!is_outdated).then(Instant::now);
                watched.found = Some(found);
            }
            Do::Stored(folder, device, result) => self.stored(folder, device, result),
        }
    }

    fn devices(&mut self, all: Vec<Known>) {
        self.has_devices = true;
        let before = std::mem::take(&mut self.online);
        let ids: HashSet<&String> = all.iter().map(|k| &k.peer.device).collect();
        self.others.retain(|id, _| ids.contains(id));
        for known in all {
            let id = known.peer.device.clone();
            let other = self.others.entry(id.clone()).or_default();
            if other.peer != known.peer {
                // It could belong to someone else now, so nothing that it has said counts.
                if other.peer.own != known.peer.own || other.peer.person != known.peer.person {
                    other.hello = Hello::default();
                }
                other.peer = known.peer;
            }
            if known.is_online {
                if !before.contains(&id) {
                    // Both compare what they have on each new connection.
                    self.said.remove(&id);
                    self.heard.remove(&id);
                    // Its Syncthing could be a new one.
                    self.asked_store.retain(|(_, device), _| *device != id);
                }
                self.online.insert(id);
            } else {
                other.has_said = false;
            }
        }
    }

    fn hello(&mut self, peer: Peer, hello: Hello) {
        let other = self.others.entry(peer.device.clone()).or_default();
        // The connection knows best who it is.
        other.peer = Peer {
            feature: String::new(),
            ..peer
        };
        if hello.asks {
            self.said.remove(&other.peer.device);
        }
        self.heard.insert(other.peer.device.clone());
        other.hello = Hello {
            asks: false,
            ..hello
        };
    }

    fn load(&mut self) {
        let text = fs::read(self.state.join("known.json")).unwrap_or_default();
        let known: Remembered = serde_json::from_slice(&text).unwrap_or_default();
        for (device, (own, person, hello)) in &known.hellos {
            let peer = Peer {
                device: device.clone(),
                own: *own,
                person: person.clone(),
                ..Peer::default()
            };
            let other = Other {
                peer,
                hello: hello.clone(),
                ..Other::default()
            };
            self.others.insert(device.clone(), other);
        }
        for (folder, device, syncthing) in &known.stored {
            if let Some(password) = self.keys.find(folder, device) {
                let stored = Stored {
                    syncthing: syncthing.clone(),
                    password,
                };
                self.stored.insert((folder.clone(), device.clone()), stored);
            }
        }
        self.remembered = known;
    }

    fn save(&mut self) {
        let is_known = |o: &&Other| o.hello != Hello::default();
        let hellos = self.others.values().filter(is_known).map(|o| {
            let peer = &o.peer;
            (
                peer.device.clone(),
                (peer.own, peer.person.clone(), o.hello.clone()),
            )
        });
        let stored = self.stored.iter();
        let stored = stored.map(|((f, d), s)| (f.clone(), d.clone(), s.syncthing.clone()));
        let new = Remembered {
            hellos: hellos.collect(),
            stored: stored.collect(),
        };
        if new == self.remembered {
            return;
        }
        let text = serde_json::to_vec(&new).map_err(io::Error::from);
        let path = self.state.join("known.json");
        match text.and_then(|t| byo_kit::files::store(&path, t)) {
            Ok(()) => self.remembered = new,
            Err(e) => tracing::warn!("can't write {}: {e}", path.display()),
        }
    }

    // -- What should be ---------------------------------------------------------------------------

    fn may(&self) -> impl Fn(&Folder, &Peer) -> May + use<> {
        let folders = self.folders.clone();
        move |folder, peer| {
            let mut all = folders.of(peer).into_iter();
            all.find(|(f, _)| f.id == folder.id)
                .map_or(May::Nothing, |(_, may)| may)
        }
    }

    fn plan(&self, which: Which) -> Plan {
        let all = self.folders.all();
        let may = self.may();
        let facts = Facts {
            all: &all,
            others: &self.others,
            may: &may,
            stored: &self.stored,
            is_paused: self.is_metered,
        };
        plan(&facts, which)
    }

    /// Compare what is with what should be, and do what is missing.
    fn go_on(&mut self) {
        self.ending.retain(|e| !e.is_finished());
        if let Some(copies) = self.leaving.take() {
            // One that is starting would still have the folders.
            if self.instances.values().any(|i| i.is_starting) {
                self.leaving = Some(copies);
                return;
            }
            self.leave(copies);
        }
        if !self.has_devices {
            return;
        }
        self.remember();
        let plans = Which::ALL.map(|w| (w, self.plan(w)));
        for (which, plan) in &plans {
            self.look_at(plan);
            self.run_instance(*which, plan);
        }
        self.read_missing();
        self.set_gates();
        self.say_hello();
        self.ask_hosts();
        self.save();
        self.show();
    }

    /// Forget everyone, and delete what was synchronized. While a Syncthing runs, it would delete that everywhere.
    fn leave(&mut self, copies: Vec<(String, PathBuf)>) {
        lock(&self.gates).clear();
        self.cables.cut(|_, _| true);
        let mut lists = Vec::new();
        for instance in self.instances.values_mut() {
            for (id, want) in &instance.has.folders {
                let told = self.watched.get(id).map(|w| w.told.clone());
                lists.push((want.path.clone(), told.unwrap_or_default()));
            }
            let round = instance.round + 1;
            // This waits until it has ended.
            *instance = Instance {
                round,
                ..Instance::default()
            };
        }
        for ending in self.ending.drain(..) {
            let _ = ending.join();
        }
        for (path, told) in lists {
            remove_list(&path, &told);
        }
        let mine: Vec<PathBuf> = self
            .folders
            .all()
            .folders
            .into_iter()
            .map(|f| f.path)
            .collect();
        // The originals here stay, but nobody is a member any more.
        if let Err(e) = self.folders.change(|all| *all = All::default()) {
            tracing::warn!("{e}");
        }
        leave::forget(&self.state);
        let mut done = Vec::new();
        for (id, path) in copies {
            if leave::delete(&path, self.folders.home(), &mine) != Outcome::Later {
                done.push(id);
            }
        }
        self.others.clear();
        self.online.clear();
        self.said.clear();
        self.heard.clear();
        self.stored.clear();
        self.refused.clear();
        self.asked_store.clear();
        self.wishes.clear();
        self.denied.clear();
        self.watched.clear();
        self.seen.clear();
        self.remembered = Remembered::default();
        self.has_devices = false;
        (self.tell)(Tell::Seen(BTreeMap::new()));
        (self.tell)(Tell::Left(done));
    }

    /// What others say about folders that are kept here is written down for the time when they aren't there.
    fn remember(&mut self) {
        let mut new = HashMap::new();
        for kept in self.folders.all().kept {
            let Some(from) = self.others.get(&kept.from) else {
                continue;
            };
            let may = from.shares.get(&kept.id).filter(|_| from.has_said);
            // The device that has the folder says which of its Syncthings has it.
            let about = from.hello.folders.iter().find(|a| a.id == kept.id);
            let which = about.map(|a| a.which).filter(|w| *w != Which::Store);
            let now = (may.copied().unwrap_or(kept.may), which.or(kept.which));
            if now != (kept.may, kept.which) {
                new.insert(kept.id, now);
            }
        }
        if new.is_empty() {
            return;
        }
        let result = self.folders.change(|all| {
            for kept in &mut all.kept {
                if let Some(now) = new.get(&kept.id) {
                    (kept.may, kept.which) = *now;
                }
            }
        });
        if let Err(e) = result {
            tracing::warn!("{e}");
        }
    }

    /// Find out what to leave out, before anything of a folder is synchronized and from time to time.
    fn look_at(&mut self, plan: &Plan) {
        for (id, want) in &plan.folders {
            let watched = self.watched.entry(id.clone()).or_default();
            let is_old = watched.looked.is_none_or(|l| l.elapsed() > LOOK);
            if is_old && !watched.is_looking && want.path.is_dir() {
                watched.is_looking = true;
                let (id, path, sender) = (id.clone(), want.path.clone(), self.sender.clone());
                let repositories = want.repositories;
                thread::spawn(move || {
                    let found = ignores::look(&path, repositories);
                    let _ = sender.send(Do::Found(id, found));
                });
            }
        }
    }

    fn find_program(&mut self) {
        let last = self.looked_for_program;
        let is_old = last.is_none_or(|t| t.elapsed() > Duration::from_secs(30));
        // Someone may have installed it, or another version.
        let is_wrong = self.instances.values().any(|i| i.trouble.is_some());
        if is_old && (self.program.is_none() || is_wrong) {
            self.looked_for_program = Some(Instant::now());
            self.program = Program::find();
        }
    }

    fn run_instance(&mut self, which: Which, plan: &Plan) {
        let is_needed = !plan.folders.is_empty() || self.is_wanted(which);
        if is_needed {
            self.find_program();
        }
        let program = self.program.clone();
        let home = self.state.join("sync").join(which.word());
        let Some(instance) = self.instances.get_mut(&which) else {
            return;
        };
        if instance.running.as_mut().is_some_and(|r| !r.is_running()) {
            tracing::warn!("the Syncthing for {} has ended", which.word());
            instance.running = None;
            instance.retry = Some(Instant::now() + Duration::from_secs(10));
        }
        if !is_needed {
            if let Some(running) = instance.running.take() {
                *instance = Instance {
                    round: instance.round + 1,
                    ..Instance::default()
                };
                // It takes its time.
                self.ending.push(thread::spawn(move || drop(running)));
            }
            return;
        }
        if instance.running.is_some() {
            if let Err(e) = self.apply(which, plan) {
                tracing::warn!("Syncthing doesn't do what it should: {e}");
            }
            return;
        }
        if instance.is_starting || instance.retry.is_some_and(|r| r > Instant::now()) {
            return;
        }
        instance.trouble = match &program {
            None => Some(tr!("Syncthing isn’t installed.").into()),
            Some(p) if !p.is_enough(which) => {
                Some(tr!("Folders with others need Syncthing 2.2 or later.").into())
            }
            Some(_) => None,
        };
        let Some(program) = program.filter(|_| instance.trouble.is_none()) else {
            return;
        };
        instance.is_starting = true;
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = Running::start(&program, which, &home);
            // If nobody waits for it any more, it ends right away.
            let _ = sender.send(Do::Started(which, result));
        });
    }

    /// Others need our ID before there is anything to synchronize.
    fn is_wanted(&self, which: Which) -> bool {
        let all = self.folders.all();
        let may = self.may();
        match which {
            Which::Store => false,
            _ => {
                all.kept.iter().any(|k| k.which == Some(which))
                    || self.others.values().any(|o| {
                        let ours = about(&all, &o.peer, &may);
                        let mut theirs = o.hello.folders.iter();
                        theirs.any(|f| f.which == which && ours.contains(f))
                    })
                    || (which == Which::Others && all.folders.iter().any(|f| !f.stored.is_empty()))
            }
        }
    }

    fn started(&mut self, which: Which, result: io::Result<Running>) {
        let Some(instance) = self.instances.get_mut(&which) else {
            return;
        };
        instance.is_starting = false;
        match result {
            Ok(running) => {
                instance.round += 1;
                instance.trouble = None;
                let (rest, round) = (running.rest.clone(), instance.round);
                let sender = self.sender.clone();
                thread::spawn(move || listen(&rest, which, round, &sender));
                instance.has = Plan::default();
                instance.connected.clear();
                instance.statuses.clear();
                instance.running = Some(running);
                if let Err(e) = self.forget_unknown(which) {
                    tracing::warn!("can't see what Syncthing has: {e}");
                }
            }
            Err(e) => {
                tracing::warn!("Syncthing can't be started: {e}");
                instance.trouble = Some(tr!("Syncthing can’t be started.").into());
                instance.retry = Some(Instant::now() + Duration::from_secs(60));
            }
        }
    }

    /// What it still has from before, although nobody wants that now, goes first.
    fn forget_unknown(&mut self, which: Which) -> io::Result<()> {
        let plan = self.plan(which);
        let Some(running) = self.instances.get(&which).and_then(|i| i.running.as_ref()) else {
            return Ok(());
        };
        let list = |path: &str, key: &str| -> io::Result<Vec<String>> {
            let all = running.rest.get(path)?;
            let all = all.as_array().into_iter().flatten();
            Ok(all
                .filter_map(|v| Some(v[key].as_str()?.to_owned()))
                .collect())
        };
        for id in list("/rest/config/folders", "id")? {
            if !plan.folders.contains_key(&id) {
                running.rest.delete(&format!("/rest/config/folders/{id}"))?;
            }
        }
        for id in list("/rest/config/devices", "deviceID")? {
            if id != running.id && !plan.devices.contains_key(&id) {
                running.rest.delete(&format!("/rest/config/devices/{id}"))?;
            }
        }
        Ok(())
    }

    /// Tell Syncthing what is different.
    fn apply(&mut self, which: Which, plan: &Plan) -> io::Result<()> {
        let Some(instance) = self.instances.get_mut(&which) else {
            return Ok(());
        };
        let Some(running) = &instance.running else {
            return Ok(());
        };
        let rest = &running.rest;
        // First what nobody may have any more
        let gone: Vec<String> = instance.has.folders.keys().cloned().collect();
        for id in gone.into_iter().filter(|id| !plan.folders.contains_key(id)) {
            rest.delete(&format!("/rest/config/folders/{id}"))?;
            if let Some(want) = instance.has.folders.remove(&id) {
                let told = self.watched.get(&id).map_or(&[][..], |w| &w.told);
                remove_list(&want.path, told);
            }
            instance.statuses.remove(&id);
        }
        for (id, (device, is_untrusted)) in &plan.devices {
            if instance.has.devices.get(id) == Some(&(device.clone(), *is_untrusted)) {
                continue;
            }
            // Whoever has the smaller ID connects to the other one. For encrypted copies, it is always the owner, who is
            // the only one that the other side allows it.
            let (service, there) = match is_untrusted {
                true => (What::Store, Which::Store),
                false => (What::Sync, which),
            };
            let is_ours = match which {
                Which::Store => false,
                _ => *is_untrusted || running.id < *id,
            };
            let mut port = None;
            if is_ours {
                let (dial, cables) = (self.dial.clone(), self.cables.clone());
                let door = Door::open(dial, cables, device.clone(), there, service)?;
                port = Some(door.port);
                instance.doors.insert(id.clone(), door);
            }
            let json = device_json(id, *is_untrusted, port);
            rest.put(&format!("/rest/config/devices/{id}"), &json)?;
            let device = (device.clone(), *is_untrusted);
            instance.has.devices.insert(id.clone(), device);
        }
        for (id, want) in &plan.folders {
            let watched = self.watched.entry(id.clone()).or_default();
            let Some(found) = &watched.found else {
                // Nothing begins before it is known what to leave out.
                continue;
            };
            let known = instance.has.folders.get(id);
            let path = format!("/rest/config/folders/{id}");
            let to_json = |want: &Want| want.to_json(id, &running.id, which == Which::Own);
            if known.is_none() {
                let paused = Want {
                    is_paused: true,
                    ..want.clone()
                };
                rest.put(&path, &to_json(&paused))?;
                watched.told.clear();
            }
            if watched.told != found.patterns && which != Which::Store {
                let lines = json!({"ignore": found.patterns});
                rest.post(&format!("/rest/db/ignores?folder={id}"), Some(&lines))?;
                watched.told.clone_from(&found.patterns);
            }
            if known != Some(want) {
                rest.put(&path, &to_json(want))?;
                instance.has.folders.insert(id.clone(), want.clone());
            }
        }
        let gone: Vec<String> = instance.has.devices.keys().cloned().collect();
        for id in gone.into_iter().filter(|id| !plan.devices.contains_key(id)) {
            rest.delete(&format!("/rest/config/devices/{id}"))?;
            instance.has.devices.remove(&id);
            instance.doors.remove(&id);
            instance.connected.remove(&id);
        }
        Ok(())
    }

    /// Who may connect to which of ours. Connections of others end at once.
    fn set_gates(&mut self) {
        let all = self.folders.all();
        let mut new = HashMap::new();
        let mut leaving = HashSet::new();
        for (which, instance) in &self.instances {
            let Some(running) = &instance.running else {
                continue;
            };
            for (device, is_untrusted) in instance.has.devices.values() {
                if *is_untrusted {
                    leaving.insert((device.clone(), Which::Store));
                    continue;
                }
                let budget = (*which == Which::Store).then(|| {
                    let theirs = all.hosted.iter().filter(|h| h.from == *device);
                    let left = theirs.map(|h| {
                        let used = instance.statuses.get(&h.id).map_or(0, |s| s.bytes);
                        store::budget(h.quota, used)
                    });
                    Arc::new(AtomicU64::new(left.fold(0, u64::saturating_add)))
                });
                new.insert((device.clone(), *which), (running.port, budget));
            }
        }
        let mut gates = lock(&self.gates);
        for (key, (port, budget)) in new.iter_mut() {
            // It counts down while it is used, so it isn't renewed with every look.
            if let Some((known, before)) = gates.get(key)
                && known == port
                && let (Some(before), Some(now)) = (before, &budget)
            {
                let order = std::sync::atomic::Ordering::SeqCst;
                // If it was used up, that has ended the connection, and there may be room again by now.
                if self.cables.has(&key.0, key.1) {
                    before.fetch_min(now.load(order), order);
                    *budget = Some(before.clone());
                }
            }
        }
        *gates = new;
        self.cables.cut(|device, which| {
            let key = (device.to_owned(), which);
            !gates.contains_key(&key) && !leaving.contains(&key)
        });
    }

    // -- Others ---------------------------------------------------------------------------------------

    fn hello_for(&self, peer: &Peer) -> Hello {
        let folders = about(&self.folders.all(), peer, &self.may());
        let id = |which: Which| {
            // Nobody needs to know it who has nothing to do with it.
            let is_used = folders.iter().any(|f| f.which == which);
            let running = self.instances.get(&which)?.running.as_ref()?;
            is_used.then(|| running.id.clone())
        };
        Hello {
            own: id(Which::Own).filter(|_| peer.own),
            others: id(Which::Others),
            folders,
            asks: false,
        }
    }

    /// Say what we have to all whom it is about, if they haven't heard it yet.
    fn say_hello(&mut self) {
        let all = self.folders.all();
        for id in self.online.clone() {
            let Some(other) = self.others.get(&id) else {
                continue;
            };
            let hello = self.hello_for(&other.peer);
            let is_about = !hello.folders.is_empty() || all.kept.iter().any(|k| k.from == id);
            let before = self.said.get(&id);
            // If nothing is left, that has to be said, too.
            if before == Some(&hello) || (!is_about && before.is_none()) {
                continue;
            }
            self.said.insert(id.clone(), hello.clone());
            let hello = Hello {
                asks: !self.heard.contains(&id),
                ..hello
            };
            let (dial, sender) = (self.dial.clone(), self.sender.clone());
            thread::spawn(move || {
                for pause in [0, 2, 10, 60] {
                    thread::sleep(Duration::from_secs(pause));
                    let result = dial.open(&id, What::Sync).and_then(|mut stream| {
                        Ok(door::write(&mut stream, &First::Hello(hello.clone()))?)
                    });
                    match result {
                        Ok(()) => return,
                        Err(e) => tracing::debug!("can't say hello to {id}: {e}"),
                    }
                }
                let _ = sender.send(Do::Unsaid(id));
            });
        }
    }

    /// Ask those who should keep encrypted copies, until they have answered.
    fn ask_hosts(&mut self) {
        let Some(own) = self.instances.get(&Which::Others) else {
            return;
        };
        let Some(running) = &own.running else {
            return;
        };
        for folder in self.folders.all().folders {
            for device in &folder.stored {
                let key = (folder.id.clone(), device.clone());
                let is_asked = self.asked_store.get(&key);
                let is_early = is_asked.is_some_and(|a| a.elapsed() < Duration::from_secs(60));
                let is_done = self.stored.contains_key(&key) && is_asked.is_some();
                if !self.online.contains(device) || is_early || is_done {
                    continue;
                }
                self.asked_store.insert(key, Instant::now());
                let bytes = own.statuses.get(&folder.id).map(|s| s.bytes);
                let (dial, sender) = (self.dial.clone(), self.sender.clone());
                let (device, id, path) = (device.clone(), folder.id.clone(), folder.path.clone());
                let syncthing = running.id.clone();
                thread::spawn(move || {
                    let wish = Wish {
                        folder: id.clone(),
                        syncthing,
                        bytes: bytes.unwrap_or_else(|| size_of(&path, 0)),
                    };
                    let answer = dial.open(&device, What::Store).and_then(|mut stream| {
                        door::write(&mut stream, &First::Store(wish))?;
                        Ok(door::read(&mut stream)?)
                    });
                    let _ = sender.send(Do::Stored(id, device, answer));
                });
            }
        }
    }

    fn stored(&mut self, folder: String, device: String, result: Result<Answer, Error>) {
        let key = (folder, device);
        let why = match result {
            Ok(Answer::Accepted { syncthing, .. }) if is_syncthing_id(&syncthing) => {
                match self.keys.get(&key.0, &key.1) {
                    Ok(password) => {
                        self.refused.remove(&key);
                        let stored = Stored {
                            syncthing,
                            password,
                        };
                        self.stored.insert(key, stored);
                        return;
                    }
                    Err(e) => tr!(
                        "The password of the encrypted copy can’t be read: {error}.",
                        error = e
                    ),
                }
            }
            Ok(Answer::Refused) => {
                self.stored.remove(&key);
                tr!("The encrypted copy isn’t wanted there.").into()
            }
            Ok(Answer::Full) => {
                tr!("There isn’t enough space for the encrypted copy there.").into()
            }
            Err(Error::Denied | Error::Unanswered) => {
                tr!("The encrypted copy isn’t allowed there.").into()
            }
            // They are asked, or it isn't there right now.
            Ok(_) | Err(_) => return,
        };
        self.refused.insert(key, why);
    }

    /// Someone would like to keep an encrypted copy here.
    fn wish(&mut self, peer: Peer, wish: Wish) -> Answer {
        let all = self.folders.all();
        let is_ours = all.folders.iter().any(|f| f.id == wish.folder)
            || all.kept.iter().any(|k| k.id == wish.folder);
        if is_ours || !door::is_id(&wish.folder) || !is_syncthing_id(&wish.syncthing) {
            return Answer::Refused;
        }
        let key = (peer.device.clone(), wish.folder.clone());
        if let Some(hosted) = all.hosted.iter().find(|h| h.id == wish.folder) {
            if hosted.from != peer.device {
                return Answer::Refused;
            }
            if hosted.owner != wish.syncthing {
                let _ = self.folders.change(|all| {
                    for hosted in all.hosted.iter_mut().filter(|h| h.id == wish.folder) {
                        hosted.owner.clone_from(&wish.syncthing);
                    }
                });
            }
            if hosted.is_full || wish.bytes > hosted.quota {
                return Answer::Full;
            }
            // Its Syncthing may not run yet.
            let running = self.instances.get(&Which::Store);
            let running = running.and_then(|i| i.running.as_ref());
            return match running {
                Some(running) => Answer::Accepted {
                    syncthing: running.id.clone(),
                    quota: hosted.quota,
                },
                None => Answer::Waiting,
            };
        }
        if self.denied.contains(&key) {
            return Answer::Refused;
        }
        let quota = store::quota_for(wish.bytes);
        let room = byo_transfer::outside::room(&self.state);
        if room.is_some_and(|room| room < quota.saturating_add(byo_transfer::outside::RESERVE)) {
            return Answer::Full;
        }
        // Nobody is asked about more than a few things at once.
        if !self.wishes.contains_key(&key) && self.wishes.len() < 5 {
            self.wishes.insert(key, (peer.clone(), wish.clone()));
            (self.tell)(Tell::Asked(peer, wish));
        }
        Answer::Waiting
    }

    fn host(&mut self, device: &str, folder: &str, is_yes: bool) {
        let key = (device.to_owned(), folder.to_owned());
        let Some((peer, wish)) = self.wishes.remove(&key) else {
            return;
        };
        if !is_yes {
            self.denied.insert(key);
            return;
        }
        // Its name here says nothing about it, as nobody here can know what it is.
        let path = self.state.join("hosted").join(folder);
        if let Err(e) = byo_kit::folders::make_private(&path) {
            tracing::warn!("can't make a folder for an encrypted copy: {e}");
            return;
        }
        let new = Hosted {
            id: folder.to_owned(),
            from: device.to_owned(),
            name: match &*peer.person_name {
                "" => peer.name.clone(),
                name => name.to_owned(),
            },
            path,
            quota: store::quota_for(wish.bytes),
            is_full: false,
            owner: wish.syncthing,
        };
        if let Err(e) = self.folders.change(|all| all.hosted.push(new)) {
            tracing::warn!("{e}");
        }
    }

    // -- How it is ------------------------------------------------------------------------------------

    fn events(&mut self, which: Which, round: u64, events: io::Result<Vec<Value>>) {
        let Some(instance) = self.instances.get_mut(&which) else {
            return;
        };
        if instance.round != round {
            return;
        }
        let Ok(events) = events else {
            if let Err(e) = self.read_all(which) {
                tracing::debug!("Syncthing doesn't answer: {e}");
            }
            return;
        };
        for event in events {
            let data = &event["data"];
            let text = |name: &str| data[name].as_str().unwrap_or_default().to_owned();
            match event["type"].as_str().unwrap_or_default() {
                "FolderSummary" => {
                    let status = Status::parse(&data["summary"]);
                    self.status(which, &text("folder"), status);
                }
                "StateChanged" => {
                    if let Some(status) = instance_of(&mut self.instances, which)
                        .and_then(|i| i.statuses.get_mut(&text("folder")))
                    {
                        status.state = text("to");
                    }
                }
                "FolderErrors" => {
                    let count = data["errors"].as_array().map_or(0, Vec::len);
                    if let Some(status) = instance_of(&mut self.instances, which)
                        .and_then(|i| i.statuses.get_mut(&text("folder")))
                    {
                        status.errors = count as u64;
                    }
                }
                "DeviceConnected" => {
                    if let Some(instance) = instance_of(&mut self.instances, which) {
                        instance.connected.insert(text("id"));
                    }
                }
                "DeviceDisconnected" => {
                    if let Some(instance) = instance_of(&mut self.instances, which) {
                        instance.connected.remove(&text("id"));
                        // From now on, this is how old what we have is.
                        for id in instance.statuses.keys() {
                            if let Some(watched) = self.watched.get_mut(id) {
                                watched.last = Some(now());
                            }
                        }
                    }
                }
                "LocalIndexUpdated" => {
                    let names = data["filenames"].as_array().into_iter().flatten();
                    let mut names = names.filter_map(Value::as_str);
                    if names.any(|n| ignores::is_conflict(name_in(n)))
                        && let Some(watched) = self.watched.get_mut(&text("folder"))
                    {
                        // It has two versions now, or someone has chosen one.
                        watched.looked = None;
                        watched.is_outdated = watched.is_looking;
                    }
                }
                "FolderWatchStateChanged" if !data["to"].is_null() => {
                    // It looks every hour anyway, so nobody has to do something about it.
                    tracing::warn!("Syncthing can't watch a folder: {}", data["to"]);
                }
                _ => {}
            }
        }
    }

    /// At first, and after something was lost. It is slow, so not otherwise.
    fn read_all(&mut self, which: Which) -> io::Result<()> {
        let Some(instance) = self.instances.get_mut(&which) else {
            return Ok(());
        };
        let Some(running) = &instance.running else {
            return Ok(());
        };
        let rest = running.rest.clone();
        let connections = rest.get("/rest/system/connections")?;
        let all = connections["connections"].as_object().into_iter().flatten();
        let all = all.filter(|(_, c)| c["connected"].as_bool() == Some(true));
        instance.connected = all.map(|(id, _)| id.clone()).collect();
        let folders: Vec<String> = instance.has.folders.keys().cloned().collect();
        for id in folders {
            let status = rest.get(&format!("/rest/db/status?folder={id}"))?;
            self.status(which, &id, Status::parse(&status));
        }
        Ok(())
    }

    /// What was just added hasn't said anything yet.
    fn read_missing(&mut self) {
        let mut found = Vec::new();
        for (which, instance) in &self.instances {
            let Some(running) = &instance.running else {
                continue;
            };
            let new = instance.has.folders.keys();
            for id in new.filter(|id| !instance.statuses.contains_key(*id)) {
                match running.rest.get(&format!("/rest/db/status?folder={id}")) {
                    Ok(status) => found.push((*which, id.clone(), Status::parse(&status))),
                    Err(e) => tracing::debug!("Syncthing doesn't know a folder yet: {e}"),
                }
            }
        }
        for (which, id, status) in found {
            self.status(which, &id, status);
        }
    }

    fn status(&mut self, which: Which, folder: &str, status: Status) {
        let Some(instance) = instance_of(&mut self.instances, which) else {
            return;
        };
        if !instance.has.folders.contains_key(folder) {
            return;
        }
        let watched = self.watched.entry(folder.to_owned()).or_default();
        let before = instance.statuses.insert(folder.to_owned(), status.clone());
        if before.is_some_and(|b| {
            (b.files, b.bytes, b.deleted) != (status.files, status.bytes, status.deleted)
        }) {
            watched.last = Some(now());
        }
        match watched.speed {
            Some((since, need)) if need > status.need_bytes => {
                let seconds = since.elapsed().as_secs_f64();
                if seconds > 1.0 {
                    let rate = (need - status.need_bytes) as f64 / seconds;
                    // Not only the last moment counts, or the time that is left would jump.
                    watched.rate = match watched.rate {
                        0 => rate as u64,
                        before => (before as f64 * 0.7 + rate * 0.3) as u64,
                    };
                    watched.speed = Some((Instant::now(), status.need_bytes));
                }
            }
            Some((_, need)) if need == status.need_bytes => {}
            _ => {
                watched.speed = Some((Instant::now(), status.need_bytes));
                watched.rate = 0;
            }
        }
        if which == Which::Store {
            self.check_quota(folder, &status);
            return;
        }
        if let Some((count, since)) = watched.guard.look(now(), &status) {
            // Only what others have deleted can be brought back, and what someone deletes here isn't a surprise.
            let can_restore = self
                .gone(folder, since)
                .is_ok_and(|g| g.len() as u64 * 2 > count);
            if can_restore {
                (self.tell)(Tell::Vanished(folder.to_owned(), count, since));
            }
        }
    }

    fn check_quota(&self, folder: &str, status: &Status) {
        let all = self.folders.all();
        let hosted = all.hosted.iter().find(|h| h.id == folder);
        if hosted.is_some_and(|h| !h.is_full && status.bytes > h.quota) {
            let result = self.folders.change(|all| {
                for hosted in all.hosted.iter_mut().filter(|h| h.id == folder) {
                    hosted.is_full = true;
                }
            });
            if let Err(e) = result {
                tracing::warn!("{e}");
            }
        }
    }

    fn running(&self, folder: &str) -> Option<(&Running, &Path)> {
        let instance = self
            .instances
            .values()
            .find(|i| i.has.folders.contains_key(folder))?;
        let path = &instance.has.folders.get(folder)?.path;
        Some((instance.running.as_ref()?, path))
    }

    /// The files that were deleted since then and aren't there again, with the version that they had
    fn gone(&self, folder: &str, since: u64) -> io::Result<BTreeMap<String, String>> {
        let Some((running, root)) = self.running(folder) else {
            return Err(io::Error::other(tr!("Syncthing isn’t running")));
        };
        let all = running
            .rest
            .get(&format!("/rest/folder/versions?folder={folder}"))?;
        // A bit earlier, as Syncthing tells us later than it happens
        let since = i64::try_from(since.saturating_sub(120)).unwrap_or(i64::MAX);
        let mut gone = BTreeMap::new();
        for (path, versions) in all.as_object().into_iter().flatten() {
            let times = versions.as_array().into_iter().flatten();
            let times = times.filter_map(|v| {
                let text = v["versionTime"].as_str()?;
                let time: jiff::Timestamp = text.parse().ok()?;
                (time.as_second() >= since).then(|| (time, text.to_owned()))
            });
            let last = times.max();
            if let Some((_, time)) = last
                && root.join(path).symlink_metadata().is_err()
            {
                gone.insert(path.clone(), time);
            }
        }
        Ok(gone)
    }

    /// Returns how many files are back.
    fn restore(&mut self, folder: &str, since: u64) -> io::Result<usize> {
        let gone = self.gone(folder, since)?;
        let Some((running, _)) = self.running(folder) else {
            return Err(io::Error::other(tr!("Syncthing isn’t running")));
        };
        let path = format!("/rest/folder/versions?folder={folder}");
        let failed = running.rest.post(&path, Some(&json!(gone)))?;
        let failed = failed.as_object().map_or(0, serde_json::Map::len);
        Ok(gone.len().saturating_sub(failed))
    }

    /// Put into words how it is, and say so if that is something new.
    fn show(&mut self) {
        let all = self.folders.all();
        let mut seen = BTreeMap::new();
        for (which, instance) in &self.instances {
            let plan = self.plan(*which);
            for (id, want) in &plan.folders {
                let watched = self.watched.get(id);
                let found = watched.and_then(|w| w.found.as_ref());
                let is_online = |id: &&String| instance.connected.contains(*id);
                let name = |id: &String| {
                    let device = &plan.devices.get(id)?.0;
                    Some(self.others.get(device)?.peer.name.clone())
                };
                let (on, off): (Vec<_>, Vec<_>) = want.with.keys().partition(is_online);
                let hosted = all.hosted.iter().find(|h| h.id == *id);
                let trouble = if !want.path.is_dir() {
                    Some(tr!("The folder isn’t there. Is its disk connected?").to_owned())
                } else if hosted.is_some_and(|h| h.is_full) {
                    Some(tr!("The space for this encrypted copy is used up.").into())
                } else {
                    let own = self.refused.iter().find(|((f, _), _)| f == id);
                    instance.trouble.clone().or(own.map(|(_, why)| why.clone()))
                };
                let now = Situation {
                    status: instance.statuses.get(id).cloned(),
                    trouble,
                    is_paused: want.is_paused && !self.is_metered,
                    is_metered: self.is_metered,
                    online: on.into_iter().filter_map(name).collect(),
                    offline: off.into_iter().filter_map(name).collect(),
                    quiet: watched.and_then(|w| Some(now().saturating_sub(w.last?))),
                    speed: watched.map_or(0, |w| w.rate),
                    conflicts: found.map_or(0, |f| f.conflicts.len()),
                };
                let (state, mut text) = describe(&now);
                let kept = all.kept.iter().find(|k| k.id == *id);
                if state == State::Waiting && want.with.is_empty() {
                    let from = kept.and_then(|k| self.others.get(&k.from));
                    text = from.map_or(text, |o| {
                        tr!("Waiting for “{device}”", device = &*o.peer.name)
                    });
                }
                seen.insert(
                    id.clone(),
                    Seen {
                        state,
                        text,
                        status: now.status.unwrap_or_default(),
                        conflicts: found.map_or_else(Vec::new, |f| f.conflicts.clone()),
                        left_out: found.map_or_else(Vec::new, |f| f.repositories.clone()),
                    },
                );
            }
        }
        // Copies whose owner doesn't share them any more, or hasn't said anything yet
        for kept in &all.kept {
            if seen.contains_key(&kept.id) {
                continue;
            }
            let from = self.others.get(&kept.from);
            let device = from.map(|o| &*o.peer.name);
            let (state, text) = match right(kept, from) {
                None => (
                    State::Attention,
                    match device {
                        Some(device) => tr!(
                            "“{device}” doesn’t share this folder any more. The files here stay.",
                            device
                        ),
                        None => tr!(
                            "The device doesn’t share this folder any more. The files here stay."
                        )
                        .into(),
                    },
                ),
                Some(_) if self.online.contains(&kept.from) => (
                    State::Waiting,
                    match device {
                        Some(device) => tr!("Waiting for “{device}”", device),
                        None => tr!("Waiting for the device").into(),
                    },
                ),
                Some(_) => (
                    State::Waiting,
                    match device {
                        Some(device) => {
                            tr!("Waiting for “{device}”, which is offline", device)
                        }
                        None => tr!("Waiting for the device, which is offline").into(),
                    },
                ),
            };
            seen.insert(
                kept.id.clone(),
                Seen {
                    state,
                    text,
                    status: Status::default(),
                    conflicts: Vec::new(),
                    left_out: Vec::new(),
                },
            );
        }
        self.watched.retain(|id, _| seen.contains_key(id));
        if self.seen != seen {
            self.seen = seen.clone();
            (self.tell)(Tell::Seen(seen));
        }
    }
}

/// Pass on what a Syncthing says, until it is gone. An error means that something was lost, and everything has to be read
/// again, as at first.
fn listen(rest: &Rest, which: Which, round: u64, sender: &Sender<Do>) {
    let (mut last, mut failures) = (0, 0);
    // It only remembers events from the first time that someone asks for them, so that is over soon.
    let mut has_begun = false;
    while failures < 5 {
        let seconds = if has_begun { 60 } else { 1 };
        let path = format!("/rest/events?since={last}&timeout={seconds}&events={EVENTS}");
        let all = match rest.wait(&path, Duration::from_secs(90)) {
            Ok(Value::Array(all)) => all,
            Ok(_) => Vec::new(),
            Err(e) => {
                tracing::debug!("no events of Syncthing: {e}");
                failures += 1;
                (last, has_begun) = (0, false);
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        failures = 0;
        let id = |event: Option<&Value>| event.and_then(|e| e["id"].as_u64());
        let is_whole = has_begun && id(all.first()).is_none_or(|first| first == last + 1);
        has_begun = true;
        last = id(all.last()).unwrap_or(last);
        let events = match is_whole {
            true => Ok(all),
            false => Err(io::ErrorKind::Interrupted.into()),
        };
        if sender.send(Do::Events(which, round, events)).is_err() {
            break;
        }
    }
}

fn instance_of(all: &mut BTreeMap<Which, Instance>, which: Which) -> Option<&mut Instance> {
    all.get_mut(&which)
}

/// The list of what to ignore stays in a folder that isn't synchronized any more. If it is still as we have made it, nobody
/// needs it.
fn remove_list(folder: &Path, patterns: &[String]) {
    let path = folder.join(".stignore");
    let is_ours = fs::read_to_string(&path).is_ok_and(|t| t.lines().eq(patterns));
    if is_ours && let Err(e) = fs::remove_file(&path) {
        tracing::debug!("can't remove {}: {e}", path.display());
    }
}

fn name_in(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

/// Whether a folder has so many files that it gets slow
pub fn is_large(seen: &Seen) -> bool {
    seen.status.files > MANY
}

fn size_of(path: &Path, depth: usize) -> u64 {
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    let sizes = entries.map(|e| match e.metadata() {
        Ok(facts) if facts.is_dir() && depth < 64 => size_of(&e.path(), depth + 1),
        Ok(facts) if facts.is_file() => facts.len(),
        _ => 0,
    });
    sizes.fold(0, u64::saturating_add)
}
