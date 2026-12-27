//! Knows what Git, Jujutsu and Mercurial know about files: which are different from the last commit, on which branch they
//! are, and what they were like before. Others ask it, and it has a window for the versions of a file. See `VERSIONS.md`.

mod copies;
mod draw;
mod git;
mod hg;
mod jj;
mod look;
mod place;
mod repo;
mod state;
mod tools;
mod window;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::component::News;
use byo_kit::out::{SharedOut, clean, val};
use byo_kit::props::get;
use jiff::Zoned;
use notify::Watcher as _;

use copies::Copies;
use look::{Loaded, Look};
use repo::{Repo, Version};
use state::Status;
use tools::{Programs, Run, Trouble};
use window::Window;

/// Who gets the requests
const ALL: &str = "all";

/// So many programs run at once at most.
const WORKERS: usize = 4;

/// Files mostly change several at a time.
const CALM: Duration = Duration::from_millis(400);

/// How often to look at what is shown, as nobody tells us about changes deep in it
const EVERY: Duration = Duration::from_secs(60);

/// How long something is remembered that nobody shows any more
const KEPT: Duration = Duration::from_secs(300);

/// So much of an answer goes through the pipe. The rest is left out, and it says so.
const LINES: usize = 5000;

/// Something for another thread
pub type Job = Box<dyn FnOnce(&dyn Run) -> Done + Send>;

/// What came of it
pub enum Done {
    /// A folder that someone looks at, and the repository that it is in, with where it is in that
    Found(PathBuf, Option<(Repo, PathBuf)>),
    /// The changes in a repository, and how long it took to find them
    Status(PathBuf, Result<Status, Trouble>, Duration),
    /// The answer to a request
    Answer(String, u64, Vec<Prop>),
    /// For the window
    Loaded(u64, Result<Loaded, Trouble>),
    Looked(u64, Look),
    Restored(Result<String, String>),
}

enum Input {
    Commands(Vec<Command>),
    Done(Done),
    /// Something at a path is different.
    Changed(PathBuf),
    News(News),
    End,
}

/// Where a folder is that someone looks at
#[derive(Debug, Clone, PartialEq)]
enum Place {
    Looking,
    /// It isn't in a repository, or on another computer.
    Nowhere,
    /// The top of the repository, and where it is in that
    In(PathBuf, PathBuf),
}

struct Known {
    repo: Repo,
    /// Of its object
    id: String,
    status: Option<Result<Status, Trouble>>,
    version: u64,
    is_running: bool,
    /// When to look again
    due: Instant,
    /// How long it took last
    took: Duration,
    /// When someone has looked at it last
    used: Instant,
    watched: Vec<PathBuf>,
}

/// Someone waits for what is in a folder.
struct Waiting {
    seq: u64,
    kind: String,
    folder: PathBuf,
}

struct Versions {
    out: SharedOut,
    /// Whoever does what takes long
    start: Box<dyn Fn(Job)>,
    watcher: Option<notify::RecommendedWatcher>,
    /// How many want something watched
    watched: HashMap<PathBuf, usize>,
    /// Who shows folders now, by their objects
    viewers: HashMap<String, PathBuf>,
    folders: HashMap<PathBuf, Place>,
    known: BTreeMap<PathBuf, Known>,
    waiting: Vec<Waiting>,
    next: u64,
    window: Window,
    copies: Copies,
}

/// One value per line, for each of them
fn lines<T>(name: &str, all: &[T], f: impl Fn(&T) -> String) -> Prop {
    let one = |t: &T| f(t).replace(['\n', '\r'], "\u{fffd}");
    let all: Vec<_> = all.iter().map(one).collect();
    val(name, all.join("\n"))
}

fn error(trouble: &Trouble) -> Vec<Prop> {
    if let Trouble::Other(why) = trouble {
        tracing::debug!("{why}");
    }
    vec![val("error", trouble.word()), val("message", trouble.text())]
}

fn show(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl Versions {
    fn new(
        out: SharedOut,
        start: impl Fn(Job) + 'static,
        tell: impl Fn(News) + Send + Sync + 'static,
        watcher: Option<notify::RecommendedWatcher>,
        copies: Copies,
    ) -> Self {
        Self {
            out,
            start: Box::new(start),
            watcher,
            watched: HashMap::new(),
            viewers: HashMap::new(),
            folders: HashMap::new(),
            known: BTreeMap::new(),
            waiting: Vec::new(),
            next: 0,
            window: Window::new(copies.folder().to_owned(), tell),
            copies,
        }
    }

    fn start(&self) {
        self.out.batch(|em| {
            em.observe_many(&["version-viewer"])?;
            em.upsert("versions", ALL, &[])
        });
    }

    // -- What is looked at ------------------------------------------------------

    /// Find out which repository a folder is in, if that isn't known.
    fn find(&mut self, folder: &Path) {
        if self
            .folders
            .get(folder)
            .is_some_and(|p| *p != Place::Nowhere)
        {
            return;
        }
        let is_new = self.folders.insert(folder.to_owned(), Place::Looking);
        if is_new.is_none() {
            self.watch(folder);
        }
        let folder = folder.to_owned();
        (self.start)(Box::new(move |_| {
            // On other computers, it would take too long to look at everything without being asked.
            let is_near = folder.is_absolute() && !place::is_far(&folder);
            let real = is_near.then(|| folder.canonicalize().ok()).flatten();
            let real = real.filter(|r| !place::is_far(r));
            let found = real.and_then(|real| {
                let repo = Repo::find(&real)?;
                let inside = real.strip_prefix(&repo.root).ok()?.to_owned();
                Some((repo, inside))
            });
            Done::Found(folder, found)
        }));
    }

    fn found(&mut self, folder: PathBuf, found: Option<(Repo, PathBuf)>, now: Instant) {
        // Nobody may look at it any more.
        let Some(place) = self.folders.get_mut(&folder) else {
            return;
        };
        let Some((repo, inside)) = found else {
            *place = Place::Nowhere;
            return;
        };
        let root = repo.root.clone();
        *place = Place::In(root.clone(), inside);
        if let Some(known) = self.known.get_mut(&root) {
            known.used = now;
            return;
        }
        self.next += 1;
        let watched = repo.watched();
        watched.iter().for_each(|p| self.watch(p));
        let known = Known {
            repo,
            id: format!("r{}", self.next),
            status: None,
            version: 0,
            is_running: false,
            due: now,
            took: Duration::ZERO,
            used: now,
            watched,
        };
        self.known.insert(root, known);
    }

    fn watch(&mut self, path: &Path) {
        let count = self.watched.entry(path.to_owned()).or_default();
        *count += 1;
        if *count == 1
            && let Some(watcher) = &mut self.watcher
            && let Err(e) = watcher.watch(path, notify::RecursiveMode::NonRecursive)
        {
            tracing::debug!("can't watch {}: {e}", path.display());
        }
    }

    fn unwatch(&mut self, path: &Path) {
        let Some(count) = self.watched.get_mut(path) else {
            return;
        };
        *count -= 1;
        if *count == 0 {
            self.watched.remove(path);
            if let Some(watcher) = &mut self.watcher {
                let _ = watcher.unwatch(path);
            }
        }
    }

    /// Something was changed, by whomever.
    fn changed(&mut self, path: &Path, now: Instant) {
        // Programs have these only while they write.
        if path.extension().is_some_and(|e| e == "lock") {
            return;
        }
        let is_in = |p: &PathBuf| path.starts_with(p);
        // Those that someone has got to by a link are somewhere else.
        let folders = self.folders.iter().filter(|(f, _)| is_in(f));
        let by_link: HashSet<PathBuf> = folders
            .filter_map(|(_, p)| match p {
                Place::In(root, _) => Some(root.clone()),
                _ => None,
            })
            .collect();
        for (root, known) in &mut self.known {
            if is_in(root) || by_link.contains(root) || known.watched.iter().any(is_in) {
                // If it takes long, it doesn't happen often.
                let wait = CALM.max(known.took * 10).min(EVERY);
                known.due = known.due.min(now + wait);
            }
        }
        // A folder can become a repository.
        let is_top = [".git", ".jj", ".hg"].iter().any(|n| path.ends_with(n));
        if let Some(folder) = path.parent().filter(|_| is_top) {
            let nowhere =
                |(f, p): &(&PathBuf, &Place)| **p == Place::Nowhere && f.starts_with(folder);
            let all = self.folders.iter().filter(nowhere);
            let all: Vec<PathBuf> = all.map(|(f, _)| f.clone()).collect();
            all.iter().for_each(|f| self.find(f));
        }
    }

    /// Those that someone looks at now
    fn shown(&self) -> HashSet<PathBuf> {
        let folders = self.viewers.values().filter_map(|f| self.folders.get(f));
        let roots = folders.filter_map(|p| match p {
            Place::In(root, _) => Some(root.clone()),
            _ => None,
        });
        roots.collect()
    }

    /// Look at what is due, forget what nobody needs, and answer whoever waits for something that is known now.
    /// Returns when to do that again.
    fn tick(&mut self, now: Instant) -> Instant {
        self.forget(now);
        let shown = self.shown();
        let mut next = now + EVERY;
        let waited: HashSet<PathBuf> = self.waiting.iter().map(|w| w.folder.clone()).collect();
        for (root, known) in &mut self.known {
            let is_waited = || {
                waited
                    .iter()
                    .any(|f| matches!(self.folders.get(f), Some(Place::In(r, _)) if r == root))
            };
            let is_new = known.status.is_none() && is_waited();
            if !shown.contains(root) && !is_new {
                continue;
            }
            known.used = now;
            if known.is_running {
                continue;
            }
            if known.due > now {
                next = next.min(known.due);
                continue;
            }
            known.is_running = true;
            known.due = now + EVERY.max(known.took * 50);
            let repo = known.repo.clone();
            (self.start)(Box::new(move |run| {
                let started = Instant::now();
                let status = repo.status(run);
                Done::Status(repo.root, status, started.elapsed())
            }));
        }
        self.answer_waiting();
        next
    }

    fn forget(&mut self, now: Instant) {
        let waits = self.waiting.iter().map(|w| &w.folder);
        let needed: HashSet<PathBuf> = self.viewers.values().chain(waits).cloned().collect();
        let old = self.folders.keys().filter(|f| !needed.contains(*f));
        let old: Vec<PathBuf> = old.cloned().collect();
        for folder in old {
            self.folders.remove(&folder);
            self.unwatch(&folder);
        }
        let is_old = |k: &&Known| !k.is_running && now.duration_since(k.used) >= KEPT;
        let old = self.known.values().filter(is_old);
        let old: Vec<PathBuf> = old.map(|k| k.repo.root.clone()).collect();
        for root in old {
            let Some(known) = self.known.remove(&root) else {
                continue;
            };
            known.watched.iter().for_each(|p| self.unwatch(p));
            if known.version > 0 {
                self.out.batch(|em| em.destroy("repository", &known.id));
            }
        }
    }

    fn status(&mut self, root: &Path, status: Result<Status, Trouble>, took: Duration) {
        let Some(known) = self.known.get_mut(root) else {
            return;
        };
        known.is_running = false;
        known.took = took;
        if known.status.as_ref() == Some(&status) {
            return;
        }
        if let Err(trouble) = &status {
            tracing::info!("{}: {trouble:?}", root.display());
        }
        let had_one = known.status.is_some();
        known.status = Some(status);
        known.version += 1;
        let props = describe(known);
        self.out
            .batch(|em| em.upsert("repository", &known.id, &props));
        if had_one {
            let mut jobs = Vec::new();
            self.window.repository_changed(root, &self.out, &mut jobs);
            self.start_all(jobs);
        }
    }

    fn start_all(&self, jobs: Vec<Job>) {
        jobs.into_iter().for_each(|j| (self.start)(j));
    }

    // -- What others ask --------------------------------------------------------

    fn respond(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    fn answer_waiting(&mut self) {
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.retain(|one| match self.about(&one.folder, &one.kind) {
            Some(answer) => {
                self.respond(&one.kind, one.seq, &answer);
                false
            }
            None => true,
        });
        self.waiting = waiting;
    }

    /// `None` as long as nobody knows
    fn about(&self, folder: &Path, kind: &str) -> Option<Vec<Prop>> {
        let (root, inside) = match self.folders.get(folder)? {
            Place::Looking => return None,
            Place::Nowhere => return Some(Vec::new()),
            Place::In(root, inside) => (root, inside),
        };
        let known = self.known.get(root)?;
        let status = known.status.as_ref()?;
        let mut props = vec![val("repository", &*known.id)];
        let status = match status {
            Ok(status) => status,
            // The object says what is wrong.
            Err(_) if kind == "file-states" => return Some(props),
            Err(trouble) => return Some(error(trouble)),
        };
        if kind == "file-states" {
            let children: Vec<_> = status.children(inside).into_iter().take(LINES).collect();
            props.push(lines("names", &children, |(name, _)| name.clone()));
            props.push(lines("states", &children, |(_, s)| s.name().to_owned()));
            return Some(props);
        }
        let mut changes = status.inside(inside);
        props.push(val("count", changes.len().to_string()));
        changes.truncate(LINES);
        props.push(lines("paths", &changes, |c| show(&root.join(&c.path))));
        props.push(lines("states", &changes, |c| c.state.name().to_owned()));
        props.push(lines("from", &changes, |c| {
            let from = c.from.as_ref();
            from.map(|f| show(&root.join(f))).unwrap_or_default()
        }));
        Some(props)
    }

    fn request(&mut self, kind: &str, seq: u64, props: &[Prop]) {
        let path = get(props, "path").filter(|p| p.starts_with('/'));
        let Some(path) = path.map(PathBuf::from) else {
            let props = [
                val("error", "failed"),
                val("message", "The path is missing."),
            ];
            return self.respond(kind, seq, &props);
        };
        let id = get(props, "id").map(str::to_owned);
        let kind = kind.to_owned();
        let copies = self.copies.folder().to_owned();
        match &*kind {
            "file-states" | "changes" => {
                self.find(&path);
                self.renew(&path);
                self.waiting.push(Waiting {
                    seq,
                    kind,
                    folder: path,
                });
            }
            "branches" | "history" | "version" | "diff" => (self.start)(Box::new(move |run| {
                let answer = answer(run, &kind, &path, id.as_deref(), &copies);
                Done::Answer(kind, seq, answer.unwrap_or_else(|t| error(&t)))
            })),
            _ => self.respond(&kind, seq, &[val("error", "unhandled")]),
        }
    }

    /// Nobody looks at what isn't shown, so what is known about that can be old.
    fn renew(&mut self, folder: &Path) {
        let Some(Place::In(root, _)) = self.folders.get(folder) else {
            return;
        };
        let is_shown = self.shown().contains(root);
        if let Some(known) = self
            .known
            .get_mut(root)
            .filter(|k| !is_shown && !k.is_running)
        {
            known.status = None;
            known.due = Instant::now();
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let is_ours = |t: &str| t.rsplit(':').next() == Some(ALL);
                match targets.iter().any(|t| is_ours(t)) {
                    true => self.request(kind.as_str(), seq, &props),
                    false => self.respond(kind.as_str(), seq, &[val("error", "unhandled")]),
                }
            }
            Command::Message { kind, props, .. } if kind.as_str() == "show" => {
                if let Some(path) = get(&props, "path").filter(|p| p.starts_with('/')) {
                    let mut jobs = Vec::new();
                    self.window.show(Path::new(path), &self.out, &mut jobs);
                    self.start_all(jobs);
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let id = id.rsplit(':').next().unwrap_or_default();
                let mut jobs = Vec::new();
                // Whether this still runs
                let handled = kind.as_str() == "ping"
                    || (self.window).event(kind.as_str(), id, &props, &self.out, &mut jobs);
                self.start_all(jobs);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
            }
            Command::Upsert { kind, id, props } | Command::Patch { kind, id, props }
                if kind == "version-viewer" =>
            {
                if let Some(path) = get(&props, "path").filter(|p| p.starts_with('/')) {
                    let path = PathBuf::from(path);
                    self.viewers.insert(id.to_string(), path.clone());
                    self.find(&path);
                }
            }
            Command::Destroy { kind, id } if kind == "version-viewer" => {
                self.viewers.remove(&*id);
            }
            _ => {}
        }
    }

    fn done(&mut self, done: Done, now: Instant) {
        let mut jobs = Vec::new();
        match done {
            Done::Found(folder, found) => self.found(folder, found, now),
            Done::Status(root, status, took) => self.status(&root, status, took),
            Done::Answer(kind, seq, props) => self.respond(&kind, seq, &props),
            Done::Loaded(number, result) => {
                self.window.loaded_now(number, result, &self.out, &mut jobs);
            }
            Done::Looked(number, look) => self.window.looked(number, look, &self.out),
            Done::Restored(result) => self.window.restored(result, &self.out, &mut jobs),
        }
        self.start_all(jobs);
    }

    /// Returns whether to go on.
    fn update(&mut self, input: Input, now: Instant) -> bool {
        self.window.now = Zoned::now();
        match input {
            Input::Commands(commands) => commands.into_iter().for_each(|c| self.command(c)),
            Input::Done(done) => self.done(done, now),
            Input::Changed(path) => self.changed(&path, now),
            Input::News(news) => {
                let mut jobs = Vec::new();
                self.window.hear(news, &self.out, &mut jobs);
                self.start_all(jobs);
            }
            Input::End => return false,
        }
        true
    }
}

/// The props of a `repository`
fn describe(known: &Known) -> Vec<Prop> {
    let mut props = vec![
        val("path", show(&known.repo.root)),
        val("name", clean(&known.repo.name(), 200)),
        val("kind", known.repo.tool.program()),
        val("version", known.version.to_string()),
    ];
    match &known.status {
        Some(Ok(status)) => {
            props.push(val("state", "ok"));
            props.push(val("branch", clean(&status.branch, 200)));
            props.push(val("changes", status.changes.len().to_string()));
            props.push(val("ahead", status.ahead.to_string()));
            props.push(val("behind", status.behind.to_string()));
        }
        Some(Err(trouble)) => {
            props.push(val("state", trouble.word()));
            props.push(val("message", trouble.text()));
        }
        None => props.push(val("state", "loading")),
    }
    props
}

/// The answers for which something has to run just for them
fn answer(
    run: &dyn Run,
    kind: &str,
    path: &Path,
    id: Option<&str>,
    copies: &Path,
) -> Result<Vec<Prop>, Trouble> {
    if kind == "branches" {
        let real = path.canonicalize().map_err(|_| Trouble::Nowhere)?;
        let repo = Repo::find(&real).ok_or(Trouble::Nowhere)?;
        repo.open(run)?;
        let all = repo.branches(run)?;
        return Ok(vec![lines("names", &all, |b| b.clone())]);
    }
    let loaded = look::load(run, path)?;
    if loaded.is_folder {
        return Err(Trouble::Other("a folder has no versions".into()));
    }
    let versions = loaded.items.iter().filter_map(|i| match i {
        look::Item::Version(v) => Some(v.clone()),
        _ => None,
    });
    let versions: Vec<Version> = versions.collect();
    if kind == "history" {
        return Ok(vec![
            val("count", versions.len().to_string()),
            lines("ids", &versions, |v| v.id.clone()),
            lines("authors", &versions, |v| v.author.clone()),
            lines("times", &versions, |v| v.time.to_string()),
            lines("titles", &versions, |v| v.title.clone()),
            lines("paths", &versions, |v| {
                show(&loaded.repo.root.join(&v.path))
            }),
        ]);
    }
    // Without a version, `diff` is about what isn't committed, and `version` the last one.
    let index = match (id, kind) {
        (Some(id), _) => position(&loaded, |v| v.id == id),
        (None, "diff") => match loaded.items.first() {
            Some(look::Item::Current) => Some(0),
            _ => {
                return Ok(vec![
                    val("added", "0"),
                    val("removed", "0"),
                    val("text", ""),
                ]);
            }
        },
        (None, _) => position(&loaded, |_| true),
    };
    let index = index.ok_or(Trouble::Nowhere)?;
    let look = look::look(run, &loaded, index, copies);
    if kind == "version" {
        return match look.preview {
            look::Preview::File(path, _) => Ok(vec![val("file", show(&path))]),
            look::Preview::Trouble(trouble) => Err(trouble),
            look::Preview::Gone | look::Preview::Folder => Err(Trouble::Nowhere),
        };
    }
    let diff = look.diff.ok_or(Trouble::Other("no text".into()))?;
    let mut text = unified(&diff);
    let is_cut = text.len() > LARGEST_TEXT;
    if is_cut {
        let end = (0..=LARGEST_TEXT).rev().find(|i| text.is_char_boundary(*i));
        text.truncate(end.unwrap_or(0));
    }
    let mut props = vec![
        val("added", diff.added.to_string()),
        val("removed", diff.removed.to_string()),
        val("text", text),
    ];
    props.extend(is_cut.then(|| byo_kit::out::flag("cut")));
    Ok(props)
}

/// How many bytes of a diff are in an answer
const LARGEST_TEXT: usize = 256 * 1024;

fn position(loaded: &Loaded, is_it: impl Fn(&Version) -> bool) -> Option<usize> {
    let mut all = loaded.items.iter();
    all.position(|i| matches!(i, look::Item::Version(v) if is_it(v)))
}

/// As `diff -u` writes it, without the names of the files
fn unified(diff: &byo_kit::diff::Diff) -> String {
    use byo_kit::diff::Kind;
    let mut text = String::new();
    for hunk in &diff.hunks {
        let count = |without: Kind| -> usize {
            let runs = hunk.runs.iter().filter(|r| r.kind != without);
            runs.map(|r| r.lines.len()).sum()
        };
        let (old, new) = (count(Kind::New), count(Kind::Old));
        // Nothing is before the first line.
        let start = |at: usize, count: usize| at.saturating_sub(usize::from(count == 0));
        let (from, to) = (start(hunk.at.0, old), start(hunk.at.1, new));
        text += &format!("@@ -{from},{old} +{to},{new} @@\n");
        for run in &hunk.runs {
            let sign = match run.kind {
                Kind::Same => ' ',
                Kind::Old => '-',
                Kind::New => '+',
            };
            for line in &run.lines {
                text += &format!("{sign}{line}\n");
            }
        }
    }
    text
}

/// Threads that do what takes long. If all are busy, the rest waits.
fn workers(run: Arc<dyn Run>, done: &Sender<Input>) -> Sender<Job> {
    let (sender, jobs) = mpsc::channel::<Job>();
    let jobs: Arc<Mutex<Receiver<Job>>> = Arc::new(Mutex::new(jobs));
    for _ in 0..WORKERS {
        let (jobs, done, run) = (jobs.clone(), done.clone(), run.clone());
        std::thread::spawn(move || {
            loop {
                let job = match jobs.lock() {
                    Ok(jobs) => jobs.recv(),
                    Err(_) => return,
                };
                let Ok(job) = job else { return };
                if done.send(Input::Done(job(&*run))).is_err() {
                    return;
                }
            }
        });
    }
    sender
}

fn watcher(sender: Sender<Input>) -> Option<notify::RecommendedWatcher> {
    let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        if !event.kind.is_access() {
            for path in event.paths {
                let _ = sender.send(Input::Changed(path));
            }
        }
    });
    watcher
        .inspect_err(|e| tracing::warn!("can't watch folders: {e}"))
        .ok()
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let jobs = workers(Arc::new(Programs::default()), &sender);
    let news = sender.clone();
    let mut versions = Versions::new(
        SharedOut::new(io::stdout()),
        move |job| drop(jobs.send(job)),
        move |n| drop(news.send(Input::News(n))),
        watcher(sender.clone()),
        Copies::new(),
    );
    versions.start();
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    loop {
        let next = versions.tick(Instant::now());
        let wait = next.saturating_duration_since(Instant::now());
        match inputs.recv_timeout(wait) {
            Ok(input) => {
                if !versions.update(input, Instant::now()) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    versions.copies.clear();
}

#[cfg(test)]
mod tests;
