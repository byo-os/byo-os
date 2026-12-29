//! Programs that show files of other places: what is in archives, on servers and so on. See
//! "Sources" in `FILES.md`.
//!
//! They are asked from threads that wait for the answer, never from the main loop, as it can take
//! any time. What someone has to say to that, such as a password, comes back through the main loop.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use byo::Prop;
use byo_kit::formats;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::{get, has};
use byo_kit::types::{self, FOLDER};
use byo_kit::uri;

use crate::Input;
use crate::folder::Entry;
use crate::ops::Progress;
use crate::place;
use crate::view::join_paths;

/// More than that can't be shown in a useful way.
const MAX_ENTRIES: usize = 1_000_000;
const MAX_LIST: u64 = 256 << 20;

/// How often someone who waits looks whether it is still of use
const LOOK: Duration = Duration::from_millis(200);

/// How long a source has to end what was cancelled
const END: Duration = Duration::from_secs(3);

/// What sources make
pub const KINDS: [&str; 3] = ["file-source", "file-mount", "file-progress"];

/// What they are asked
pub const REQUESTS: [&str; 9] = [
    "list", "info", "read", "write", "make", "move", "remove", "create", "login",
];

/// Why something didn't work
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    /// One of those in `FILES.md`
    pub word: String,
    message: Option<String>,
    /// What is needed to log in
    asks: String,
}

impl Failure {
    pub fn new(word: &str) -> Self {
        Self {
            word: word.to_owned(),
            message: None,
            asks: String::new(),
        }
    }

    pub fn with(word: &str, message: impl Into<String>) -> Self {
        Self {
            message: Some(message.into()),
            ..Self::new(word)
        }
    }

    /// Nobody wants it any more.
    pub fn is_cancelled(&self) -> bool {
        self.word == "cancelled"
    }

    pub fn text(&self) -> String {
        if let Some(message) = &self.message {
            return message.clone();
        }
        let text = match &*self.word {
            "login" if self.asks.contains("name") => "A name and password are required",
            "login" => "A password is required",
            "ask" => "This action might not be safe",
            "gone" => "The item no longer exists",
            "denied" => "You don’t have permission to do this",
            "offline" => "No connection",
            "exists" => "An item with this name already exists",
            "read-only" => "This location is read-only",
            "full" => "Not enough disk space",
            "unsupported" => "This location doesn’t support this action",
            "cancelled" => "Canceled",
            "damaged" => "The file is damaged",
            "unhandled" => "The service that provides these files quit",
            _ => "The operation couldn’t be completed",
        };
        text.to_owned()
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        let text = crate::ops::describe(&error);
        let first = text.chars().next().map(char::to_uppercase);
        let rest = text.chars().skip(1);
        Self::with(
            "failed",
            first.into_iter().flatten().chain(rest).collect::<String>(),
        )
    }
}

pub type Answer = Result<Vec<Prop>, Failure>;

/// How many things couldn't be copied
fn left_out(answer: &[Prop]) -> u64 {
    let count = get(answer, "left-out").and_then(|n| n.parse().ok());
    count.unwrap_or(0)
}

/// Who sees questions about something
#[derive(Debug, Clone, PartialEq)]
pub enum Who {
    /// It is only nice to have.
    Nobody,
    /// All views that show the place
    Viewers,
    /// The view with that ID
    View(String),
}

/// What only people can answer
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub number: u64,
    pub place: PathBuf,
    pub who: Who,
    pub text: String,
    pub wants: Wants,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wants {
    Password,
    NameAndPassword,
    /// Whether to go on
    Yes,
}

/// What someone has said to a [`Question`]
#[derive(Default)]
pub struct Reply {
    pub name: String,
    pub password: String,
}

/// Something at a place that isn't like what is around it, such as an archive
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mount {
    pub place: PathBuf,
    pub name: String,
    /// A kind of files, or a folder with a meaning
    pub icon: String,
    pub note: String,
    pub size: Option<u64>,
    pub free: Option<u64>,
    /// Single files can be read without much effort.
    pub is_quick: bool,
    pub is_at_side: bool,
    /// What can be done there, if that isn't the same everywhere
    can: Option<String>,
}

impl Mount {
    /// One about which nothing is known yet
    pub fn plain(place: PathBuf) -> Self {
        Self {
            name: place::name_of(&place),
            place,
            ..Self::default()
        }
    }

    fn parse(props: &[Prop]) -> Option<Self> {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let number = |name| get(props, name)?.parse().ok();
        let place = PathBuf::from(get(props, "place")?);
        Some(Self {
            name: match text("name") {
                name if name.is_empty() => place::name_of(&place),
                name => name,
            },
            icon: text("icon"),
            note: text("note"),
            size: number("size"),
            free: number("free"),
            is_quick: has(props, "quick"),
            is_at_side: has(props, "sidebar"),
            can: get(props, "can").map(str::to_owned),
            place,
        })
    }
}

/// What is different after an object of a source has changed
#[derive(Debug, PartialEq)]
pub enum Change {
    /// Other sources, so everything may be something else
    Sources,
    /// These places have other files.
    Places(Vec<PathBuf>),
    /// Only what there is to say about a place
    Facts,
}

/// A copy of a file, as far as there is one
enum Known {
    Wanted,
    Here(PathBuf),
    Failed,
}

/// A file as it was at some time
type Version = (PathBuf, u64, u64);

#[derive(Default)]
struct State {
    /// The objects that sources have made, by type and ID
    objects: BTreeMap<(String, String), Vec<Prop>>,
    next: u64,
    /// Who waits for an answer, and from which source
    waiting: HashMap<u64, (String, Sender<Answer>)>,
    questions: HashMap<u64, (Question, Sender<Reply>)>,
    shown: BTreeMap<String, Vec<PathBuf>>,
    copies: HashMap<Version, Known>,
    wanted: VecDeque<(Version, PathBuf)>,
    is_copying: bool,
}

#[derive(Clone)]
pub struct Sources(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    out: SharedOut,
    sender: Mutex<Sender<Input>>,
}

fn client_of(id: &str) -> &str {
    id.split(':').next().unwrap_or_default()
}

fn words(props: &[Prop], name: &str) -> Vec<String> {
    let all = get(props, name).unwrap_or_default();
    let all = all.split([',', ' ']).filter(|w| !w.is_empty());
    all.map(str::to_owned).collect()
}

impl State {
    fn of_kind(&self, kind: &str) -> impl Iterator<Item = (&str, &[Prop])> {
        let all = self.objects.iter().filter(move |((k, _), _)| k == kind);
        all.map(|((_, id), props)| (&**id, &**props))
    }

    /// The first one that says that it has it
    fn source(&self, scheme: &str) -> Option<(&str, &[Prop])> {
        let mut all = self.of_kind("file-source");
        all.find(|(_, props)| get(props, "scheme") == Some(scheme) && place::is_scheme(scheme))
    }

    /// What a place belongs to. Only its source can say something about it.
    fn mount(&self, place: &Path) -> Option<Mount> {
        let (scheme, _) = place::split(place)?;
        let client = client_of(self.source(scheme)?.0);
        let all = self.of_kind("file-mount");
        let all = all.filter(|(id, _)| client_of(id) == client);
        let all = all.filter_map(|(_, props)| Mount::parse(props));
        all.filter(|m| place.starts_with(&m.place))
            .max_by_key(|m| m.place.components().count())
    }

    fn progress(&self, source: &str, work: u64) -> Option<(u64, u64)> {
        let mut all = self.of_kind("file-progress");
        let number = |props: &[Prop], name| get(props, name)?.parse::<u64>().ok();
        let is_it = |id: &str, props: &[Prop]| {
            client_of(id) == client_of(source) && number(props, "work") == Some(work)
        };
        let (_, props) = all.find(|(id, props)| is_it(id, props))?;
        let done = number(props, "done").unwrap_or(0);
        Some((done, number(props, "total").unwrap_or(0)))
    }
}

impl Sources {
    pub fn new(out: SharedOut, sender: Sender<Input>) -> Self {
        Self(Arc::new(Shared {
            state: Mutex::default(),
            out,
            sender: Mutex::new(sender),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().expect("nobody panics with it")
    }

    fn send(&self, input: Input) {
        // Without the main loop, everything ends.
        let _ = self
            .0
            .sender
            .lock()
            .expect("sending never panics")
            .send(input);
    }

    // -- What there is ------------------------------------------------------------

    /// A source has made something, or has changed it with `is_patch`.
    pub fn observe(&self, kind: &str, id: &str, props: &[Prop], is_patch: bool) -> Change {
        let mut state = self.state();
        let key = (kind.to_owned(), id.to_owned());
        let old = state.objects.get(&key).cloned();
        let mut new = old.clone().filter(|_| is_patch).unwrap_or_default();
        for prop in props {
            new.retain(|p| p.key() != prop.key());
            if !matches!(prop, Prop::Remove { .. }) {
                new.push(prop.clone());
            }
        }
        let version = |props: &[Prop]| get(props, "version").map(str::to_owned);
        let was = old.as_deref().and_then(version);
        let is_other = was.is_some() && was != version(&new);
        let places = match get(&new, "changed").or(get(&new, "place")) {
            Some(places) if is_other => places.lines().map(PathBuf::from).collect(),
            _ => Vec::new(),
        };
        state.objects.insert(key, new);
        match kind {
            "file-source" => Change::Sources,
            _ if !places.is_empty() => Change::Places(places),
            _ => Change::Facts,
        }
    }

    pub fn forget(&self, kind: &str, id: &str) -> Change {
        let mut state = self.state();
        state.objects.remove(&(kind.to_owned(), id.to_owned()));
        if kind != "file-source" {
            return Change::Facts;
        }
        // Nobody will answer these.
        state.waiting.retain(|_, waiting| waiting.0 != id);
        state.shown.remove(id);
        Change::Sources
    }

    /// The place in which one can see what is in a file, if there is a source for it.
    pub fn mount_for(&self, kind: &str, path: &Path) -> Option<PathBuf> {
        let state = self.state();
        let mut all = state.of_kind("file-source");
        let (_, props) = all.find(|(_, p)| words(p, "mounts").iter().any(|m| m == kind))?;
        let scheme = get(props, "scheme").filter(|s| place::is_scheme(s))?;
        match place::split(path) {
            None => Some(place::of_file(scheme, path)),
            // Such as an archive in an archive
            Some((other, _)) => (other == scheme && has(props, "nested")).then(|| path.to_owned()),
        }
    }

    pub fn mount(&self, place: &Path) -> Option<Mount> {
        self.state().mount(place)
    }

    /// What the places are called that have a name of their own
    pub fn names(&self) -> HashMap<PathBuf, String> {
        let state = self.state();
        let all = state.of_kind("file-mount");
        all.filter_map(|(_, props)| Mount::parse(props))
            // The home folder on a computer still has its own name in the path.
            .filter(|m| place::root_of(&m.place).as_ref() == Some(&m.place))
            .map(|m| (m.place, m.name))
            .collect()
    }

    /// Those that people always want to get to
    pub fn at_side(&self) -> Vec<Mount> {
        let state = self.state();
        let all = state
            .of_kind("file-mount")
            .filter_map(|(_, p)| Mount::parse(p));
        all.filter(|m| m.is_at_side && !place::is_local(&m.place))
            .collect()
    }

    /// Whether something can be done at a place. On this computer, one only knows once it is tried.
    pub fn can(&self, place: &Path, what: &str) -> bool {
        let Some((scheme, _)) = place::split(place) else {
            return true;
        };
        let state = self.state();
        let mount = state.mount(place).and_then(|m| m.can);
        let can = mount.or_else(|| {
            let (_, props) = state.source(scheme)?;
            get(props, "can").map(str::to_owned)
        });
        can.is_some_and(|c| c.split([' ', ',']).any(|w| w == what))
    }

    /// The source that can make files of a kind, such as archives
    fn maker(&self, kind: &str) -> Option<String> {
        let state = self.state();
        let mut all = state.of_kind("file-source");
        let (id, _) = all.find(|(_, p)| words(p, "makes").iter().any(|m| m == kind))?;
        Some(id.to_owned())
    }

    pub fn makes(&self, kind: &str) -> bool {
        self.maker(kind).is_some()
    }

    /// Tell sources which of their places are shown, so that they watch these.
    pub fn show(&self, places: &HashSet<PathBuf>) {
        let mut state = self.state();
        let mut new: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for place in places {
            let scheme = place::split(place).map(|(scheme, _)| scheme);
            if let Some((id, _)) = scheme.and_then(|s| state.source(s)) {
                new.entry(id.to_owned()).or_default().push(place.clone());
            }
        }
        new.values_mut().for_each(|p| p.sort());
        for id in state.shown.keys() {
            new.entry(id.clone()).or_default();
        }
        for (id, places) in &new {
            if state.shown.get(id) != Some(places) {
                let props = [val("places", join_paths(places))];
                self.0.out.batch(|em| em.message("shown", id, &props));
            }
        }
        new.retain(|_, places| !places.is_empty());
        state.shown = new;
    }

    // -- Answers ------------------------------------------------------------------

    pub fn answered(&self, number: u64, props: Vec<Prop>) {
        let waiting = self.state().waiting.remove(&number);
        let answer = match get(&props, "error") {
            Some(word) => Err(Failure {
                word: word.to_owned(),
                message: get(&props, "message")
                    .filter(|m| !m.is_empty())
                    .map(|m| byo_kit::out::clean(m, 300)),
                asks: get(&props, "asks").unwrap_or_default().to_owned(),
            }),
            None => Ok(props),
        };
        if let Some((_, waiting)) = waiting {
            let _ = waiting.send(answer);
        }
    }

    /// Someone has said something to a question, or `None` if they don't want to.
    pub fn reply(&self, number: u64, reply: Option<Reply>) {
        let question = self.state().questions.remove(&number);
        if let (Some((_, waiting)), Some(reply)) = (question, reply) {
            let _ = waiting.send(reply);
        }
    }

    /// Give up what nobody can answer any more. Returns the others.
    pub fn questions(&self, is_wanted: impl Fn(&Question) -> bool) -> Vec<Question> {
        let mut state = self.state();
        state
            .questions
            .retain(|_, (question, _)| is_wanted(question));
        let mut all: Vec<_> = state.questions.values().map(|(q, _)| q.clone()).collect();
        all.sort_by_key(|q| q.number);
        all
    }

    // -- Copies -------------------------------------------------------------------

    /// A copy of a file for whoever needs a path on this computer to show what is in it. `None` if
    /// there is none. `Input::Copied` comes if there will be one.
    pub fn copy_of(&self, entry: &Entry, limit: u64) -> Option<PathBuf> {
        let version = (entry.path.clone(), entry.time(), entry.size);
        let mut state = self.state();
        match state.copies.get(&version) {
            Some(Known::Here(path)) => return Some(path.clone()),
            Some(_) => return None,
            None => {}
        }
        let is_quick = state.mount(&entry.path).is_some_and(|m| m.is_quick);
        if entry.is_folder || entry.size > limit || !is_quick {
            return None;
        }
        state.copies.insert(version.clone(), Known::Wanted);
        state.wanted.push_back((version, entry.path.clone()));
        if !std::mem::replace(&mut state.is_copying, true) {
            let sources = self.clone();
            std::thread::spawn(move || sources.make_copies());
        }
        None
    }

    /// One after the other, as there can be many pictures in a folder.
    fn make_copies(&self) {
        loop {
            let next = {
                let mut state = self.state();
                let next = state.wanted.pop_front();
                state.is_copying = next.is_some();
                next
            };
            let Some((version, path)) = next else {
                return;
            };
            let mut always = |_: Option<Progress>| true;
            let mut asker = Asker::new(self, Who::Nobody, "", &mut always);
            let copy = asker.fetch(std::slice::from_ref(&path));
            let copy = copy.ok().and_then(|mut all| all.pop());
            let is_there = copy.is_some();
            let copy = copy.map_or(Known::Failed, Known::Here);
            self.state().copies.insert(version, copy);
            if is_there {
                self.send(Input::Copied(path));
            }
        }
    }
}

// -- Folders for copies -----------------------------------------------------------

fn copies_folder() -> PathBuf {
    byo_kit::folders::cache().join("byo-os/files")
}

fn own_folder() -> PathBuf {
    copies_folder().join(std::process::id().to_string())
}

/// A new and empty folder that only we can look into
fn new_folder() -> io::Result<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let own = own_folder();
    let mut private = std::fs::DirBuilder::new();
    private.recursive(true).mode(0o700).create(&own)?;
    loop {
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = own.join(number.to_string());
        match std::fs::DirBuilder::new().mode(0o700).create(&folder) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            result => return result.map(|()| folder),
        }
    }
}

/// Remove copies that nobody needs any more: those of programs that have ended.
pub fn clean_up() {
    let all = std::fs::read_dir(copies_folder()).into_iter().flatten();
    for entry in all.flatten() {
        let name = entry.file_name();
        let number = name.to_str().and_then(|n| n.parse::<i32>().ok());
        let Some(process) = number.and_then(rustix::process::Pid::from_raw) else {
            continue;
        };
        let is_there = rustix::process::test_kill_process(process);
        if is_there == Err(rustix::io::Errno::SRCH) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// The same for ours, when we end
pub fn remove_own_copies() {
    let _ = std::fs::remove_dir_all(own_folder());
}

// -- Asking -----------------------------------------------------------------------

/// Someone in a thread of their own who wants something from sources, and waits for it.
pub struct Asker<'a> {
    pub sources: Sources,
    who: Who,
    /// What is being done, for people
    what: &'a str,
    /// Is told how far it is, and says whether to go on.
    pub tell: &'a mut dyn FnMut(Option<Progress>) -> bool,
}

/// Those of the same source that have different names, so that they fit into one folder
pub fn batches(places: &[PathBuf]) -> Vec<Vec<PathBuf>> {
    let mut all: Vec<Vec<PathBuf>> = Vec::new();
    for place in places {
        let scheme = place::split(place).map(|(s, _)| s);
        let name = place::name_of(place).to_lowercase();
        let fits = |batch: &&mut Vec<PathBuf>| {
            batch.iter().all(|p| {
                place::split(p).map(|(s, _)| s) == scheme
                    && place::name_of(p).to_lowercase() != name
            })
        };
        match all.iter_mut().find(fits) {
            Some(batch) => batch.push(place.clone()),
            None => all.push(vec![place.clone()]),
        }
    }
    all
}

impl<'a> Asker<'a> {
    pub fn new(
        sources: &Sources,
        who: Who,
        what: &'a str,
        tell: &'a mut dyn FnMut(Option<Progress>) -> bool,
    ) -> Self {
        Self {
            sources: sources.clone(),
            who,
            what,
            tell,
        }
    }

    /// Ask the source of a place for something, until it is done or nobody wants it any more.
    pub fn ask(&mut self, place: &Path, kind: &str, props: Vec<Prop>) -> Answer {
        let source = {
            let state = self.sources.state();
            let scheme = place::split(place).map(|(s, _)| s);
            let source = scheme.and_then(|s| state.source(s));
            source.map(|(id, _)| id.to_owned())
        };
        let none = || Failure::with("unhandled", "The service for this location isn’t running");
        let source = source.ok_or_else(none)?;
        self.ask_source(&source, place, kind, props)
    }

    fn ask_source(
        &mut self,
        source: &str,
        place: &Path,
        kind: &str,
        mut props: Vec<Prop>,
    ) -> Answer {
        loop {
            let failure = match self.ask_once(source, kind, &props) {
                Ok(answer) => return Ok(answer),
                Err(failure) => failure,
            };
            match &*failure.word {
                "login" => self.log_in(source, place, &failure)?,
                "ask" if !has(&props, "sure") => {
                    self.question(place, failure.text(), Wants::Yes, &failure)?;
                    props.push(flag("sure"));
                }
                _ => return Err(failure),
            }
        }
    }

    fn log_in(&mut self, source: &str, place: &Path, why: &Failure) -> Result<(), Failure> {
        let wants = match why.asks.split([' ', ',']).any(|w| w == "name") {
            true => Wants::NameAndPassword,
            false => Wants::Password,
        };
        let mut text = why.text();
        loop {
            let reply = self.question(place, text, wants, why)?;
            let mut props = vec![
                val("place", place.to_string_lossy()),
                val("password", reply.password),
            ];
            props.extend((!reply.name.is_empty()).then(|| val("name", reply.name)));
            match self.ask_once(source, "login", &props) {
                Ok(_) => {
                    // What didn't work without it may now.
                    let mut state = self.sources.state();
                    state.copies.retain(|_, c| !matches!(c, Known::Failed));
                    return Ok(());
                }
                Err(e) if e.word == "login" => {
                    text = e.message.unwrap_or("Incorrect password".into());
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Returns `why` if there is nobody to ask.
    fn question(
        &mut self,
        place: &Path,
        text: String,
        wants: Wants,
        why: &Failure,
    ) -> Result<Reply, Failure> {
        if self.who == Who::Nobody {
            return Err(why.clone());
        }
        let (sender, replies) = mpsc::channel();
        let number = {
            let mut state = self.sources.state();
            state.next += 1;
            let number = state.next;
            let question = Question {
                number,
                place: place.to_owned(),
                who: self.who.clone(),
                text,
                wants,
            };
            state.questions.insert(number, (question, sender));
            number
        };
        self.sources.send(Input::Questions);
        loop {
            match replies.recv_timeout(LOOK) {
                Ok(reply) => return Ok(reply),
                Err(RecvTimeoutError::Timeout) if (self.tell)(None) => {}
                Err(_) => {
                    self.sources.state().questions.remove(&number);
                    self.sources.send(Input::Answered(number));
                    // What needs a password isn't there without one.
                    return Err(match wants {
                        Wants::Yes => Failure::new("cancelled"),
                        _ if self.who == Who::Viewers => why.clone(),
                        _ => Failure::new("cancelled"),
                    });
                }
            }
        }
    }

    fn ask_once(&mut self, source: &str, kind: &str, props: &[Prop]) -> Answer {
        let (sender, answers) = mpsc::channel();
        let number = {
            let mut state = self.sources.state();
            state.next += 1;
            let number = state.next;
            state.waiting.insert(number, (source.to_owned(), sender));
            number
        };
        let mut all = props.to_vec();
        let work = val("work", number.to_string());
        all.push(work.clone());
        let out = self.sources.0.out.clone();
        out.batch(|em| em.request(kind, number, source, &all));
        loop {
            match answers.recv_timeout(LOOK) {
                Ok(answer) => return answer,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Failure::new("unhandled"));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            let progress = self.sources.state().progress(source, number);
            let progress = progress.map(|(done, total)| Progress {
                text: match done {
                    0 => format!("{}…", self.what),
                    done => format!("{}, {} so far…", self.what, formats::bytes(done)),
                },
                done,
                total: total.max(done),
            });
            if !(self.tell)(progress) {
                out.batch(|em| em.message("cancel", source, &[work]));
                // It may still write something that is removed afterwards.
                let _ = answers.recv_timeout(END);
                self.sources.state().waiting.remove(&number);
                return Err(Failure::new("cancelled"));
            }
        }
    }

    // -- What sources can do ------------------------------------------------------

    /// What is in a folder. `part` is told what there is so far.
    pub fn list(
        &mut self,
        place: &Path,
        mut part: impl FnMut(&[Entry]),
    ) -> Result<Vec<Entry>, Failure> {
        let mut entries: Vec<Entry> = Vec::new();
        let mut next: Option<String> = None;
        loop {
            let mut props = vec![val("place", place.to_string_lossy())];
            props.extend(next.as_deref().map(|n| val("next", n)));
            let answer = self.ask(place, "list", props)?;
            let text: String = match get(&answer, "path") {
                Some(path) => String::from_utf8_lossy(&byo::memory::read(path, MAX_LIST)?).into(),
                None => get(&answer, "entries").unwrap_or_default().to_owned(),
            };
            let count = entries.len();
            entries.extend(text.lines().filter_map(|l| entry_of(place, l)));
            let after = get(&answer, "next").map(str::to_owned);
            // One that says the same again would never end.
            let is_last = after.is_none() || after == next || entries.len() >= MAX_ENTRIES;
            if is_last {
                entries.truncate(MAX_ENTRIES);
                return Ok(entries);
            }
            if entries.len() > count {
                part(&entries);
            }
            next = after;
        }
    }

    /// How large files are with all that is in them, and how many there are
    pub fn info(&mut self, places: &[PathBuf]) -> Result<(u64, u64), Failure> {
        let mut found = (0, 0);
        for batch in batches(places) {
            let answer = self.ask(&batch[0], "info", vec![places_prop(&batch)])?;
            let number = |name| get(&answer, name)?.parse::<u64>().ok();
            found.0 += number("size").unwrap_or(0);
            found.1 += number("files").unwrap_or(0);
        }
        Ok(found)
    }

    /// Copy files of one source into an empty folder, under the names that they have. Returns how
    /// many things were left out.
    pub fn read(&mut self, places: &[PathBuf], to: &Path) -> Result<u64, Failure> {
        let Some(first) = places.first() else {
            return Ok(0);
        };
        let props = vec![places_prop(places), val("to", to.to_string_lossy())];
        self.ask(first, "read", props).map(|a| left_out(&a))
    }

    /// Copies for others, in the order of `places`
    pub fn fetch(&mut self, places: &[PathBuf]) -> Result<Vec<PathBuf>, Failure> {
        let mut copies = HashMap::new();
        for batch in batches(places) {
            let folder = new_folder()?;
            if let Err(e) = self.read(&batch, &folder) {
                let _ = std::fs::remove_dir_all(&folder);
                return Err(e);
            }
            for place in batch {
                let copy = folder.join(place::name_of(&place));
                let info = copy.symlink_metadata()?;
                // What is changed in it doesn't get back, so it shouldn't look as if it did.
                if info.is_file() {
                    let mode = info.permissions().mode() & 0o555 | 0o400;
                    std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(mode))?;
                }
                copies.insert(place, copy);
            }
        }
        Ok(places
            .iter()
            .filter_map(|p| copies.get(p).cloned())
            .collect())
    }

    /// Copy files of this computer into a folder of a source, under these names. Returns how many
    /// things were left out.
    pub fn write(
        &mut self,
        files: &[PathBuf],
        names: &[String],
        to: &Path,
    ) -> Result<u64, Failure> {
        let props = vec![
            val("paths", join_paths(files)),
            val("names", names.join("\n")),
            val("to", to.to_string_lossy()),
        ];
        self.ask(to, "write", props).map(|a| left_out(&a))
    }

    pub fn make(&mut self, place: &Path) -> Answer {
        let props = vec![val("place", place.to_string_lossy())];
        self.ask(place, "make", props)
    }

    /// Other names, or another folder of the same source
    pub fn change(&mut self, places: &[PathBuf], names: &[String], to: &Path) -> Answer {
        let props = vec![
            places_prop(places),
            val("names", names.join("\n")),
            val("to", to.to_string_lossy()),
        ];
        self.ask(to, "move", props)
    }

    pub fn remove(&mut self, places: &[PathBuf]) -> Result<(), Failure> {
        for batch in batches(places) {
            self.ask(&batch[0], "remove", vec![places_prop(&batch)])?;
        }
        Ok(())
    }

    /// Make a file of a kind at `to` with files of this computer in it.
    pub fn create(&mut self, files: &[PathBuf], to: &Path, kind: &str) -> Answer {
        let maker = self.sources.maker(kind);
        let none = || {
            Failure::with(
                "unhandled",
                "The service that creates archives isn’t running",
            )
        };
        let maker = maker.ok_or_else(none)?;
        let props = vec![
            val("paths", join_paths(files)),
            val("to", to.to_string_lossy()),
            val("type", kind),
        ];
        self.ask_source(&maker, to, "create", props)
    }
}

/// A copy of files that only we need for a moment
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new() -> io::Result<Self> {
        new_folder().map(Self)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn places_prop(places: &[PathBuf]) -> Prop {
    val("places", join_paths(places))
}

/// A line of a list: what it is, how large, from when, and its name. `None` if it makes no sense.
fn entry_of(folder: &Path, line: &str) -> Option<Entry> {
    let mut parts = line.split(' ');
    let (what, size) = (parts.next()?, parts.next()?);
    let (time, name) = (parts.next()?, uri::decode(parts.next()?));
    if name.is_empty() || name.contains(['/', '\0']) || matches!(&*name, "." | "..") {
        return None;
    }
    let is_folder = what == "d";
    let since = time.parse().ok().map(Duration::from_secs);
    Some(Entry {
        path: folder.join(&name),
        is_folder,
        is_hidden: name.starts_with('.'),
        size: size.parse().unwrap_or(0),
        modified: since.and_then(|s| SystemTime::UNIX_EPOCH.checked_add(s)),
        kind: match is_folder {
            true => FOLDER,
            false => types::by_name(&name).unwrap_or(types::UNKNOWN),
        },
        name,
        mount: None,
        opens: false,
        facts: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_lists() {
        let folder = Path::new("archive:/a.zip");
        let entry = entry_of(folder, "f 12 1766660000 a%20b.txt").unwrap();
        assert_eq!(
            (&*entry.name, entry.size, entry.time()),
            ("a b.txt", 12, 1_766_660_000)
        );
        assert_eq!(entry.path, folder.join("a b.txt"));
        let entry = entry_of(folder, "d - - docs").unwrap();
        assert!(entry.is_folder && entry.modified.is_none());
        for line in ["", "f 1 2", "f 1 2 ..", "f 1 2 a/b", "f 1 2 %2Fetc"] {
            assert_eq!(entry_of(folder, line), None, "{line}");
        }
    }

    #[test]
    fn what_fits_into_one_folder() {
        let all = ["a:/x/1", "a:/y/1", "a:/x/2", "b:/3"].map(PathBuf::from);
        let batches = batches(&all);
        assert_eq!(batches.len(), 3);
        assert_eq!(batches[0], [all[0].clone(), all[2].clone()]);
    }
}
