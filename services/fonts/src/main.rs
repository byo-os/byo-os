//! Knows which fonts there are, for everyone who wants to show or choose them, installs and
//! removes those of the user, and has the panel with which people choose one. See `FONTS.md`.

mod answer;
mod choice;
mod chooser;
mod face;
mod kind;
mod library;
mod pickers;
mod saved;
#[cfg(test)]
mod tests;
mod windows;

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use answer::{Answer, Which};
use byo::memory::Stash;
use byo::protocol::RequestKind;
use byo::{Command, Prop};
use byo_kit::out::{SharedOut, val};
use byo_kit::props::get;
use library::{Family, Folders, Library, Removed, Scanner};
use pickers::Pickers;
use saved::Saved;

/// Who gets the requests
const ALL: &str = "all";

/// The app that shows what this does
const APP: &str = "org.byo.FontBook";

/// Larger tables are in shared memory.
const MAX_INLINE: usize = 16 * 1024;

/// How many of these are kept, for those who haven't opened them yet
const KEPT: usize = 16;

/// How many files can be installed at once
const MAX_INSTALL: usize = 5000;

/// What takes longer than this is shown as a task.
const PATIENCE: Duration = Duration::from_secs(1);

/// How many requests can wait. Whoever has more gets an error.
const MAX_WAITING: usize = 200;

enum Input {
    Commands(Vec<Command>),
    /// Something in one of the folders
    Changed,
    /// So many files of an installation are done.
    Progress(u64, usize),
    Done(Done),
    End,
}

/// What a thread has done
#[derive(Default)]
struct Done {
    library: Option<Library>,
    /// What was asked, by which number, and the answer
    answer: Option<(&'static str, u64, Result<Answer, String>)>,
    /// The installation that is over
    install: Option<u64>,
}

/// What people do with a family
#[derive(Debug, Clone, Copy, PartialEq)]
enum Change {
    Remove,
    Enable,
    Disable,
}

/// What changes the fonts. One thread does these after each other.
enum Job {
    Scan,
    Install {
        seq: u64,
        files: Vec<PathBuf>,
        stop: Arc<AtomicBool>,
    },
    Change(Change, u64, Family),
    /// Bring back a family with this name.
    Restore(u64, String),
}

/// What only reads them, in another thread
enum Look {
    Font(u64, Which, Arc<Library>),
    Glyphs(u64, Which),
}

/// Fonts that are being installed
struct Install {
    count: usize,
    start: Instant,
    has_task: bool,
    stop: Arc<AtomicBool>,
}

struct Fonts {
    out: SharedOut,
    folder: PathBuf,
    /// `None` until all have been read for the first time
    library: Option<Arc<Library>>,
    jobs: Sender<Job>,
    looks: Sender<Look>,
    waiting: usize,
    installs: HashMap<u64, Install>,
    /// Shared memory that others may still want to open
    files: VecDeque<File>,
    pickers: Pickers,
}

/// Install files, as far as that works.
fn install(
    files: &[PathBuf],
    folders: &Folders,
    stop: &AtomicBool,
    tell: &mut dyn FnMut(usize),
) -> Result<Answer, String> {
    let (mut families, mut errors) = (Vec::new(), Vec::new());
    let mut count = 0;
    for (i, file) in files.iter().enumerate() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        tell(i);
        match library::install(file, folders) {
            Ok(new) => {
                count += 1;
                families.extend(new);
            }
            Err(e) => {
                let name = file.file_name().unwrap_or(file.as_os_str());
                errors.push(format!("{}: {e}", name.to_string_lossy()));
            }
        }
    }
    if count == 0 && !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    families.sort();
    families.dedup();
    let mut props = vec![
        val("count", count.to_string()),
        val("families", families.join("\n")),
    ];
    if !errors.is_empty() {
        props.push(val("errors", errors.join("\n")));
    }
    Ok(Answer { props, table: None })
}

fn change(
    job: Job,
    folders: &Folders,
    (scanner, removed): (&mut Scanner, &mut Removed),
    tell: &mut dyn FnMut(usize),
) -> Done {
    let mut done = Done::default();
    match job {
        Job::Scan => {}
        Job::Install { seq, files, stop } => {
            let result = install(&files, folders, &stop, tell);
            done.answer = Some(("install", seq, result));
            done.install = Some(seq);
        }
        Job::Change(change, seq, family) => {
            let (kind, result) = match change {
                Change::Remove => ("remove", library::remove(&family, folders, removed)),
                Change::Enable => ("enable", library::set_enabled(&family, folders, true)),
                Change::Disable => ("disable", library::set_enabled(&family, folders, false)),
            };
            done.answer = Some((kind, seq, result.map(|()| Answer::default())));
        }
        Job::Restore(seq, name) => {
            let result = library::restore(&name, folders, removed);
            done.answer = Some(("restore", seq, result.map(|()| Answer::default())));
        }
    }
    done.library = Some(scanner.scan(folders));
    done
}

fn look(look: Look) -> Done {
    let answer = match look {
        Look::Font(seq, which, library) => ("font", seq, answer::font(&which, &library)),
        Look::Glyphs(seq, which) => ("glyphs", seq, answer::glyphs(&which)),
    };
    Done {
        answer: Some(answer),
        ..Done::default()
    }
}

/// Put a table where others can read it.
fn stash(table: &str) -> io::Result<File> {
    let mut stash = Stash::new()?;
    stash.write_all(table.as_bytes())?;
    stash.into_file()
}

impl Fonts {
    fn new(out: SharedOut, folder: PathBuf, jobs: Sender<Job>, looks: Sender<Look>) -> Self {
        Self {
            pickers: Pickers::new(out.clone()),
            out,
            folder,
            library: None,
            jobs,
            looks,
            waiting: 0,
            installs: HashMap::new(),
            files: VecDeque::new(),
        }
    }

    /// Say that there are other fonts than before.
    fn set_library(&mut self, new: Library) {
        let is_same = |old: &Arc<Library>| old.version == new.version;
        let is_first = self.library.is_none();
        if self.library.as_ref().is_some_and(is_same) {
            return;
        }
        let version = val("version", new.version.as_str());
        let new = Arc::new(new);
        self.library = Some(new.clone());
        self.out.batch(|em| match is_first {
            true => {
                let folder = val("folder", self.folder.to_string_lossy());
                em.upsert("font-library", ALL, &[version, folder])
            }
            false => em.patch("font-library", ALL, &[version]),
        });
        self.pickers.set_library(new);
    }

    fn answer(&mut self, kind: &str, seq: u64, result: Result<Answer, String>) {
        let mut answer = result.unwrap_or_else(|e| Answer {
            props: vec![val("error", e)],
            table: None,
        });
        match answer.table {
            Some(table) if table.len() > MAX_INLINE => match stash(&table) {
                Ok(file) => {
                    answer.props.push(val("path", byo::memory::path_of(&file)));
                    self.files.push_back(file);
                    if self.files.len() > KEPT {
                        self.files.pop_front();
                    }
                }
                Err(e) => answer.props = vec![val("error", e.to_string())],
            },
            Some(table) => answer.props.push(val("text", table)),
            None => {}
        }
        self.out.batch(|em| em.response(kind, seq, &answer.props));
    }

    fn done(&mut self, done: Done) {
        if let Some(library) = done.library {
            self.set_library(library);
        }
        if let Some(install) = done
            .install
            .and_then(|id| Some((id, self.installs.remove(&id)?)))
            && install.1.has_task
        {
            let id = format!("install-{}", install.0);
            self.out.batch(|em| em.destroy("task", &id));
        }
        if let Some((kind, seq, result)) = done.answer {
            self.waiting -= 1;
            self.answer(kind, seq, result);
        }
    }

    /// Show how far an installation is, if it takes long.
    fn progress(&mut self, seq: u64, count: usize) {
        let Some(install) = self.installs.get_mut(&seq) else {
            return;
        };
        let id = format!("install-{seq}");
        let done = val("done", count.to_string());
        if install.has_task {
            return self.out.batch(|em| em.patch("task", &id, &[done]));
        }
        if install.start.elapsed() < PATIENCE {
            return;
        }
        install.has_task = true;
        let props = [
            val("title", "Installing fonts"),
            done,
            val("total", install.count.to_string()),
            val("unit", "files"),
            val("app-id", APP),
            val("can", "cancel"),
        ];
        self.out.batch(|em| em.upsert("task", &id, &props));
    }

    /// Do what someone asks for, or find out who does. `Ok(None)` is for what takes longer.
    fn request(&mut self, kind: &str, seq: u64, props: &[Prop]) -> Result<Option<Answer>, String> {
        let library = self.library.clone().ok_or("Fonts are still loading")?;
        if kind == "fonts" {
            return Ok(Some(answer::families(&library, props)));
        }
        if self.waiting >= MAX_WAITING {
            return Err("Too many requests at once. Try again in a moment".into());
        }
        let family = || {
            let name = get(props, "family").ok_or("No font was specified")?;
            let family = library.find(name).ok_or("This font isn’t installed")?;
            Ok::<_, String>(family.clone())
        };
        let change = |change| Ok::<_, String>(Job::Change(change, seq, family()?));
        let job = match kind {
            "font" | "glyphs" => {
                let which = Which::read(&library, props)?;
                let look = match kind {
                    "font" => Look::Font(seq, which, library.clone()),
                    _ => Look::Glyphs(seq, which),
                };
                self.waiting += 1;
                self.looks.send(look).map_err(|e| e.to_string())?;
                return Ok(None);
            }
            "remove" => change(Change::Remove)?,
            "restore" => {
                let name = get(props, "family").ok_or("No font was specified")?;
                Job::Restore(seq, name.to_owned())
            }
            "enable" => change(Change::Enable)?,
            "disable" => change(Change::Disable)?,
            "install" => {
                let files = get(props, "paths").unwrap_or_default().lines();
                let files: Vec<_> = files.filter(|f| !f.is_empty()).map(PathBuf::from).collect();
                match files.len() {
                    0 => return Err("No files were specified".into()),
                    1..=MAX_INSTALL if files.iter().all(|f| f.is_absolute()) => {}
                    1..=MAX_INSTALL => return Err("The paths have to be absolute".into()),
                    _ => return Err(format!("Only {MAX_INSTALL} files can be installed at once")),
                }
                let install = Install {
                    count: files.len(),
                    start: Instant::now(),
                    has_task: false,
                    stop: Arc::default(),
                };
                let stop = install.stop.clone();
                self.installs.insert(seq, install);
                Job::Install { seq, files, stop }
            }
            _ => return Err("unhandled".into()),
        };
        self.waiting += 1;
        self.jobs.send(job).map_err(|e| e.to_string())?;
        Ok(None)
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                if kind == RequestKind::Expand {
                    let object = targets.first().map(|t| t.to_string()).unwrap_or_default();
                    return self.pickers.expand(seq, &object, &props);
                }
                let is_ours = targets.first().is_some_and(|t| &**t == ALL);
                let result = match is_ours {
                    true => self.request(kind.as_str(), seq, &props),
                    false => Err("unhandled".into()),
                };
                if let Some(answer) = result.transpose() {
                    self.answer(kind.as_str(), seq, answer);
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                if let Some(handled) = self.pickers.event(kind.as_str(), &id, &props) {
                    let handled = [val("handled", handled.to_string())];
                    return self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                }
                if kind.as_str() == "cancel"
                    && let Some(number) = id.strip_prefix("install-")
                    && let Some(install) = number.parse().ok().and_then(|n| self.installs.get(&n))
                {
                    install.stop.store(true, Ordering::Relaxed);
                }
                self.out
                    .batch(|em| em.ack(kind.as_str(), seq, &[val("handled", "true")]));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => self.pickers.message(kind.as_str(), &target, &props),
            Command::Response { seq, props, .. } => self.pickers.answered(seq, &props),
            Command::Upsert { kind, id, props } | Command::Patch { kind, id, props }
                if kind == "window-info" || kind == "theme" =>
            {
                self.pickers.heard(&kind, &id, &props);
            }
            Command::Destroy { kind, id } => self.pickers.removed(&kind, &id),
            _ => {}
        }
    }
}

/// Watch the folders with fonts. Those that come later are found when something else changes.
fn watch(folders: &Folders, sender: Sender<Input>) -> Option<notify::RecommendedWatcher> {
    use notify::Watcher;
    // One that isn't there can't be watched. A component can come at any time.
    let of_components = byo_kit::component::list::own_folder().join("fonts");
    for mine in [&folders.user, &folders.disabled, &of_components] {
        let _ = std::fs::create_dir_all(mine);
    }
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|e| !e.kind.is_access()) {
            let _ = sender.send(Input::Changed);
        }
    })
    .ok()?;
    let mut add = |folder: &Path| {
        if folder.is_dir()
            && let Err(e) = watcher.watch(folder, notify::RecursiveMode::Recursive)
        {
            tracing::warn!("can't watch {}: {e}", folder.display());
        }
    };
    folders.all().for_each(&mut add);
    Some(watcher)
}

/// Do all that comes, in a thread of its own, so that nobody waits for it.
fn work<T: Send + 'static>(
    jobs: Receiver<T>,
    inputs: Sender<Input>,
    mut f: impl FnMut(T, &Sender<Input>) -> Done + Send + 'static,
) {
    std::thread::spawn(move || {
        for job in jobs {
            let done = f(job, &inputs);
            if inputs.send(Input::Done(done)).is_err() {
                return;
            }
        }
    });
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let folders = Folders::of_user();
    let (sender, inputs) = mpsc::channel();
    let (jobs, job_list) = mpsc::channel();
    let (looks, look_list) = mpsc::channel();
    let _watcher = watch(&folders, sender.clone());
    let out = SharedOut::new(io::stdout());
    let mut fonts = Fonts::new(out, folders.user.clone(), jobs.clone(), looks);
    fonts.pickers.start(Saved::load(saved::file()));

    let (mut scanner, mut removed) = (Scanner::default(), Removed::default());
    work(job_list, sender.clone(), move |job, inputs| {
        let id = match &job {
            Job::Install { seq, .. } => *seq,
            _ => 0,
        };
        let mut tell = |count| drop(inputs.send(Input::Progress(id, count)));
        change(job, &folders, (&mut scanner, &mut removed), &mut tell)
    });
    work(look_list, sender.clone(), |job, _| look(job));
    let _ = jobs.send(Job::Scan);

    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    // When something has changed. Installing a package changes many files after each other.
    let mut changed: Option<Instant> = None;
    loop {
        const REST: Duration = Duration::from_millis(500);
        let input = match changed {
            None => inputs.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(since) => inputs.recv_timeout(REST.saturating_sub(since.elapsed())),
        };
        match input {
            Ok(Input::Commands(commands)) => commands.into_iter().for_each(|c| fonts.command(c)),
            Ok(Input::Changed) => {
                changed.get_or_insert_with(Instant::now);
            }
            Ok(Input::Progress(id, count)) => fonts.progress(id, count),
            Ok(Input::Done(done)) => fonts.done(done),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if changed.is_some_and(|c| c.elapsed() >= REST) {
            changed = None;
            let _ = jobs.send(Job::Scan);
        }
    }
}
