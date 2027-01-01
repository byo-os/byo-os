//! Cuts, crops, combines and converts videos.
//!
//! What someone does only changes a list of clips, see `project.rs`. `ffmpeg` makes a new file of it in the end, and the
//! files that it is made of are never written to.

mod draw;
mod export;
#[cfg(test)]
mod export_tests;
mod geometry;
mod job;
mod media;
mod pictures;
mod preview;
mod project;
mod store;
mod time;
mod timeline;
mod tools;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use byo::{Command, Prop, mime};
use byo_capture::program;
use byo_kit::alert::Answer;
use byo_kit::component::{self, Installer};
use byo_kit::icons::Picture;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::uri;
use byo_kit::{tr, tr_now, trn};

use crate::export::{Codec, Container, Options, Preset, SoundKind};
use crate::geometry::{Handle, Rect};
use crate::job::Job;
use crate::media::{Library, Media, name_of};
use crate::pictures::{Pictures, Queue, Wanted};
use crate::preview::{Preview, TICK};
use crate::project::{Clip, End, History, Project, Sound};
use crate::store::{Draft, ENDING};
use crate::time::{Rate, Time};
use crate::timeline::{Hit, Timeline};
use crate::tools::{Abilities, Control, Failure};

const APP: &str = "org.byo.VideoEditor";

/// Files that are dropped or pasted
const LIST: &str = "text/uri-list";

/// What takes longer than this has a task.
const LONG: Duration = Duration::from_secs(1);
/// Nobody still looks after that, so a notification says that it is done.
const AWAY: Duration = Duration::from_secs(10);
/// How long after a change everything is saved
const SOON: Duration = Duration::from_millis(500);
/// How far the pointer has to move before something is dragged
const SLOP: f64 = 5.0;

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    /// The orchestrator has gone.
    Gone,
    Abilities(Result<Abilities, String>),
    /// About installing ffmpeg
    Component(component::News),
    /// What is in some files, and what that is for
    Read(Purpose, Vec<(PathBuf, Result<Media, String>)>),
    /// Where a file can be cut without encoding
    Keys(PathBuf, Result<Vec<Time>, String>),
    Picture(Wanted, Option<Picture>),
    /// How loud a sound of a file is
    Peaks(PathBuf, usize, Vec<u8>),
    Progress(f64),
    Exported(Result<(), Failure>),
}

/// What files are looked into for
enum Purpose {
    /// Put them before the clip with this index.
    Add(usize),
    /// They are what a project is made of. The rest is what it was saved as.
    Load(Box<Draft>),
    /// It is for the whole video, such as music.
    Sound,
    /// It takes the place of one that isn't there any more.
    Instead(PathBuf),
}

/// What someone is choosing a file for
#[derive(Debug, Clone, PartialEq)]
enum Asking {
    Add,
    Open,
    Save,
    Sound,
    Export,
    Instead(PathBuf),
}

/// What happens to the project that is there now, once that is saved or not needed
#[derive(Debug, Clone, PartialEq)]
enum Then {
    New,
    /// Someone chooses another one.
    Choose,
    Open(PathBuf),
    /// These files are the start of a new one.
    Add(Vec<PathBuf>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sheet {
    Export,
    Unsaved,
}

/// What the pointer has
#[derive(Debug, Clone, Copy, PartialEq)]
enum Held {
    Playhead,
    /// A clip, where it was pressed, and where the pointer is once it was moved
    Clip(u64, f64, Option<f64>),
    /// An end of a clip, where it was pressed, and where that was in the file
    End(u64, End, f64, Time),
    /// A part of the frame of a crop, where it was pressed, and how that was
    Frame(Handle, (f64, f64), Rect),
}

/// A crop that someone is changing
#[derive(Debug, Clone, PartialEq)]
struct Cropping {
    clip: u64,
    /// In pixels of the whole picture, turned as it is seen
    frame: Rect,
    /// The proportions, by name
    ratio: String,
}

/// A file that is being made
struct Running {
    control: Arc<Control>,
    to: PathBuf,
    since: Instant,
    has_task: bool,
    is_paused: bool,
    /// From 0 to 1
    share: f64,
}

/// One that is done
#[derive(Debug, Clone, PartialEq)]
struct Finished {
    path: PathBuf,
    bytes: u64,
}

struct App {
    out: SharedOut,
    sender: Sender<Input>,
    /// Where the project is saved all the time
    folder: PathBuf,
    is_open: bool,
    /// It ends once everything is done.
    is_closing: bool,
    project: Project,
    history: History,
    library: Library,
    /// Where the project was saved
    file: Option<PathBuf>,
    /// The last try to save it there didn't work.
    has_failed: bool,
    /// Since when something isn't saved
    changed: Option<Instant>,
    /// Nothing until it is known
    abilities: Option<Result<Abilities, String>>,
    installer: Installer,
    /// The clip that is selected
    chosen: Option<u64>,
    preview: Preview,
    timeline: Timeline,
    pictures: Pictures,
    queue: Queue,
    peaks: HashMap<(PathBuf, usize), Vec<u8>>,
    /// What someone finds out how loud it is
    listeners: Sender<(PathBuf, usize)>,
    heard: HashSet<(PathBuf, usize)>,
    /// Files of which someone finds out where they can be cut
    keys: HashSet<PathBuf>,
    held: Option<Held>,
    cropping: Option<Cropping>,
    options: Options,
    is_detailed: bool,
    sheet: Option<Sheet>,
    then: Option<Then>,
    running: Option<Running>,
    finished: Option<Finished>,
    /// The last file that was made, also when nobody has to see that any more
    exported: Option<PathBuf>,
    /// What went wrong, until something else is done
    problem: String,
    /// How many times files are being looked into
    reading: usize,
    asking: Option<Asking>,
    /// The `drag` that each `?paste` is for, and before which clip it goes
    pasting: HashMap<u64, (String, usize)>,
    /// Before which clip something would go that is dragged now
    drop_at: Option<usize>,
    /// What there is to change about a clip is shown.
    has_details: bool,
    /// The size of what is inside of the window, and what there is for the picture
    width: f64,
    space: (f64, f64),
    next: u64,
    now: Instant,
    parts: draw::Drawn,
}

impl App {
    fn new(out: SharedOut, sender: Sender<Input>, folder: PathBuf) -> Self {
        let queue = Queue::default();
        let (listeners, wishes) = channel::<(PathBuf, usize)>();
        let (work, give) = (queue.clone(), sender.clone());
        std::thread::spawn(move || {
            pictures::work(&work, |wanted, picture| {
                give.send(Input::Picture(wanted, picture)).is_ok()
            });
        });
        let give = sender.clone();
        std::thread::spawn(move || {
            for (path, track) in wishes {
                let result = pictures::listen(&path, track, |peaks| {
                    let peaks = Input::Peaks(path.clone(), track, peaks.to_vec());
                    give.send(peaks).is_ok()
                });
                if let Err(e) = result {
                    tracing::warn!("{}: {e}", path.display());
                }
            }
        });
        Self {
            out,
            sender,
            folder,
            is_open: false,
            is_closing: false,
            project: Project::default(),
            history: History::default(),
            library: Library::new(),
            file: None,
            has_failed: false,
            changed: None,
            abilities: None,
            installer: Installer::new(&program::FFMPEG, APP),
            chosen: None,
            preview: Preview::default(),
            timeline: Timeline::default(),
            pictures: Pictures::default(),
            queue,
            peaks: HashMap::new(),
            listeners,
            heard: HashSet::new(),
            keys: HashSet::new(),
            held: None,
            cropping: None,
            options: Options::of(Preset::Good, true),
            is_detailed: false,
            sheet: None,
            then: None,
            running: None,
            finished: None,
            exported: None,
            problem: String::new(),
            reading: 0,
            asking: None,
            pasting: HashMap::new(),
            drop_at: None,
            has_details: true,
            width: 0.0,
            space: (0.0, 0.0),
            next: 0,
            now: Instant::now(),
            parts: draw::Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn open(&mut self) {
        self.is_closing = false;
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.go(self.preview.position);
    }

    /// Who it is, and what people have chosen before
    fn begin(&mut self) {
        self.page(|page| {
            page.put("app", "main", &[val("app-id", APP)]);
            for (key, default) in [
                ("preset", Preset::Good.name()),
                ("hardware", "true"),
                ("details", "true"),
            ] {
                let props = [
                    val("domain", "video-editor"),
                    val("key", key),
                    val("default", default),
                ];
                page.put("setting", &format!("set-{key}"), &props);
            }
        });
        byo_kit::formats::observe(&self.out);
        self.look_for_tools();
    }

    fn look_for_tools(&self) {
        let sender = self.sender.clone();
        std::thread::spawn(move || drop(sender.send(Input::Abilities(Abilities::find()))));
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let mut page = Page::new(());
        draw::all(self, &mut page);
        page.send(&self.out);
        // Nothing shows them any more.
        self.pictures.clean(&self.out);
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn media(&self, clip: &Clip) -> Option<&Media> {
        self.library.get(&clip.path)
    }

    fn chosen(&self) -> Option<&Clip> {
        self.project.get(self.chosen?)
    }

    /// The clip that is selected, or else the one that is seen
    fn current(&self) -> Option<u64> {
        let seen = || self.project.at(self.preview.position).map(|(_, c, _)| c.id);
        self.chosen().map(|c| c.id).or_else(seen)
    }

    // -- Changes --------------------------------------------------------------------------

    /// Change the project. Changes with the same `what` in a row are undone together, unless it is empty.
    fn change(&mut self, what: &str, f: impl FnOnce(&mut Project, &Library)) {
        self.apply(what, f);
        self.update();
    }

    /// Change only how something sounds or fades, which goes on playing meanwhile.
    fn adjust(&mut self, what: &str, f: impl FnOnce(&mut Project, &Library)) {
        self.apply(what, f);
        self.changed.get_or_insert(self.now);
        self.draw();
    }

    fn apply(&mut self, what: &str, f: impl FnOnce(&mut Project, &Library)) {
        self.history.before(&self.project, what);
        f(&mut self.project, &self.library);
        if what.is_empty() {
            self.history.forget_if_same(&self.project);
        }
    }

    /// The project is another one than before.
    fn update(&mut self) {
        self.changed.get_or_insert(self.now);
        if self.chosen().is_none() {
            self.chosen = None;
        }
        let there = |c: &Cropping| self.project.get(c.clip).is_some();
        if !self.cropping.as_ref().is_some_and(there) {
            self.cropping = None;
        }
        self.go(self.preview.position);
    }

    /// Show what is there at a time.
    fn go(&mut self, to: Time) {
        let sound = self.project.sound.as_ref().map(|s| s.path.clone());
        self.preview.set_track(sound.as_deref());
        let mut page = Page::new(());
        self.preview.go(to, &self.project, &self.library, &mut page);
        page.send(&self.out);
        self.draw();
    }

    /// The same, and have the timeline show it, too.
    fn reveal(&mut self, to: Time) {
        let length = self.project.length();
        self.timeline.reveal(to.min(length), length);
        self.go(to);
    }

    fn undo(&mut self, is_back: bool) {
        let is_done = match is_back {
            true => self.history.undo(&mut self.project),
            false => self.history.redo(&mut self.project),
        };
        if is_done {
            self.listen();
            self.update();
        }
    }

    /// Save it, so that nothing is lost.
    fn save(&mut self) {
        self.changed = None;
        let mut result = self.keep();
        if let Some(file) = &self.file {
            let saved = store::save(file, &self.project);
            self.has_failed = saved.is_err();
            result = result.and(saved);
        }
        if let Err(e) = result {
            self.problem = tr!("Couldn’t save the project: {error}", error = e);
            self.draw();
        }
    }

    /// Only so that it is there the next time
    fn keep(&self) -> Result<(), String> {
        let draft = Draft {
            project: self.project.clone(),
            file: self.file.clone(),
            position: self.preview.position,
        };
        store::keep(&self.folder, &draft)
    }

    /// Someone would lose it if there was another one now.
    fn is_unsaved(&self) -> bool {
        (self.file.is_none() || self.has_failed) && !self.project.is_empty()
    }

    /// Have another project. If this one was never saved, ask about that first.
    fn leave(&mut self, then: Then) {
        self.then = Some(then);
        // Then it is known whether that works.
        if self.changed.is_some() {
            self.save();
        }
        if self.is_unsaved() {
            return self.open_sheet(Sheet::Unsaved);
        }
        self.go_on();
    }

    fn go_on(&mut self) {
        let Some(then) = self.then.take() else {
            return;
        };
        if self.changed.is_some() {
            self.save();
        }
        match then {
            Then::New => self.start(Draft::default()),
            Then::Choose => self.ask(Asking::Open),
            Then::Open(path) => match store::open(&path) {
                Ok(project) => self.load(Draft {
                    project,
                    file: Some(path),
                    position: Time::ZERO,
                }),
                Err(e) => {
                    self.problem = tr!(
                        "Couldn’t open “{name}”. {error}",
                        name = name_of(&path),
                        error = e
                    );
                    self.draw();
                }
            },
            Then::Add(paths) => {
                self.start(Draft::default());
                self.add(paths, 0);
            }
        }
    }

    /// Look into the files of a project, and then show it.
    fn load(&mut self, draft: Draft) {
        let paths = draft.project.paths();
        self.read(paths, Purpose::Load(Box::new(draft)));
    }

    /// This is the project now.
    fn start(&mut self, draft: Draft) {
        self.project = draft.project;
        self.project.repair(&self.library);
        self.file = draft.file;
        self.has_failed = false;
        self.history.clear();
        self.preview.clear();
        self.timeline.show_all();
        (self.chosen, self.cropping, self.held) = (None, None, None);
        (self.finished, self.exported) = (None, None);
        self.problem.clear();
        self.preview.position = draft.position;
        self.listen();
        self.update();
    }

    // -- Files --------------------------------------------------------------------------------

    /// Find out what is in files, in a thread.
    fn read(&mut self, paths: Vec<PathBuf>, purpose: Purpose) {
        self.reading += 1;
        let sender = self.sender.clone();
        let known: Library = paths
            .iter()
            .filter_map(|p| Some((p.clone(), self.library.get(p)?.clone())))
            .collect();
        std::thread::spawn(move || {
            let all = paths.into_iter().map(|path| {
                let media = match known.get(&path).filter(|_| path.is_file()) {
                    Some(media) => Ok(media.clone()),
                    None => tools::probe(&path),
                };
                (path, media)
            });
            let _ = sender.send(Input::Read(purpose, all.collect()));
        });
        self.draw();
    }

    fn add(&mut self, paths: Vec<PathBuf>, at: usize) {
        if !paths.is_empty() {
            self.problem.clear();
            self.read(paths, Purpose::Add(at));
        }
    }

    /// Files that someone has opened with this app: projects, or what they are made of
    fn open_files(&mut self, paths: Vec<PathBuf>, is_new: bool) {
        if let Some(project) = paths.iter().find(|p| store::is_project(p)) {
            return self.leave(Then::Open(project.clone()));
        }
        if is_new && !paths.is_empty() {
            return self.leave(Then::Add(paths));
        }
        self.add(paths, self.project.clips.len());
    }

    fn were_read(&mut self, purpose: Purpose, all: Vec<(PathBuf, Result<Media, String>)>) {
        self.reading = self.reading.saturating_sub(1);
        let mut found = Vec::new();
        let mut problems = Vec::new();
        for (path, result) in all {
            match result {
                Ok(media) => {
                    self.library.insert(path.clone(), media);
                    found.push(path);
                }
                Err(e) => {
                    self.library.remove(&path);
                    problems.push(tr!(
                        "Couldn’t add “{name}”. {error}",
                        name = name_of(&path),
                        error = e
                    ));
                }
            }
        }
        let count = problems.len();
        let problem = match problems.into_iter().next() {
            Some(first) if count > 1 => format!(
                "{first} {}",
                trn!(
                    "{count} other file also failed.",
                    "{count} other files also failed.",
                    count - 1
                )
            ),
            other => other.unwrap_or_default(),
        };
        match purpose {
            // Those that aren't there any more are shown on the timeline.
            Purpose::Load(draft) => {
                self.start(*draft);
                // Its own file has all of it already.
                self.changed = None;
                if let Err(e) = self.keep() {
                    tracing::warn!("can't keep the project: {e}");
                }
            }
            Purpose::Add(at) => self.insert(&found, at),
            Purpose::Sound => {
                if let Some(path) = found.first() {
                    self.set_sound(path.clone());
                }
            }
            Purpose::Instead(old) => {
                if let Some(new) = found.first().cloned() {
                    self.change("", |project, library| {
                        project.replace(&old, &new);
                        project.repair(library);
                    });
                    self.listen();
                }
            }
        }
        if !problem.is_empty() {
            self.problem = problem;
        }
        self.draw();
    }

    /// Put files on the timeline. Sound without a picture is for all of it, unless there is nothing else.
    fn insert(&mut self, paths: &[PathBuf], at: usize) {
        let has_picture = |p: &PathBuf| self.library.get(p).is_some_and(|m| m.video.is_some());
        let is_video = self.project.has_picture(&self.library) || paths.iter().any(has_picture);
        let (clips, sounds): (Vec<_>, Vec<_>) =
            paths.iter().partition(|p| !is_video || has_picture(p));
        if !clips.is_empty() {
            let was_empty = self.project.clips.is_empty();
            let mut first = None;
            self.change("", |project, library| {
                for (i, path) in clips.iter().enumerate() {
                    if let Some(media) = library.get(*path) {
                        let id = project.insert(at + i, path, media.length);
                        first.get_or_insert(id);
                    }
                }
            });
            self.chosen = first;
            if !was_empty {
                // Whoever adds something wants to see it.
                let start = first.and_then(|id| self.project.start(id));
                self.reveal(start.unwrap_or_default());
            }
        }
        if let Some(path) = sounds.first() {
            self.set_sound((*path).clone());
        }
        self.listen();
    }

    fn set_sound(&mut self, path: PathBuf) {
        let has_sound = self
            .library
            .get(&path)
            .is_some_and(|m| !m.audios.is_empty());
        if !has_sound {
            self.problem = format!("“{}” has no audio.", name_of(&path));
            return self.draw();
        }
        self.change("", |project, _| {
            let volume = project.sound.as_ref().map_or(100, |s| s.volume);
            project.sound = Some(Sound { path, volume });
        });
        self.listen();
    }

    /// Find out how loud everything is that isn't known yet.
    fn listen(&mut self) {
        let clips = self.project.clips.iter().map(|c| (c.path.clone(), c.track));
        let sound = self.project.sound.iter().map(|s| (s.path.clone(), 0));
        let wanted: Vec<_> = clips.chain(sound).collect();
        for (path, track) in wanted {
            let has_it = self
                .library
                .get(&path)
                .is_some_and(|m| m.audios.len() > track);
            if has_it && self.heard.insert((path.clone(), track)) {
                let _ = self.listeners.send((path, track));
            }
        }
    }

    fn ask(&mut self, what: Asking) {
        const VIDEOS: &str = "*.mp4 *.mov *.m4v *.mkv *.webm *.avi *.mpg *.mpeg *.ts *.mts *.m2ts *.ogv \
                              *.wmv *.flv *.3gp";
        const SOUNDS: &str = "*.mp3 *.m4a *.flac *.ogg *.oga *.opus *.wav *.aac *.wma *.aiff";
        let stem = |path: &Path| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let first = self.project.clips.first().map(|c| c.path.clone());
        let title = self.file.as_deref().or(first.as_deref()).map(stem);
        let title = title.unwrap_or_else(|| tr!("Video").to_owned());
        let folder = self
            .file
            .as_deref()
            .or(first.as_deref())
            .and_then(Path::parent);
        let mut props = match &what {
            Asking::Add => vec![
                val("mode", "open"),
                flag("multiple"),
                val("title", tr!("Add Videos or Audio")),
                val(
                    "filters",
                    format!(
                        "{}:{VIDEOS} {SOUNDS};{}:*",
                        tr!("Videos and audio"),
                        tr!("All files")
                    ),
                ),
            ],
            Asking::Open => vec![
                val("mode", "open"),
                val("title", tr!("Open Project")),
                val("filters", format!("{}:*.{ENDING}", tr!("Projects"))),
            ],
            Asking::Save => vec![
                val("mode", "save"),
                val("title", tr!("Save Project")),
                val("name", format!("{title}.{ENDING}")),
                val("filters", format!("{}:*.{ENDING}", tr!("Projects"))),
            ],
            Asking::Sound => vec![
                val("mode", "open"),
                val("title", tr!("Add Audio")),
                val(
                    "filters",
                    format!(
                        "{}:{SOUNDS};{}:{VIDEOS};{}:*",
                        tr!("Audio"),
                        tr!("Videos"),
                        tr!("All files")
                    ),
                ),
            ],
            Asking::Export => {
                let ending = export::ending(&self.project, &self.library, &self.options);
                vec![
                    val("mode", "save"),
                    val("title", tr!("Export")),
                    val(
                        "name",
                        format!("{}.{ending}", tr!("{name} (edited)", name = title)),
                    ),
                    val("filters", format!("{}:*.{ending}", ending.to_uppercase())),
                ]
            }
            Asking::Instead(path) => vec![
                val("mode", "open"),
                val("title", tr!("Locate “{name}”", name = name_of(path))),
                val("filters", format!("{}:*", tr!("All files"))),
            ],
        };
        let is_save = matches!(what, Asking::Save | Asking::Export);
        if let Some(folder) = folder.filter(|_| is_save) {
            props.push(val("folder", folder.to_string_lossy()));
        }
        props.extend(self.is_open.then(|| val("parent", "w")));
        self.asking = Some(what);
        self.page(|page| page.put("file-dialog", "ask", &props));
    }

    /// Files were chosen, or none.
    fn answered(&mut self, paths: Vec<PathBuf>) {
        let what = self.asking.take();
        self.page(|page| page.remove("file-dialog", "ask"));
        let (Some(what), Some(path)) = (what, paths.first().cloned()) else {
            // What was about to come after saving doesn't.
            self.then = None;
            return;
        };
        match what {
            Asking::Add => {
                let after = self.chosen.and_then(|id| self.project.index(id));
                let at = after.map_or(self.project.clips.len(), |i| i + 1);
                self.add(paths, at);
            }
            Asking::Open => self.then_open(path),
            Asking::Save => {
                let new = store::with_ending(&path, ENDING, &[ENDING]);
                let old = (self.file.replace(new), self.has_failed);
                self.problem.clear();
                self.save();
                match self.problem.is_empty() {
                    true => self.go_on(),
                    false => {
                        (self.file, self.has_failed) = old;
                        self.then = None;
                    }
                }
                self.draw();
            }
            Asking::Sound => self.read(vec![path], Purpose::Sound),
            Asking::Export => self.export(&path),
            Asking::Instead(old) => self.read(vec![path], Purpose::Instead(old)),
        }
    }

    fn then_open(&mut self, path: PathBuf) {
        self.then = Some(Then::Open(path));
        self.go_on();
    }

    // -- Export --------------------------------------------------------------------------------

    fn open_sheet(&mut self, sheet: Sheet) {
        self.close_sheet("");
        self.pause();
        if sheet == Sheet::Export {
            self.fit_options();
            self.look_for_keys();
        }
        self.sheet = Some(sheet);
        self.page(match sheet {
            Sheet::Export => draw::sheet,
            Sheet::Unsaved => draw::unsaved,
        });
        self.draw();
        if sheet == Sheet::Export {
            self.page(|page| page.focus("sheet-body", ""));
        }
    }

    fn close_sheet(&mut self, seat: &str) {
        let (kind, id) = match self.sheet.take() {
            Some(Sheet::Export) => ("app-window", "sheet"),
            Some(Sheet::Unsaved) => ("alert", "unsaved"),
            None => return,
        };
        self.parts.forget_sheet();
        self.page(|page| {
            page.remove(kind, id);
            page.focus("body", seat);
        });
    }

    /// Have only what is possible.
    fn fit_options(&mut self) {
        let has_picture = self.project.clips.is_empty() || self.project.has_picture(&self.library);
        if !has_picture && self.options.preset != Preset::Sound {
            self.options = Options::of(Preset::Sound, self.options.uses_hardware);
        }
        if let Some(Ok(abilities)) = &self.abilities {
            self.options.repair(abilities);
        }
        if self.options.sound == SoundKind::Same
            && export::same_sound(&self.project, &self.library).is_err()
        {
            self.options.sound = SoundKind::Aac;
        }
    }

    /// Where the files can be cut without encoding takes a while to find out.
    fn look_for_keys(&mut self) {
        let Some(clip) = self.project.clips.first() else {
            return;
        };
        let Some(media) = self.media(clip).filter(|m| m.video.is_some()).cloned() else {
            return;
        };
        if self.keys.insert(media.path.clone()) {
            let sender = self.sender.clone();
            std::thread::spawn(move || {
                let keys = tools::keys(&media);
                let _ = sender.send(Input::Keys(media.path, keys));
            });
        }
    }

    /// Why nothing can be exported, if so
    fn obstacle(&self) -> Option<String> {
        match &self.abilities {
            Some(Err(e)) if e == tools::MISSING => return Some(tr_now!(tools::MISSING).to_owned()),
            Some(Err(e)) => return Some(e.clone()),
            None => return Some(tr!("Checking ffmpeg…").to_owned()),
            Some(Ok(_)) => {}
        }
        match self.options.preset {
            Preset::Copy => export::copied(&self.project, &self.library).err(),
            Preset::Sound if !self.project.has_sound(&self.library) => {
                Some(tr!("This project has no audio.").to_owned())
            }
            _ => None,
        }
    }

    fn export(&mut self, to: &Path) {
        let Some(Ok(abilities)) = &self.abilities else {
            return;
        };
        let ending = export::ending(&self.project, &self.library, &self.options);
        let known = [
            "mp4", "mov", "mkv", "webm", "gif", "m4a", "mp3", "opus", "flac", "wav",
        ];
        let to = store::with_ending(to, ending, &known);
        let job = Job {
            project: self.project.clone(),
            library: self.library.clone(),
            options: self.options.clone(),
            abilities: abilities.clone(),
            to: to.clone(),
        };
        if let Err(e) = job.check() {
            self.problem = e;
            return self.draw();
        }
        self.problem.clear();
        self.finished = None;
        let control = Arc::new(Control::default());
        self.running = Some(Running {
            control: control.clone(),
            to,
            since: self.now,
            has_task: false,
            is_paused: false,
            share: 0.0,
        });
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let mut told = -1.0;
            let result = job.run(&control, &mut |share| {
                if (share - told).abs() >= 0.001 {
                    told = share;
                    let _ = sender.send(Input::Progress(share));
                }
            });
            let _ = sender.send(Input::Exported(result));
        });
        self.draw();
    }

    fn exported(&mut self, result: Result<(), Failure>) {
        let Some(running) = self.running.take() else {
            return;
        };
        if running.has_task {
            self.page(|page| page.remove("task", "export"));
        }
        let name = name_of(&running.to);
        let took = self.now.saturating_duration_since(running.since);
        let is_long = took >= AWAY;
        match result {
            Ok(()) => {
                let bytes = std::fs::metadata(&running.to).map_or(0, |m| m.len());
                self.exported = Some(running.to.clone());
                self.finished = Some(Finished {
                    path: running.to,
                    bytes,
                });
                if is_long {
                    self.notify(&tr!("Exported “{name}”", name), "");
                }
            }
            Err(Failure::Cancelled) => {}
            Err(Failure::Error(e)) => {
                self.problem = tr!("Couldn’t export “{name}”. {error}", name, error = e);
                if is_long || !self.is_open {
                    let problem = self.problem.clone();
                    self.notify(tr!("Export failed"), &problem);
                }
            }
        }
        self.draw();
    }

    fn notify(&self, summary: &str, body: &str) {
        let props = [
            val("app", tr!("Video Editor")),
            val("app-id", APP),
            val("summary", summary),
            val("body", body),
            flag("default"),
        ];
        self.page(|page| page.put("notification", "note", &props));
    }

    fn control(&mut self, what: &str) {
        let Some(running) = &mut self.running else {
            return;
        };
        match what {
            "cancel" => running.control.cancel(),
            _ => {
                running.is_paused = what == "pause";
                running.control.pause(running.is_paused);
                let state = if running.is_paused {
                    "paused"
                } else {
                    "running"
                };
                if running.has_task {
                    self.page(|page| page.patch("task", "export", &[val("state", state)]));
                }
            }
        }
        self.draw();
    }

    fn progress(&mut self, share: f64) {
        let Some(running) = &mut self.running else {
            return;
        };
        running.share = share;
        if running.has_task {
            let done = [val("progress", format!("{:.1}", share * 100.0))];
            self.page(|page| page.patch("task", "export", &done));
        }
        self.draw();
    }

    /// Show the file that was made in Files, or play it.
    fn launch(&mut self, app: &str) {
        let Some(finished) = self.finished.clone() else {
            return;
        };
        let seq = self.number();
        let path = [val("paths", finished.path.to_string_lossy())];
        self.out.batch(|em| em.request("launch", seq, app, &path));
    }

    fn share(&mut self, seat: &str) {
        let Some(path) = self.exported.clone() else {
            return;
        };
        if !path.exists() {
            self.exported = None;
            self.problem = tr!("“{name}” no longer exists.", name = name_of(&path));
            return;
        }
        let mut props = vec![val("parent", "w"), val("paths", path.to_string_lossy())];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.put("share", "share", &props));
    }

    // -- Playing --------------------------------------------------------------------------------

    fn play(&mut self, shuttle: i64) {
        let mut page = Page::new(());
        self.preview
            .play(shuttle, &self.project, &self.library, &mut page);
        page.send(&self.out);
        self.draw();
    }

    fn pause(&mut self) {
        let mut page = Page::new(());
        self.preview.pause(&self.project, &self.library, &mut page);
        page.send(&self.out);
        self.draw();
    }

    fn step(&mut self, by: i64) {
        let mut page = Page::new(());
        self.preview
            .step(by, &self.project, &self.library, &mut page);
        page.send(&self.out);
        self.reveal(self.preview.position);
    }

    /// The closest cut before or after where it is
    fn cut_next(&self, is_forward: bool) -> Time {
        let at = self.preview.position;
        let starts = self.project.starts().map(|(start, _)| start);
        let mut cuts = starts.chain([self.project.length()]);
        match is_forward {
            true => cuts.find(|c| *c > at).unwrap_or(at),
            false => cuts.take_while(|c| *c < at).last().unwrap_or_default(),
        }
    }

    /// Time goes by.
    fn tick(&mut self) {
        let mut page = Page::new(());
        let is_new = self
            .preview
            .tick(self.now, &self.project, &self.library, &mut page);
        let offset = self.timeline.offset;
        let length = self.project.length();
        self.timeline.reveal(self.preview.position, length);
        if is_new || offset != self.timeline.offset {
            page.send(&self.out);
            return self.draw();
        }
        if self.is_open {
            draw::moved(self, &mut page);
        }
        page.send(&self.out);
    }

    // -- Crop --------------------------------------------------------------------------------------

    fn begin_crop(&mut self) {
        let Some(id) = self.current() else {
            return;
        };
        let Some(clip) = self.project.get(id) else {
            return;
        };
        let Some(size) = self.media(clip).and_then(Media::size) else {
            return;
        };
        let frame = clip.turn.apply(clip.part(size), size);
        self.cropping = Some(Cropping {
            clip: id,
            frame,
            ratio: "free".to_owned(),
        });
        self.chosen = Some(id);
        self.pause();
        // It may be somewhere else.
        let start = self.project.start(id).unwrap_or_default();
        let end = start + self.project.get(id).map(Clip::length).unwrap_or_default();
        let position = self.preview.position;
        match position < start || position >= end {
            true => self.reveal(start),
            false => self.draw(),
        }
    }

    /// The size of the picture that is being cropped, as it is seen
    fn crop_size(&self) -> Option<(f64, f64)> {
        let clip = self.project.get(self.cropping.as_ref()?.clip)?;
        Some(clip.turn.size(self.media(clip)?.size()?))
    }

    /// Use the frame that is there now.
    fn end_crop(&mut self, is_for_all: bool) {
        let Some(cropping) = self.cropping.take() else {
            return;
        };
        let id = cropping.clip;
        self.change("", |project, library| {
            if let Some(clip) = project.get_mut(id)
                && let Some(size) = library.get(&clip.path).and_then(Media::size)
            {
                let part = clip.turn.undo(cropping.frame, size).rounded(size);
                clip.crop = project::is_part(part, size).then_some(part);
            }
            if is_for_all {
                project.crop_all(id, library);
            }
        });
    }

    fn set_ratio(&mut self, name: &str) {
        let size = self.crop_size();
        if let (Some(size), Some(cropping)) = (size, &mut self.cropping) {
            name.clone_into(&mut cropping.ratio);
            if let Some(ratio) = draw::ratio(name, size) {
                cropping.frame = geometry::with_ratio(cropping.frame, ratio, size);
            }
        }
        self.draw();
    }

    fn crop_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        let (Some(size), Some(cropping)) = (self.crop_size(), &mut self.cropping) else {
            return false;
        };
        let (Some(x), Some(y)) = (number(props, "x"), number(props, "y")) else {
            return false;
        };
        // How many pixels of the picture there are for one of the screen
        let scale = size.0 / draw::crop_place(size, self.space).w.max(1.0);
        let at = (x * scale, y * scale);
        match (kind, self.held) {
            ("pointerdown", _) if get(props, "button") == Some("0") => {
                let handle = draw::handle_at(cropping.frame, at, 14.0 * scale);
                let Some(handle) = handle else {
                    return true;
                };
                self.held = Some(Held::Frame(handle, at, cropping.frame));
            }
            ("pointermove", Some(Held::Frame(handle, from, frame))) => {
                let by = (at.0 - from.0, at.1 - from.1);
                let ratio = draw::ratio(&cropping.ratio, size);
                cropping.frame = geometry::drag(frame, handle, by, size, ratio);
                self.draw();
            }
            ("pointerup" | "pointercancel", Some(Held::Frame(..))) => self.held = None,
            _ => return false,
        }
        true
    }

    // -- The timeline --------------------------------------------------------------------------------

    fn timeline_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        let length = self.project.length();
        if kind == "resize" {
            self.timeline.width = number(props, "width").unwrap_or(0.0);
            self.timeline.scroll(0.0, length);
            self.draw();
            return true;
        }
        let x = number(props, "x").unwrap_or(0.0);
        let y = number(props, "y").unwrap_or(0.0);
        match kind {
            "pointerdown" if get(props, "button") == Some("0") => self.press(x, y),
            "pointermove" if self.held.is_some() => self.drag(x),
            "pointerup" => self.release(x),
            "pointercancel" => {
                self.held = None;
                self.timeline.hold(false, length);
                self.draw();
            }
            "scroll" if has(props, "mod-ctrl") || has(props, "mod-meta") => {
                let down = number(props, "delta-y").unwrap_or(0.0);
                let by = 2_f64.powf((down / 100.0).clamp(-2.0, 2.0));
                self.timeline.zoom(by, x, length);
                self.draw();
            }
            "scroll" => {
                let by = |name| number(props, name).unwrap_or(0.0);
                let (across, down) = (by("delta-x"), by("delta-y"));
                // A wheel goes up and down only.
                let by = if across.abs() > down.abs() {
                    across
                } else {
                    down
                };
                self.timeline.scroll(-by, length);
                self.draw();
            }
            "pinch" => {
                let by = number(props, "delta").unwrap_or(1.0).clamp(0.2, 5.0);
                self.timeline.zoom(by, x, length);
                self.draw();
            }
            _ => return false,
        }
        true
    }

    fn press(&mut self, x: f64, y: f64) {
        let length = self.project.length();
        if self.cropping.is_some() {
            self.end_crop(false);
        }
        match self.timeline.hit(&self.project, x, y) {
            Hit::Ruler => {
                self.held = Some(Held::Playhead);
                self.chosen = None;
                self.scrub(x);
            }
            Hit::Sound => {
                self.chosen = None;
                self.draw();
            }
            Hit::Clip(id) => {
                self.chosen = Some(id);
                self.held = Some(Held::Clip(id, x, None));
                self.draw();
            }
            Hit::End(id, end) => {
                self.pause();
                self.chosen = Some(id);
                let Some(clip) = self.project.get(id) else {
                    return;
                };
                let source = match end {
                    End::Start => clip.from,
                    End::End => clip.to,
                };
                self.held = Some(Held::End(id, end, x, source));
                self.history.settle();
                self.timeline.hold(true, length);
                self.draw();
            }
        }
    }

    fn scrub(&mut self, x: f64) {
        let to = self.timeline.time(x, self.project.length());
        let to = self.project.rate(&self.library).snap(to);
        self.go(to);
    }

    fn drag(&mut self, x: f64) {
        match self.held {
            Some(Held::Playhead) => self.scrub(x),
            Some(Held::Clip(id, from, moved)) => {
                if moved.is_some() || (x - from).abs() > SLOP {
                    self.held = Some(Held::Clip(id, from, Some(x)));
                    self.drop_at = Some(self.timeline.index(&self.project, x));
                    self.draw();
                }
            }
            Some(Held::End(id, end, from, source)) => {
                let Some(speed) = self.project.get(id).map(|c| c.speed) else {
                    return;
                };
                let scale = self.timeline.scale(self.project.length());
                let by = Time::from_seconds((x - from) / scale).of_original(speed);
                self.change("trim", |project, library| {
                    project.trim(id, end, source + by, library);
                });
                self.see_end(id, end);
            }
            Some(Held::Frame(..)) | None => {}
        }
    }

    /// Show the first or last picture of a clip.
    fn see_end(&mut self, id: u64, end: End) {
        let Some(start) = self.project.start(id) else {
            return;
        };
        let to = match end {
            End::Start => start,
            End::End => {
                let length = self.project.get(id).map(Clip::length).unwrap_or_default();
                let picture = self.project.rate(&self.library).length();
                (start + length - picture).max(start)
            }
        };
        self.go(to);
    }

    fn release(&mut self, x: f64) {
        let held = self.held.take();
        let to = self.drop_at.take();
        match held {
            Some(Held::Clip(id, _, Some(_))) => {
                let to = to.unwrap_or(0);
                self.change("", |project, _| project.move_to(id, to));
            }
            Some(Held::Clip(..)) => self.scrub(x),
            Some(Held::End(..)) => {
                self.history.settle();
                self.timeline.hold(false, self.project.length());
                self.draw();
            }
            _ => self.draw(),
        }
    }

    fn dropped(&mut self, seq: u64, props: &[Prop]) -> bool {
        let Some((drag, at)) = self.pasting.remove(&seq) else {
            return false;
        };
        let list = match (get(props, "text"), get(props, "path")) {
            (Some(text), _) => text.to_owned(),
            (_, Some(path)) => {
                let data = byo::memory::read(path, 1 << 20).unwrap_or_default();
                String::from_utf8_lossy(&data).into_owned()
            }
            _ => String::new(),
        };
        let paths = uri::to_paths(&list);
        let action = (!paths.is_empty()).then(|| val("action", "copy"));
        self.page(|page| page.message("dropped", &drag, action.as_slice()));
        match paths.iter().any(|p| store::is_project(p)) {
            true => self.open_files(paths, false),
            false => self.add(paths, at),
        }
        true
    }

    // -- What people do ----------------------------------------------------------------------------

    /// Something from the menu, a button or a key. Returns whether there is such a thing.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        // Whatever else someone does, the frame is where they wanted it.
        let is_about_crop = name.starts_with("crop") || matches!(name, "play" | "undo" | "redo");
        if self.cropping.is_some() && !is_about_crop {
            self.end_crop(false);
        }
        let current = self.current();
        match name {
            "new" => self.leave(Then::New),
            "open" => self.leave(Then::Choose),
            "add" | "add-first" => self.ask(Asking::Add),
            "save" if self.file.is_some() => self.save(),
            "save" | "save-as" => {
                self.then = None;
                self.ask(Asking::Save);
            }
            "export" | "export-sound" => {
                if name == "export-sound" {
                    self.options = Options::of(Preset::Sound, self.options.uses_hardware);
                } else if self.options.preset == Preset::Sound {
                    self.options = Options::of(Preset::Good, self.options.uses_hardware);
                }
                self.open_sheet(Sheet::Export);
            }
            "undo" | "redo" if self.cropping.is_some() => self.cropping = None,
            "undo" => self.undo(true),
            "redo" => self.undo(false),
            "split" => {
                let at = self.preview.position;
                let mut new = None;
                self.change("", |project, library| new = project.split(at, library));
                if new.is_some() {
                    self.chosen = new;
                }
            }
            "duplicate" => {
                let mut new = None;
                self.change("", |project, _| {
                    new = current.and_then(|id| project.duplicate(id));
                });
                self.chosen = new.or(self.chosen);
            }
            "delete" => self.delete(current),
            "begin-here" | "end-here" => self.trim_here(name == "begin-here"),
            "crop" | "crop-here" if self.cropping.is_none() => self.begin_crop(),
            "crop" | "crop-here" | "crop-done" => self.end_crop(false),
            "crop-all" => self.end_crop(true),
            "crop-cancel" => self.cropping = None,
            "crop-reset" => {
                if let (Some(size), Some(cropping)) = (self.crop_size(), &mut self.cropping) {
                    cropping.frame = Rect::whole(size);
                    "free".clone_into(&mut cropping.ratio);
                }
            }
            "right" | "left" | "mirror" | "flip" => {
                let Some(id) = current else {
                    return true;
                };
                self.change("", |project, _| {
                    if let Some(clip) = project.get_mut(id) {
                        clip.turn = match name {
                            "right" => clip.turn.right(),
                            "left" => clip.turn.left(),
                            "mirror" => clip.turn.mirrored(),
                            _ => clip.turn.flipped(),
                        };
                    }
                });
            }
            "mute" => {
                self.adjust("", |project, _| {
                    if let Some(clip) = current.and_then(|id| project.get_mut(id)) {
                        clip.is_mute = !clip.is_mute;
                    }
                });
            }
            "sound" => self.ask(Asking::Sound),
            "no-sound" => self.change("", |project, _| project.sound = None),
            "own-sound" => self.adjust("", |project, _| {
                project.has_own_sound = !project.has_own_sound;
            }),
            "find" => {
                let missing = |c: &&Clip| !self.library.contains_key(&c.path);
                let clip = self.chosen().filter(missing);
                let clip = clip.or_else(|| self.project.clips.iter().find(missing));
                if let Some(path) = clip.map(|c| c.path.clone()) {
                    self.ask(Asking::Instead(path));
                }
            }
            "play" => match self.preview.is_playing {
                true => self.pause(),
                false => self.play(1),
            },
            "faster" => {
                let speed = self.preview.shuttle.max(0);
                self.play((speed * 2).clamp(1, 4));
            }
            "backwards" => {
                let speed = self.preview.shuttle.min(0);
                self.play((speed * 2).clamp(-8, -1));
            }
            "pause" => self.pause(),
            "frame" => self.step(1),
            "frame-back" => self.step(-1),
            "second" => self.reveal(self.preview.position + Time(time::SECOND)),
            "second-back" => self.reveal(self.preview.position - Time(time::SECOND)),
            "next" => self.reveal(self.cut_next(true)),
            "previous" => self.reveal(self.cut_next(false)),
            "start" => self.reveal(Time::ZERO),
            "end" => self.reveal(self.project.length()),
            "larger" | "smaller" => {
                let length = self.project.length();
                let head = self.timeline.x(self.preview.position, length) - self.timeline.offset;
                let by = if name == "larger" { 1.5 } else { 1.0 / 1.5 };
                let width = self.timeline.width;
                self.timeline
                    .zoom(by, head.clamp(0.0, width.max(0.0)), length);
            }
            "all" => self.timeline.show_all(),
            "details" => {
                self.has_details = !self.has_details;
                let value = [val("value", self.has_details.to_string())];
                self.page(|page| page.message("set", "set-details", &value));
            }
            "toolbar" => {
                let seat = (!seat.is_empty()).then(|| val("seat", seat));
                self.page(|page| page.message("customize", "bar-top", seat.as_slice()));
            }
            "cancel" | "hold" | "go-on" => self.control(match name {
                "hold" => "pause",
                "go-on" => "resume",
                _ => "cancel",
            }),
            "show" => self.launch("apps:byo-explorer"),
            "watch" => self.launch("apps:byo-player"),
            "share" | "share-it" => self.share(seat),
            "hide-problem" => self.problem.clear(),
            "hide-finished" => self.finished = None,
            "get-component" | "stop-component" | "component-info" | "show-components" => {
                self.installer.act(name, &self.out);
            }
            "look-again" | "again" => {
                self.installer.look_again();
                self.abilities = None;
                self.look_for_tools();
            }
            "close" => self.close(),
            _ => return false,
        }
        self.draw();
        true
    }

    fn delete(&mut self, id: Option<u64>) {
        let Some(id) = id else {
            return;
        };
        let start = self.project.start(id).unwrap_or_default();
        let at = self.project.index(id);
        self.change("", |project, _| project.remove(id));
        // What is there now is selected, so that several can be deleted one after the other.
        let next = at.and_then(|at| self.project.clips.get(at));
        self.chosen = next.map(|c| c.id);
        self.reveal(start);
    }

    /// Have the clip that is seen begin or end there.
    fn trim_here(&mut self, is_start: bool) {
        let Some((start, clip, source)) = self.project.at(self.preview.position) else {
            return;
        };
        let (id, end) = (clip.id, if is_start { End::Start } else { End::End });
        self.change("", |project, library| {
            project.trim(id, end, source, library)
        });
        self.chosen = Some(id);
        if is_start {
            self.reveal(start);
        }
    }

    fn close(&mut self) {
        self.pause();
        self.save();
        self.close_sheet("");
        self.is_closing = true;
        if self.is_open {
            self.is_open = false;
            self.held = None;
            self.parts = draw::Drawn::default();
            let position = self.preview.position;
            self.preview.clear();
            self.preview.position = position;
            self.page(|page| {
                page.remove("menu", "bar");
                page.remove("app-window", "w");
            });
        }
    }

    fn is_over(&self) -> bool {
        self.is_closing && self.running.is_none() && !self.installer.is_running()
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        if ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        let is_far = has(props, "mod-shift");
        let name = match get(props, "key").unwrap_or_default() {
            "Backspace" => "delete",
            "ArrowRight" if is_far => "second",
            "ArrowLeft" if is_far => "second-back",
            "Enter" if self.cropping.is_some() => "crop-done",
            "Escape" if self.cropping.is_some() => "crop-cancel",
            "Escape" if self.chosen.is_some() => {
                self.chosen = None;
                self.draw();
                return true;
            }
            _ => return false,
        };
        self.act(name, seat)
    }

    // -- Controls ----------------------------------------------------------------------------------

    /// Something about the clip that is selected
    fn set_clip(&mut self, name: &str, value: &str, is_checked: bool) -> bool {
        let Some(id) = self.current() else {
            return false;
        };
        let amount: f64 = value.parse().unwrap_or(0.0);
        let percent = amount.round() as i64;
        let what = format!("{name}-{id}");
        let change = |project: &mut Project| match name {
            "speed" => project.set_speed(id, percent),
            "fade-in" => project.set_fade(id, End::Start, Time::from_seconds(amount)),
            "fade-out" => project.set_fade(id, End::End, Time::from_seconds(amount)),
            _ => {
                let Some(clip) = project.get_mut(id) else {
                    return;
                };
                match name {
                    "volume" => clip.volume = percent.clamp(0, project::LOUDEST),
                    "mute" => clip.is_mute = !is_checked,
                    "track" => clip.track = usize::try_from(percent).unwrap_or(0),
                    _ => {}
                }
            }
        };
        if matches!(name, "speed" | "track") {
            self.change(&what, |project, _| change(project));
            self.listen();
        } else {
            self.adjust(&what, |project, _| change(project));
        }
        true
    }

    /// Something in the sheet for the export
    fn set_option(&mut self, name: &str, value: &str, is_checked: bool) -> bool {
        let options = &mut self.options;
        let whole: i64 = value.parse::<f64>().map_or(0, |n| n.round() as i64);
        match name {
            "preset" => {
                let Some(preset) = Preset::from_name(value) else {
                    return false;
                };
                let hardware = options.uses_hardware;
                *options = Options::of(preset, hardware);
                self.page(|page| page.message("set", "set-preset", &[val("value", value)]));
                self.look_for_keys();
            }
            "container" => {
                options.container = Container::from_name(value).unwrap_or(options.container);
                if !options.container.can_have(options.codec) {
                    options.codec = match options.container {
                        Container::Webm => Codec::Vp9,
                        _ => Codec::H264,
                    };
                }
            }
            "codec" => {
                options.codec = Codec::from_name(value).unwrap_or(options.codec);
                if !options.container.can_have(options.codec) {
                    options.container = match options.codec {
                        Codec::Vp9 => Container::Webm,
                        _ => Container::Mp4,
                    };
                }
            }
            "quality" => options.quality = whole.clamp(0, 100),
            "mode" => {
                let megabytes = export::estimate(&self.project, &self.library, options) / 1e6;
                options.megabytes = (value == "size").then_some((megabytes.round() as i64).max(1));
            }
            "size" => options.megabytes = Some(whole.clamp(1, 1_000_000)),
            "side" => options.side = u32::try_from(whole).ok().filter(|s| *s > 0),
            "rate" => options.rate = (whole > 0).then(|| Rate::new(whole, 1)),
            "sound" => options.sound = SoundKind::from_name(value).unwrap_or(options.sound),
            "bits" => options.sound_bits = whole.clamp(32, 512),
            "hardware" => {
                options.uses_hardware = is_checked;
                let value = [val("value", is_checked.to_string())];
                self.page(|page| page.message("set", "set-hardware", &value));
            }
            _ => return false,
        }
        self.fit_options();
        self.draw();
        true
    }

    fn setting(&mut self, key: &str, value: &str) {
        match key {
            "preset" => {
                if let Some(preset) = Preset::from_name(value).filter(|_| self.sheet.is_none()) {
                    self.options = Options::of(preset, self.options.uses_hardware);
                }
            }
            "hardware" => self.options.uses_hardware = value != "false",
            _ => self.has_details = value != "false",
        }
        self.draw();
    }

    fn sheet_button(&mut self, name: &str, seat: &str) -> bool {
        match (self.sheet, name) {
            (Some(Sheet::Export), "more") => {
                self.is_detailed = !self.is_detailed;
                self.draw();
            }
            (Some(Sheet::Export), "go") if self.obstacle().is_none() => {
                self.close_sheet(seat);
                self.ask(Asking::Export);
            }
            (Some(Sheet::Unsaved), "go") => {
                self.close_sheet(seat);
                self.ask(Asking::Save);
            }
            (Some(Sheet::Unsaved), "leave") => {
                self.close_sheet(seat);
                self.go_on();
            }
            (Some(_), "no" | "cancel") => {
                self.close_sheet(seat);
                self.then = None;
            }
            _ => return false,
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let is_checked = get(props, "checked").map_or(has(props, "checked"), |c| c == "true");
        if self.installer.event(kind, id, &self.out) {
            self.draw();
            return true;
        }
        match (id, kind) {
            // Whether this still runs
            (_, "ping") => {}
            ("main", "activate") => self.open(),
            ("main", "open") => {
                self.open();
                let paths = get(props, "paths").unwrap_or_default().lines();
                self.open_files(paths.map(PathBuf::from).collect(), false);
            }
            ("main", "quit") | ("w", "close") => self.close(),
            ("w", "configure") => {
                let is_new = byo_kit::device::configured("w", props);
                self.page(|page| page.resize("w", props));
                if is_new {
                    self.draw();
                }
            }
            ("w", "activate") => self.page(|page| page.focus("body", seat)),
            ("sheet", "close") => return self.sheet_button("no", seat),
            ("sheet", "configure") => self.page(|page| page.resize(id, props)),
            ("unsaved", "press") => return self.sheet_button(Answer::of(props).button, seat),
            ("sheet-body", "keydown") => {
                return match get(props, "key") {
                    Some("Escape") => self.sheet_button("no", seat),
                    Some("Enter") => self.sheet_button("go", seat),
                    _ => false,
                };
            }
            ("body", "keydown") => return self.key(props, seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("stage", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                self.space = (side("width"), side("height"));
                self.draw();
            }
            ("crop", _) => return self.crop_event(kind, props),
            ("body" | "timeline", "dragover") => {
                if !has_files(props) {
                    return false;
                }
                let at = self.place_of(id, props);
                if self.drop_at != Some(at) {
                    self.drop_at = Some(at);
                    self.draw();
                }
            }
            ("body" | "timeline", "dragleave") => {
                self.drop_at = None;
                self.draw();
            }
            ("body" | "timeline", "drop") => {
                self.drop_at = None;
                let at = self.place_of(id, props);
                let seq = self.number();
                let drag = get(props, "drag").unwrap_or_default().to_owned();
                self.out
                    .batch(|em| em.request("paste", seq, &drag, &[val("type", LIST)]));
                self.pasting.insert(seq, (drag, at));
                self.draw();
            }
            ("timeline", _) => return self.timeline_event(kind, props),
            ("ask", "select" | "close") => {
                let paths = get(props, "paths").unwrap_or_default().lines();
                self.answered(paths.map(PathBuf::from).collect());
            }
            ("ratio", "change") => self.set_ratio(value),
            ("own-sound", "change") => {
                self.adjust("", |project, _| project.has_own_sound = is_checked);
            }
            ("added-volume", "input" | "change") => {
                let volume = value.parse::<f64>().unwrap_or(100.0).round() as i64;
                self.adjust("added-volume", |project, _| {
                    if let Some(sound) = &mut project.sound {
                        sound.volume = volume.clamp(0, project::LOUDEST);
                    }
                });
                self.settle(kind);
            }
            ("export", "cancel" | "pause" | "resume") => self.control(kind),
            ("export", "activate") => self.open(),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("note", "activate") => {
                self.page(|page| page.remove("notification", "note"));
                self.open();
            }
            ("note", "close") => self.page(|page| page.remove("notification", "note")),
            (
                "speed" | "volume" | "mute" | "track" | "fade-in" | "fade-out",
                "input" | "change",
            ) => {
                let is_done = self.set_clip(id, value, is_checked);
                self.settle(kind);
                return is_done;
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("sheet", name)), "press") => return self.sheet_button(name, seat),
                (Some(("x", name)), "input" | "change") => {
                    return self.set_option(name, value, is_checked);
                }
                (Some(("set", key)), "change") => self.setting(key, value),
                (Some(("media", number)), "state" | "position") => {
                    let Ok(number) = number.parse() else {
                        return false;
                    };
                    let mut page = Page::new(());
                    let project = &self.project;
                    let is_new = self.preview.heard(number, props, project, &mut page);
                    page.send(&self.out);
                    if is_new {
                        self.draw();
                    }
                }
                _ => return false,
            },
        }
        true
    }

    /// After a slider was let go, the next change is one of its own.
    fn settle(&mut self, kind: &str) {
        if kind == "change" {
            self.history.settle();
        }
    }

    /// Before which clip something goes that is dropped there
    fn place_of(&self, id: &str, props: &[Prop]) -> usize {
        let x = number(props, "x").filter(|_| id == "timeline");
        let end = self.project.clips.len();
        x.map_or(end, |x| self.timeline.index(&self.project, x))
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                let is_handled = self.event(kind, &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                if kind == "dragover" && is_handled {
                    answer.push(val("action", "copy"));
                }
                if kind == "pointerdown" && self.held.is_some() {
                    answer.push(val("capture", "true"));
                }
                self.out.batch(|em| em.ack(kind, seq, &answer));
            }
            Command::Response { seq, props, .. } => {
                if !self.dropped(seq, &props)
                    && let Some(error) = get(&props, "error")
                {
                    self.problem = tr!("Couldn’t open another app: {error}", error);
                    self.draw();
                }
            }
            _ => {}
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    self.draw();
                }
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::Gone => {}
            Input::Abilities(found) => {
                self.abilities = Some(found);
                self.fit_options();
                self.draw();
            }
            Input::Component(news) => {
                match self.installer.hear(news, &self.out) {
                    component::Heard::Nothing => return,
                    component::Heard::Changed => {}
                    component::Heard::Installed => self.look_for_tools(),
                }
                self.draw();
            }
            Input::Read(purpose, all) => self.were_read(purpose, all),
            Input::Keys(path, keys) => {
                match keys {
                    Ok(keys) => {
                        if let Some(media) = self.library.get_mut(&path) {
                            media.keys = keys;
                        }
                    }
                    Err(e) => tracing::warn!("{}: {e}", path.display()),
                }
                self.draw();
            }
            Input::Picture(wanted, picture) => {
                self.pictures.add(wanted, picture, &self.out);
                self.draw();
            }
            Input::Peaks(path, track, peaks) => {
                self.peaks.insert((path, track), peaks);
                self.draw();
            }
            Input::Progress(share) => self.progress(share),
            Input::Exported(result) => self.exported(result),
        }
    }

    /// Do what is due. Returns how long to wait until the next time.
    fn wait(&mut self) -> Duration {
        let mut wait = Duration::from_secs(3600);
        if self.preview.is_playing {
            wait = TICK;
        }
        if let Some(since) = self.changed {
            let rest = SOON.saturating_sub(self.now.saturating_duration_since(since));
            // Not while something is dragged, as that is a change after the other.
            match rest.is_zero() && self.held.is_none() {
                true => self.save(),
                false => wait = wait.min(rest.max(TICK)),
            }
        }
        if let Some(running) = self.running.as_mut().filter(|r| !r.has_task) {
            let rest = LONG.saturating_sub(self.now.saturating_duration_since(running.since));
            if !rest.is_zero() {
                return wait.min(rest);
            }
            running.has_task = true;
            let props = [
                val(
                    "title",
                    tr!("Exporting “{name}”", name = name_of(&running.to)),
                ),
                val("app-id", APP),
                val("can", "pause cancel"),
                val("progress", format!("{:.1}", running.share * 100.0)),
                flag("default"),
            ];
            self.page(|page| page.put("task", "export", &props));
        }
        wait
    }

    fn run(&mut self, inputs: &Receiver<Input>) {
        while !self.is_over() {
            let wait = self.wait();
            let input = match inputs.recv_timeout(wait) {
                Ok(Input::Gone) | Err(RecvTimeoutError::Disconnected) => {
                    // Nobody would see the rest of it.
                    if let Some(running) = &self.running {
                        running.control.cancel();
                    }
                    self.save();
                    self.wait_for_export(inputs);
                    return;
                }
                Ok(input) => Some(input),
                Err(RecvTimeoutError::Timeout) => None,
            };
            self.now = Instant::now();
            if let Some(input) = input {
                self.input(input);
            }
            if self.preview.is_playing {
                self.tick();
            }
        }
    }

    /// The last project has to be there before anything is done with it.
    fn wait_for_files(&mut self, inputs: &Receiver<Input>) {
        while self.reading > 0 {
            let Ok(input) = inputs.recv() else {
                return;
            };
            if matches!(input, Input::Gone) {
                std::process::exit(0);
            }
            self.now = Instant::now();
            self.input(input);
        }
    }

    /// The thread still has to clean up.
    fn wait_for_export(&self, inputs: &Receiver<Input>) {
        while self.running.is_some() {
            match inputs.recv_timeout(Duration::from_secs(5)) {
                Ok(Input::Exported(_)) | Err(_) => return,
                Ok(_) => {}
            }
        }
    }
}

/// Whether files are dragged that can be copied
fn has_files(props: &[Prop]) -> bool {
    let has = |name: &str, one: &str| {
        let all = get(props, name).unwrap_or_default();
        all.split(',').any(|t| mime::is_same(t.trim(), one))
    };
    let can_copy = get(props, "actions").is_none_or(|a| a.split(',').any(|a| a.trim() == "copy"));
    has("types", LIST) && can_copy
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = channel();
    let commands = sender.clone();
    let news = sender.clone();
    let mut app = App::new(SharedOut::new(io::stdout()), sender, store::folder());
    app.installer
        .tell(move |said| drop(news.send(Input::Component(said))));
    std::thread::spawn(move || {
        byo_kit::input::read(|all| drop(commands.send(Input::Commands(all))));
        let _ = commands.send(Input::Gone);
    });
    let files = std::env::args_os().skip(1).map(PathBuf::from);
    let files: Vec<_> = files
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .collect();
    app.begin();
    app.open();
    let draft = store::kept(&app.folder);
    let is_unsaved = draft.file.is_none() && !draft.project.is_empty();
    // What isn't saved elsewhere is shown even then, so that one can decide about it.
    if files.is_empty() || is_unsaved {
        app.load(draft);
        app.wait_for_files(&inputs);
    }
    app.open_files(files, true);
    app.run(&inputs);
}

#[cfg(test)]
mod tests;
