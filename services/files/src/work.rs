//! What several views, or other programs, have a part in: changing files, the clipboard, drags,
//! and apps that can open something.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo_kit::files::{Identity, reserved};
use byo_kit::out::{clean, flag, val};
use byo_kit::props::{get, has};
use byo_kit::uri;
use byo_kit::{tr, trn};

use crate::devices::{self, Standing, Takes, Waiting, device_in};
use crate::dialog::End;
use crate::folder::{Bookmarks, Entry};
use crate::ops::{self, Control, Done, Job, Progress};
use crate::page::{Files as _, Page};
use crate::panel::{Measured, measure};
use crate::place;
use crate::sources::{Asker, Reply, Who};
use crate::transfer;
use crate::view::{Act, Status, join_paths};
use crate::{Files, Input, Object};

/// Lists of files, for everyone
const LIST: &str = "text/uri-list";

/// The same, and whether they were cut
const CUT_OR_COPIED: &str = "x-special/gnome-copied-files";

/// What can be pasted: files, or else something that becomes one.
const WANTED: &str =
    "x-special/gnome-copied-files,text/uri-list,image/png,image/*,video/*,audio/*,text/plain";

/// Instead of an action: files are only put somewhere else on the desktop.
const ARRANGE: &str = "arrange";

/// So much goes through the pipe. More is given as a file.
const MAX_TEXT: usize = 64 * 1024;

/// Which way something changes files
#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    New,
    Undo,
    Redo,
}

pub struct Running {
    /// The object that it was done in
    object: String,
    control: Arc<Control>,
    way: Way,
    /// What is undone or redone, as it can still be done if that fails
    step: Option<Job>,
    started: Instant,
    /// What to call it, for people who look at something else
    title: (String, String),
    /// There is a `task` for it.
    is_shown: bool,
    /// Sources can only be stopped.
    can_pause: bool,
    then: Then,
}

/// What happens once something is done
#[derive(Debug, Default)]
enum Then {
    #[default]
    Nothing,
    /// A seat gives what was made a name.
    Name(String),
    /// The app opens the copies, of which the first belongs to that place.
    Open(PathBuf),
    /// They are the answer to a request for some type.
    Give(u64, String),
}

/// How long something takes before everyone is told about it
const SOON: Duration = Duration::from_millis(700);

/// Nobody still looks after that, so they are told that it is done.
const LONG: Duration = Duration::from_secs(8);

struct Clip {
    id: String,
    /// The files, if they are ours, and whether they were cut
    own: Option<(Vec<PathBuf>, bool)>,
    name: Option<String>,
    /// Or a text of ours
    text: Option<String>,
}

/// Something that was asked for with `?paste`
struct Pasting {
    object: String,
    folder: PathBuf,
    name: Option<String>,
    drag: Option<String>,
    /// The originals go.
    moves: bool,
}

impl Clip {
    fn is_own(&self) -> bool {
        self.own.is_some() || self.text.is_some()
    }
}

pub struct Work {
    sender: Sender<Input>,
    next: u64,
    pub running: HashMap<u64, Running>,
    pub undo: Vec<Job>,
    pub redo: Vec<Job>,
    /// What else someone wants to undo or redo, and where, once the one before is done
    steps: VecDeque<(String, Way)>,
    /// By seat
    clips: HashMap<String, Clip>,
    pub drags: HashMap<String, Vec<PathBuf>>,
    /// Where each `drag` was last, and what would be done there
    over: HashMap<String, (PathBuf, String)>,
    pasting: HashMap<u64, Pasting>,
    requests: u64,
    /// Names and icons
    apps: HashMap<String, (String, String)>,
    opener: Option<String>,
    /// The object with the menu, the file that it is for, and the apps in it
    menu: Option<(String, PathBuf, Vec<String>)>,
    /// What others may still have to open
    open: VecDeque<std::fs::File>,
}

impl Work {
    pub fn new(sender: Sender<Input>) -> Self {
        Self {
            sender,
            next: 0,
            running: HashMap::new(),
            steps: VecDeque::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            clips: HashMap::new(),
            drags: HashMap::new(),
            over: HashMap::new(),
            pasting: HashMap::new(),
            requests: 0,
            apps: HashMap::new(),
            opener: None,
            menu: None,
            open: Default::default(),
        }
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// What others have made
    pub fn observe(&mut self, kind: &str, id: &str, props: &[Prop]) -> Option<String> {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        match kind {
            "opener" => self.opener = Some(id.to_owned()),
            "application" => {
                self.apps
                    .insert(id.to_owned(), (text("name"), text("icon")));
            }
            "clipboard" if !has(props, "primary") => {
                let is_own = |c: &Clip| id.rsplit(':').next() == Some(&c.id) && c.is_own();
                if self.clips.values().any(is_own) && id.starts_with("files:") {
                    return None;
                }
                let clip = Clip {
                    id: id.to_owned(),
                    own: None,
                    name: get(props, "name").map(str::to_owned),
                    text: None,
                };
                // Only the last one counts, so ours goes.
                let old = self.clips.insert(text("seat"), clip)?;
                return old.is_own().then_some(old.id);
            }
            _ => {}
        }
        None
    }

    pub fn patch(&mut self, kind: &str, id: &str, props: &[Prop]) {
        if let Some(app) = self.apps.get_mut(id).filter(|_| kind == "application") {
            if let Some(name) = get(props, "name") {
                name.clone_into(&mut app.0);
            }
            if let Some(icon) = get(props, "icon") {
                icon.clone_into(&mut app.1);
            }
        }
    }

    pub fn forget(&mut self, kind: &str, id: &str) {
        match kind {
            "opener" => self.opener = None,
            "application" => drop(self.apps.remove(id)),
            "clipboard" => self.clips.retain(|_, c| c.id != id),
            _ => {}
        }
    }
}

/// The folder that files are in. In columns, a view is in the folder that is selected, not in the one around it.
pub fn folder_of(files: &[PathBuf]) -> Option<PathBuf> {
    files.first()?.parent().map(Path::to_owned)
}

/// The ID of a drag of ours. Those of others can be called the same.
fn own_drag(drag: &str) -> Option<&str> {
    match drag.split_once(':') {
        Some((client, id)) => (client == "files").then_some(id),
        None => Some(drag),
    }
}

/// Whether files that are dragged to a folder are moved or copied there
fn action_for(paths: &[PathBuf], folder: &Path, props: &[Prop]) -> &'static str {
    let is_near = || {
        let mut all = paths.iter();
        all.all(|p| transfer::is_same_mount(p, folder) || is_same_disk(p, folder))
    };
    match get(props, "action").filter(|_| has(props, "chosen")) {
        Some("copy") => "copy",
        Some("move") => "move",
        // Without a key, it is what one mostly wants.
        _ if is_near() => "move",
        _ => "copy",
    }
}

/// Whether both are on the same disk, so that moving is only another name.
fn is_same_disk(a: &Path, b: &Path) -> bool {
    let disk = |p: &Path| Identity::of(p).map(|i| i.disk).ok();
    disk(a).is_some_and(|d| Some(d) == disk(b))
}

/// How others get files.
fn types_of(paths: &[PathBuf], is_cut: bool) -> String {
    let mut types = vec![LIST, CUT_OR_COPIED];
    let single = if let [path] = paths {
        Entry::of(path)
    } else {
        None
    };
    types.extend(single.filter(|e| !e.is_folder).map(|e| e.kind));
    if !types.contains(&"text/plain") {
        types.push("text/plain");
    }
    if is_cut {
        types.push("application/x-kde-cutselection");
    }
    types.join(",")
}

impl Files {
    /// Files should be other than they are.
    pub fn run(&mut self, object: &str, job: Job) {
        if let (Job::Trash(paths), true) = (&job, job.without_trash()) {
            let mut page = Page::new(&mut self.icons);
            if let Some(Object::View(view)) = self.objects.get_mut(object) {
                view.ask_to_delete(paths.clone(), &mut page);
            }
            return page.send(&self.out);
        }
        self.run_as(object, job, Way::New, Then::Nothing);
    }

    /// Returns its number.
    fn run_as(&mut self, object: &str, job: Job, way: Way, then: Then) -> u64 {
        let (sources, view) = (self.sources.clone(), object.to_owned());
        let (title, is_local) = (job.title(), job.is_local());
        let run = move |tell: &mut dyn FnMut(Option<Progress>) -> bool| {
            transfer::run(&job, &sources, &view, tell)
        };
        self.start_work(object, way, title, (is_local, then), run)
    }

    /// Have a copy of a file made that a program can open.
    pub fn fetch_to_open(&mut self, object: &str, path: PathBuf) {
        let job = Job::Fetch(vec![path.clone()]);
        self.run_as(object, job, Way::New, Then::Open(path));
    }

    pub fn complain(&mut self, object: &str, text: String) {
        self.say(object, Some(Status::Error(text)));
    }

    fn start_work(
        &mut self,
        object: &str,
        way: Way,
        title: (String, String),
        (can_pause, then): (bool, Then),
        f: impl FnOnce(&mut dyn FnMut(Option<Progress>) -> bool) -> Done + Send + 'static,
    ) -> u64 {
        let number = self.work.number();
        let control = Arc::new(Control::default());
        let running = Running {
            object: object.to_owned(),
            control: control.clone(),
            way,
            step: None,
            started: Instant::now(),
            title,
            is_shown: false,
            can_pause,
            then,
        };
        self.work.running.insert(number, running);
        let sender = self.work.sender.clone();
        std::thread::spawn(move || {
            let done = f(&mut |progress| {
                if let Some(progress) = progress {
                    let _ = sender.send(Input::Progress(number, progress));
                }
                control.goes_on()
            });
            let _ = sender.send(Input::Done(number, done));
        });
        number
    }

    pub fn progress(&mut self, number: u64, progress: Progress) {
        let Some(running) = self.work.running.get_mut(&number) else {
            return;
        };
        let object = running.object.clone();
        if running.is_shown || running.started.elapsed() >= SOON {
            let id = format!("job{number}");
            let mut props = Vec::new();
            if progress.total > 0 {
                props.push(val("done", progress.done.to_string()));
                props.push(val("total", progress.total.to_string()));
            }
            if running.is_shown {
                self.out.batch(|em| em.patch("task", &id, &props));
            } else {
                running.is_shown = true;
                let (title, status) = &running.title;
                let can = match running.can_pause {
                    true => "pause cancel",
                    false => "cancel",
                };
                props.extend([
                    val("title", clean(title, 200)),
                    val("status", clean(status, 200)),
                    val("unit", "bytes"),
                    val("icon", "fd:edit-copy"),
                    val("app-id", "byo-explorer"),
                    val("can", can),
                ]);
                self.out.batch(|em| em.upsert("task", &id, &props));
            }
        }
        self.say(&object, Some(Status::Busy(progress.text)));
    }

    /// Someone did something with the `task` of what runs.
    pub fn task_event(&mut self, kind: &str, id: &str) {
        let number = id.strip_prefix("job").and_then(|n| n.parse().ok());
        let running = number.and_then(|n: u64| self.work.running.get(&n));
        match (kind, running) {
            ("pause" | "resume", Some(running)) => {
                let is_paused = kind == "pause";
                running.control.pause(is_paused);
                let state = if is_paused { "paused" } else { "running" };
                let state = [val("state", state)];
                self.out.batch(|em| em.patch("task", id, &state));
            }
            ("cancel", Some(running)) => running.control.stop(),
            // It was only there to be read.
            ("close", None) => self.out.batch(|em| em.destroy("task", id)),
            _ => {}
        }
    }

    pub fn done(&mut self, number: u64, done: Done) {
        let Some(running) = self.work.running.remove(&number) else {
            return;
        };
        let has_failed = done.error.is_some() && done.undo.is_none();
        if let (true, Some(step)) = (has_failed, running.step) {
            // Nothing of it was done, so it can still be.
            match running.way {
                Way::Undo => self.work.undo.push(step),
                _ => self.work.redo.push(step),
            }
            self.work.steps.clear();
        }
        if let Some(undo) = done.undo {
            match running.way {
                Way::New => {
                    self.work.redo.clear();
                    self.work.undo.push(undo);
                }
                Way::Redo => self.work.undo.push(undo),
                Way::Undo => self.work.redo.push(undo),
            }
        }
        // Stopping it isn't an error.
        let is_stopped = done.error.as_deref() == Some("");
        let error = done.error.filter(|e| !e.is_empty());
        if running.is_shown {
            let id = format!("job{number}");
            let is_long = running.started.elapsed() >= LONG && !is_stopped;
            self.out.batch(|em| match &error {
                Some(error) => {
                    let props = [val("state", "failed"), val("status", clean(error, 300))];
                    em.patch("task", &id, &props)
                }
                None if is_long => em.patch("task", &id, &[val("state", "done")]),
                None => em.destroy("task", &id),
            });
        }
        let changed: std::collections::BTreeSet<_> = done.changed.into_iter().collect();
        self.folders.refresh(&Vec::from_iter(changed));
        let is_right = error.is_none() && !is_stopped;
        let says = error.or(done.note).map(Status::Error);
        self.say(&running.object, says);
        let naming = match running.then {
            Then::Name(seat) => Some(seat),
            Then::Open(place) => {
                if let Some(copy) = done.copies.first() {
                    let path = [val("path", copy.to_string_lossy())];
                    self.emit("open", &running.object, &path);
                    let root = place::root_of(&place).unwrap_or_default();
                    let root = place::name_of(&root);
                    let text = tr!("This is a copy. Changes aren’t saved to “{root}”.", root);
                    self.complain(&running.object, text);
                }
                None
            }
            Then::Give(seq, wanted) => {
                let answer = match is_right {
                    true => self.content(&done.copies, false, &wanted),
                    false => vec![val("error", "failed")],
                };
                self.out.batch(|em| em.response("paste", seq, &answer));
                None
            }
            Then::Nothing => None,
        };
        if !done.made.is_empty() {
            self.expect(&running.object, done.made, naming.as_deref());
        }
        self.next_step();
    }

    /// Read the folder of something new, and select it once it is there.
    fn expect(&mut self, object: &str, made: Vec<PathBuf>, naming: Option<&str>) {
        let changed = made.clone();
        if let Some(Object::View(view)) = self.objects.get_mut(object) {
            view.expect(made, naming.map(str::to_owned));
        }
        // Places of sources are read again already.
        for path in changed.iter().filter(|p| place::is_local(p)) {
            self.folders.changed(path);
        }
    }

    pub fn say(&mut self, object: &str, status: Option<Status>) {
        let mut page = Page::new(&mut self.icons);
        if let Some(Object::View(view)) = self.objects.get_mut(object)
            // Someone is about to answer whether to delete something. How far a copy is can wait.
            && !(view.asks_to_delete() && matches!(status, None | Some(Status::Busy(_))))
        {
            view.say(status, &mut page);
        }
        page.send(&self.out);
    }

    /// Undo or redo the next one. They are about what the one before leaves, so there is only one at a time.
    fn next_step(&mut self) {
        while self.work.running.values().all(|r| r.way == Way::New)
            && let Some((object, way)) = self.work.steps.pop_front()
        {
            let from = match way {
                Way::Undo => &mut self.work.undo,
                _ => &mut self.work.redo,
            };
            let Some(job) = from.pop() else {
                continue;
            };
            let number = self.run_as(&object, job.clone(), way, Then::Nothing);
            if let Some(running) = self.work.running.get_mut(&number) {
                running.step = Some(job);
            }
        }
    }

    pub fn act(&mut self, object: &str, act: Act, seat: &str) {
        let Some(Object::View(view)) = self.objects.get(object) else {
            return;
        };
        let (here, selected) = (view.here().to_owned(), view.selected().to_vec());
        match act {
            Act::Copy | Act::Cut => self.copy(seat, selected, act == Act::Cut),
            Act::Paste => self.paste(object, here, seat, false),
            Act::MoveHere => self.paste(object, here, seat, true),
            Act::CopyPath => self.copy_text(seat, join_paths(&selected)),
            Act::Duplicate => {
                let next_to = folder_of(&selected).unwrap_or(here);
                self.run(object, Job::Copy(selected, next_to));
            }
            Act::NewFolder if !place::is_local(&here) => {
                let then = Then::Name(seat.to_owned());
                self.run_as(object, Job::Folder(here), Way::New, then);
            }
            Act::NewFolder => match ops::new_folder(&here, tr!("Untitled Folder")) {
                Ok(path) => {
                    self.work.undo.push(Job::Trash(vec![path.clone()]));
                    self.work.redo.clear();
                    self.expect(object, vec![path], Some(seat));
                }
                Err(e) => self.say(
                    object,
                    Some(Status::Error(tr!("No new folder: {error}", error = e))),
                ),
            },
            Act::Restore => {
                let back = selected
                    .iter()
                    .filter_map(|p| Some((p.clone(), ops::origin_of(p)?)));
                let back: Vec<_> = back.collect();
                match back.is_empty() {
                    true => {
                        let text = tr!(
                            "The original location is unknown. Copy the item to a folder instead."
                        )
                        .to_owned();
                        self.say(object, Some(Status::Error(text)));
                    }
                    false => self.run(object, Job::Rename(back)),
                }
            }
            Act::Undo | Act::Redo => {
                let way = if act == Act::Undo {
                    Way::Undo
                } else {
                    Way::Redo
                };
                self.work.steps.push_back((object.to_owned(), way));
                self.next_step();
            }
            Act::Drag => self.drag(object, seat, selected),
            Act::DragFolder if device_in(&here).is_some() => {}
            Act::DragFolder => self.drag(object, seat, vec![here]),
            Act::ExtractTo(files) => self.ask_where(object, files),
            Act::Share(files) => self.share(object, &files, seat),
            Act::Send(device, files) => {
                if let Some(props) = self.icons.devices.wanted(&device, &files) {
                    self.ask(devices::REQUEST, devices::TO, &props);
                }
            }
            Act::Versions(path) => self.icons.versions.open(&path, seat, &self.out),
            Act::Reply(number, is_yes) => self.reply(object, number, is_yes),
            Act::Favor(paths, is_shown) => self.favor(object, &paths, is_shown),
            Act::RestorePlaces => self.places_changed(object, Bookmarks::restore()),
            Act::Use(what, place) => {
                if let Some(device) = self.icons.devices.device_of(&place) {
                    self.ask("launch", what.app, &[what.url(&device)]);
                }
            }
            Act::PlaceMenu(mut at, index) => {
                at.extend((!seat.is_empty()).then(|| val("seat", seat)));
                let mut page = Page::new(&mut self.icons);
                if let Some(Object::View(view)) = self.objects.get(object) {
                    let can_restore = Bookmarks::read().has_hidden();
                    view.draw_place_menu(&at, index, can_restore, &mut page);
                }
                page.send(&self.out);
            }
            Act::Stop => {
                let running = self.work.running.values();
                for running in running.filter(|r| r.object == object) {
                    running.control.stop();
                }
                let waiting = &mut self.icons.devices.waiting;
                if waiting.extract_if(.., |w| w.object == object).count() > 0 {
                    self.say(object, None);
                }
            }
            Act::Menu(at, for_files) => self.open_menu(object, at, for_files, seat),
            // It destroys itself, see `event`.
            Act::CloseMenu => self.work.menu = None,
            Act::With(index) => {
                if let Some((_, path, apps)) = &self.work.menu
                    && let Some(app) = apps.get(index).cloned()
                {
                    let paths = place::text(path);
                    self.ask("launch", &app, &[val("paths", paths)]);
                }
            }
        }
    }

    /// Someone has answered a question of a source, or doesn't want to.
    fn reply(&mut self, object: &str, number: u64, is_yes: bool) {
        let Some(Object::View(view)) = self.objects.get_mut(object) else {
            return;
        };
        let (name, password) = std::mem::take(&mut view.login);
        let reply = is_yes.then_some(Reply { name, password });
        self.sources.reply(number, reply);
        // Others may show it, too.
        self.each_view(|_, view, page| view.answered(number, page));
    }

    /// `byo-share` does all of it, and says when we don't need the object any more.
    fn share(&mut self, object: &str, files: &[PathBuf], seat: &str) {
        let Some(Object::View(view)) = self.objects.get(object) else {
            return;
        };
        let paths: Vec<_> = files.iter().map(|p| p.to_string_lossy()).collect();
        let mut props = vec![val("paths", paths.join("\n"))];
        let window = view.settings.window.as_deref();
        props.extend(window.map(|w| val("parent", w)));
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let id = format!("share{}", self.work.number());
        self.out.batch(|em| em.upsert("share", &id, &props));
    }

    /// Have someone choose a folder that archives, or files in them, are extracted to.
    fn ask_where(&mut self, object: &str, files: Vec<PathBuf>) {
        let (Some(first), Some(Object::View(view))) = (files.first(), self.objects.get(object))
        else {
            return;
        };
        let next_to = place::local_of(first).unwrap_or(first).ancestors();
        let folder = next_to.skip(1).find(|p| p.is_dir());
        let mut props = vec![
            val("mode", "folder"),
            val("title", tr!("Extract To")),
            val("accept", tr!("Extract")),
        ];
        props.extend(folder.map(|f| val("folder", place::text(f))));
        let window = view.settings.window.as_deref();
        props.extend(window.map(|w| val("parent", w)));
        let id = format!("ask{}", self.work.number());
        self.out.batch(|em| em.upsert("file-dialog", &id, &props));
        self.extracting.insert(id, (object.to_owned(), files));
    }

    /// One of our own dialogs, of which we wouldn't be told by the orchestrator
    pub fn is_own_dialog(&self, id: &str) -> bool {
        let local = id.split_once(':').map_or(id, |(_, id)| id);
        self.extracting.contains_key(local)
    }

    pub fn end_dialog(&mut self, id: &str, end: &End) {
        let local = id.split_once(':').map_or(id, |(_, id)| id);
        let Some((object, files)) = self.extracting.remove(local) else {
            return;
        };
        self.objects.remove(id);
        self.numbers.retain(|_, object| **object != *id);
        self.out.batch(|em| em.destroy("file-dialog", local));
        let End::Chosen(props) = end else {
            return;
        };
        let to = get(props, "paths").and_then(|p| p.lines().next());
        let Some(to) = to.map(PathBuf::from) else {
            return;
        };
        // Files that are in an archive go there as they are.
        let is_whole = |p: &PathBuf| place::is_local(p) || place::root_of(p).as_ref() == Some(p);
        self.run(
            &object,
            match files.iter().all(is_whole) {
                true => Job::Extract(files, Some(to)),
                false => Job::Copy(files, to),
            },
        );
    }

    /// Have folders at the side of all views, or not any more.
    fn favor(&mut self, object: &str, paths: &[PathBuf], is_shown: bool) {
        let done = paths.iter().try_for_each(|p| Bookmarks::set(p, is_shown));
        self.places_changed(object, done);
    }

    /// Show the places as they are now, in all views and dialogs.
    fn places_changed(&mut self, object: &str, done: std::io::Result<()>) {
        if let Err(e) = done {
            let text = tr!("Can’t change the sidebar: {error}", error = e);
            self.say(object, Some(Status::Error(text)));
        }
        let mut page = Page::new(&mut self.icons);
        for object in self.objects.values_mut() {
            match object {
                Object::View(view) => view.renew_places(&mut page),
                Object::Dialog(dialog) => dialog.view.renew_places(&mut page),
                Object::Icon => {}
            }
        }
        page.send(&self.out);
    }

    /// Find out how large something is, in a thread of its own.
    pub fn measure(&mut self, object: &str, paths: Vec<PathBuf>, stop: Arc<AtomicBool>) {
        let (sender, object) = (self.work.sender.clone(), object.to_owned());
        if paths.iter().any(|p| !place::is_local(p)) {
            let sources = self.sources.clone();
            std::thread::spawn(move || {
                let mut goes_on = |_: Option<Progress>| !stop.load(Ordering::Relaxed);
                let mut asker = Asker::new(&sources, Who::Nobody, "", &mut goes_on);
                // Without an answer, it stays unknown.
                if let Ok((size, files)) = asker.info(&paths) {
                    let measured = Measured {
                        size,
                        files,
                        is_done: true,
                    };
                    let _ = sender.send(Input::Measured(object, paths, measured));
                }
            });
            return;
        }
        std::thread::spawn(move || {
            let tell = |measured: &Measured| {
                let input = Input::Measured(object.clone(), paths.clone(), measured.clone());
                sender.send(input).is_ok() && !stop.load(Ordering::Relaxed)
            };
            let measured = measure(&paths, tell);
            let _ = sender.send(Input::Measured(object, paths, measured));
        });
    }

    /// Say what the standard Edit menu can do with files where someone has the keyboard.
    pub fn tell_actions(&mut self) {
        let mut all = HashMap::new();
        for (id, object) in &self.objects {
            let Object::View(view) = object else {
                continue;
            };
            let Some((seat, is_over, actions)) = view.standards(&self.sources) else {
                continue;
            };
            let has_clip = self.work.clips.contains_key(seat);
            let history = [
                ("undo", !self.work.undo.is_empty()),
                ("redo", !self.work.redo.is_empty()),
            ];
            let actions = actions.map(|(name, can)| (name, can && (name != "paste" || has_clip)));
            let list = |wanted: bool| {
                let some = history
                    .iter()
                    .chain(&actions)
                    .filter(|(_, can)| *can == wanted);
                some.map(|(name, _)| *name).collect::<Vec<_>>().join(" ")
            };
            let mut props = vec![
                val("for", &**id),
                val("names", list(true)),
                val("disabled", list(false)),
                val("seat", seat),
            ];
            props.extend(is_over.then(|| flag("over")));
            all.insert(format!("{}-actions", view.prefix), props);
        }
        if all == self.acting {
            return;
        }
        let before = std::mem::replace(&mut self.acting, all);
        self.out.batch(|em| {
            for id in before.keys().filter(|id| !self.acting.contains_key(*id)) {
                em.destroy("app-actions", id)?;
            }
            for (id, props) in &self.acting {
                if before.get(id) != Some(props) {
                    em.upsert("app-actions", id, props)?;
                }
            }
            Ok(())
        });
    }

    /// Have `byo-remote` connect to a device.
    pub fn connect_to(&mut self, device: &str) {
        let seq = self.work.requests;
        if let Some((kind, target, props)) = self.icons.devices.connect(device, seq) {
            self.ask(kind, &target, &props);
        }
    }

    /// Files of ours were dropped on a device that isn't connected.
    fn give_to_device(&mut self, object: &str, device: &str, paths: Vec<PathBuf>) {
        match self.icons.devices.takes(device, &paths) {
            Some(Takes::Copies) => {
                if matches!(self.icons.devices.standing(device), Standing::Failed(_)) {
                    self.icons.devices.forget_try(device);
                }
                // What happens next is in `show_devices`.
                self.icons.devices.waiting.push(Waiting {
                    device: device.to_owned(),
                    object: object.to_owned(),
                    paths,
                    said: String::new(),
                });
            }
            Some(Takes::Sent) => {
                if let Some(props) = self.icons.devices.wanted(device, &paths) {
                    self.ask(devices::REQUEST, devices::TO, &props);
                }
            }
            None => {}
        }
    }

    pub fn ask(&mut self, kind: &str, target: &str, props: &[Prop]) -> u64 {
        let seq = self.work.requests;
        self.work.requests += 1;
        self.out.batch(|em| em.request(kind, seq, target, props));
        seq
    }

    fn open_menu(&mut self, object: &str, mut at: Vec<Prop>, for_files: bool, seat: &str) {
        if !seat.is_empty() {
            at.push(val("seat", seat));
        }
        let can_paste = self.work.clips.contains_key(seat);
        let mut page = Page::new(&mut self.icons);
        let Some(Object::View(view)) = self.objects.get(object) else {
            return;
        };
        view.draw_menu(&at, for_files, can_paste, &mut page);
        page.send(&self.out);
        let file = view.single().filter(|e| for_files && !e.is_folder);
        // Apps can only open what has a path.
        let file = file.filter(|e| place::is_local(&e.path));
        if let Some(file) = file {
            let path = file.path.clone();
            let paths = val("paths", place::text(&path));
            self.work.menu = Some((object.to_owned(), path, Vec::new()));
            if let Some(opener) = self.work.opener.clone() {
                self.ask("apps", &opener, &[paths]);
            }
        }
    }

    /// Which apps can open the file that the menu is for
    pub fn answer_apps(&mut self, props: &[Prop]) {
        let Some((object, _, apps)) = &mut self.work.menu else {
            return;
        };
        let Some(Object::View(view)) = self.objects.get(object) else {
            return;
        };
        let known = &self.work.apps;
        let all = get(props, "apps").unwrap_or_default().split_whitespace();
        *apps = all
            .filter(|a| known.contains_key(*a))
            .map(str::to_owned)
            .collect();
        if apps.is_empty() {
            return;
        }
        let id = |name: &str| format!("{}-do-{name}", view.prefix);
        let mut page = Page::new(&mut self.icons);
        page.remove("menu-item", &id("none"));
        page.patch_with("menu-item", &id("with"), |page| {
            for (i, app) in apps.iter().enumerate() {
                let (name, icon) = &known[app];
                let mut props = vec![val("label", &**name)];
                props.extend((!icon.is_empty()).then(|| val("icon", &**icon)));
                page.put("menu-item", &id(&format!("app{i}")), &props);
            }
        });
        page.send(&self.out);
    }

    // -- Clipboard --------------------------------------------------------------

    fn copy(&mut self, seat: &str, paths: Vec<PathBuf>, is_cut: bool) {
        if paths.is_empty() {
            return;
        }
        let id = format!("copy{}", self.work.number());
        let mut props = vec![val("types", types_of(&paths, is_cut))];
        if let [path] = &paths[..] {
            props.push(val("name", place::name_of(path)));
        }
        if !seat.is_empty() {
            props.push(val("seat", seat));
        }
        let clip = Clip {
            id,
            own: Some((paths, is_cut)),
            name: None,
            text: None,
        };
        self.put_clip(seat, clip, &props);
    }

    fn copy_text(&mut self, seat: &str, text: String) {
        if text.is_empty() {
            return;
        }
        let mut props = vec![val("types", "text/plain")];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let clip = Clip {
            id: format!("copy{}", self.work.number()),
            own: None,
            name: None,
            text: Some(text),
        };
        self.put_clip(seat, clip, &props);
    }

    fn put_clip(&mut self, seat: &str, clip: Clip, props: &[Prop]) {
        let id = clip.id.clone();
        let old = self.work.clips.insert(seat.to_owned(), clip);
        self.out.batch(|em| {
            if let Some(old) = old.filter(Clip::is_own) {
                em.destroy("clipboard", &old.id)?;
            }
            em.upsert("clipboard", &id, props)
        });
    }

    fn paste(&mut self, object: &str, folder: PathBuf, seat: &str, moves: bool) {
        let Some(clip) = self.work.clips.get(seat) else {
            return;
        };
        let (id, name) = (clip.id.clone(), clip.name.clone());
        match clip.own.clone() {
            Some((paths, is_cut)) if is_cut || moves => {
                // They can only be moved once.
                self.work.clips.remove(seat);
                self.out.batch(|em| em.destroy("clipboard", &id));
                self.run(object, Job::Move(paths, folder));
            }
            Some((paths, _)) => self.run(object, Job::Copy(paths, folder)),
            None => self.ask_for_files(object, folder, &id, name, false, moves),
        }
    }

    fn ask_for_files(
        &mut self,
        object: &str,
        folder: PathBuf,
        from: &str,
        name: Option<String>,
        is_drag: bool,
        moves: bool,
    ) {
        let seq = self.ask("paste", from, &[val("type", WANTED)]);
        let pasting = Pasting {
            object: object.to_owned(),
            folder,
            name,
            drag: is_drag.then(|| from.to_owned()),
            moves,
        };
        self.work.pasting.insert(seq, pasting);
    }

    /// What someone else has copied or dropped is there.
    pub fn answer_paste(&mut self, seq: u64, props: &[Prop]) {
        let Some(pasting) = self.work.pasting.remove(&seq) else {
            return;
        };
        let is_there = self.take_pasted(&pasting, props);
        if let Err(e) = &is_there {
            let text = tr!("Can’t paste: {error}", error = e);
            self.say(&pasting.object, Some(Status::Error(text)));
        }
        if let Some(drag) = pasting.drag {
            // We only ever copy what belongs to others.
            let action = is_there.is_ok().then(|| val("action", "copy"));
            let action = action.as_slice();
            self.out.batch(|em| em.message("dropped", &drag, action));
        }
    }

    fn take_pasted(&mut self, pasting: &Pasting, props: &[Prop]) -> Result<(), String> {
        const MAX_LIST: u64 = 32 << 20;
        if let Some(error) = get(props, "error") {
            return Err(error.replace('-', " "));
        }
        let kind = get(props, "type").unwrap_or("text/plain");
        let is_list = byo::mime::is_same(kind, LIST) || kind == CUT_OR_COPIED;
        let text = |e: std::io::Error| e.to_string();
        let file = match get(props, "path") {
            Some(path) => Some(byo::memory::open(path).map_err(text)?),
            None => None,
        };
        let data = match (get(props, "text"), get(props, "data")) {
            (Some(text), _) => text.as_bytes().to_vec(),
            (_, Some(data)) => BASE64.decode(data).map_err(|e| e.to_string())?,
            _ if is_list => {
                let path = get(props, "path").ok_or(tr!("it is empty"))?;
                byo::memory::read(path, MAX_LIST).map_err(text)?
            }
            _ => Vec::new(),
        };
        let folder = pasting.folder.clone();
        if is_list {
            let list = String::from_utf8_lossy(&data);
            let is_cut =
                pasting.moves || kind == CUT_OR_COPIED && list.lines().next() == Some("cut");
            let paths = uri::to_paths(&list);
            if paths.is_empty() {
                return Err(tr!("it contains no files").into());
            }
            let job = match is_cut {
                true => Job::Move(paths, folder),
                false => Job::Copy(paths, folder),
            };
            self.run(&pasting.object, job);
            return Ok(());
        }
        let name = pasting
            .name
            .clone()
            .filter(|n| !n.contains('/') && !n.is_empty() && reserved(n).is_none());
        let name = name.unwrap_or_else(|| {
            let kind = kind.split(';').next().unwrap_or(kind);
            let end = match kind {
                "text/plain" => "txt",
                "image/jpeg" => "jpg",
                "image/svg+xml" => "svg",
                other => other.rsplit('/').next().unwrap_or("bin"),
            };
            format!("Pasted.{end}")
        });
        let title = (tr!("Pasting").to_owned(), String::new());
        let (sources, view) = (self.sources.clone(), pasting.object.clone());
        let is_local = place::is_local(&folder);
        let more = (is_local, Then::Nothing);
        self.start_work(&pasting.object, Way::New, title, more, move |tell| {
            if !is_local {
                return match file {
                    Some(file) => transfer::write_new(&folder, &name, file, &sources, &view, tell),
                    None => transfer::write_new(&folder, &name, &*data, &sources, &view, tell),
                };
            }
            let made = match file {
                Some(file) => ops::write_new(&folder, &name, file),
                None => ops::write_new(&folder, &name, &*data),
            };
            match made {
                Ok(path) => Done {
                    undo: Some(Job::Trash(vec![path.clone()])),
                    made: vec![path],
                    ..Done::default()
                },
                Err(e) => Done {
                    error: Some(tr!("Can’t create “{name}”: {error}", name, error = e)),
                    ..Done::default()
                },
            }
        });
        Ok(())
    }

    /// Someone wants what was copied or is dragged.
    pub fn give(&mut self, seq: u64, target: &str, props: &[Prop]) {
        let id = target.split_once(':').map_or(target, |(_, id)| id);
        let text = self.work.clips.values().find(|c| c.id == id);
        if let Some(text) = text.and_then(|c| c.text.clone()) {
            let answer = [val("type", "text/plain"), val("text", text)];
            return self.out.batch(|em| em.response("paste", seq, &answer));
        }
        let clips = self.work.clips.values().filter(|c| c.id == id);
        let clip = clips.filter_map(|c| c.own.clone()).next();
        let files = clip.or_else(|| Some((self.work.drags.get(id)?.clone(), false)));
        let wanted = get(props, "type").unwrap_or("*/*");
        if let Some((paths, _)) = &files
            && paths.iter().any(|p| !place::is_local(p))
        {
            // Others need files that they can read.
            let then = Then::Give(seq, wanted.to_owned());
            self.run_as("", Job::Fetch(paths.clone()), Way::New, then);
            return;
        }
        let answer = files.map_or_else(
            || vec![val("error", "failed")],
            |(paths, is_cut)| self.content(&paths, is_cut, wanted),
        );
        self.out.batch(|em| em.response("paste", seq, &answer));
    }

    fn content(&mut self, paths: &[PathBuf], is_cut: bool, wanted: &str) -> Vec<Prop> {
        let types = types_of(paths, is_cut);
        let types: Vec<&str> = types.split(',').collect();
        let Some(kind) = byo::mime::choose(&types, wanted) else {
            return vec![val("error", "no-such-type")];
        };
        let kind = kind.to_owned();
        let own_kind = types.get(2).copied().filter(|_| paths.len() == 1);
        let text = match &*kind {
            LIST => uri::of_paths(paths),
            CUT_OR_COPIED => {
                let list = uri::of_paths(paths).replace('\r', "");
                let action = if is_cut { "cut" } else { "copy" };
                format!("{action}\n{}", list.trim_end())
            }
            "application/x-kde-cutselection" => "1".to_owned(),
            other if Some(other) == own_kind && paths[0].is_file() => {
                return vec![val("type", other), val("path", paths[0].to_string_lossy())];
            }
            _ => join_paths(paths),
        };
        let mut answer = vec![val("type", kind)];
        if text.len() <= MAX_TEXT {
            answer.push(val("text", text));
            return answer;
        }
        let stash = byo::memory::Stash::new().and_then(|mut stash| {
            std::io::Write::write_all(&mut stash, text.as_bytes())?;
            stash.into_file()
        });
        match stash {
            Ok(file) => {
                answer.push(val("path", byo::memory::path_of(&file)));
                self.work.open.push_back(file);
                if self.work.open.len() > 4 {
                    self.work.open.pop_front();
                }
                answer
            }
            Err(_) => vec![val("error", "failed")],
        }
    }

    // -- Dragging ---------------------------------------------------------------

    fn drag(&mut self, object: &str, seat: &str, paths: Vec<PathBuf>) {
        let Some(path) = paths.first() else {
            return;
        };
        let view = match self.objects.get(object) {
            Some(Object::View(view)) => Some(view),
            _ => None,
        };
        let first = match place::is_local(path) {
            true => Entry::of(path),
            false => {
                let known = view.and_then(|v| v.entry_of(path));
                Some(known.map_or_else(|| Entry::folder(path), |e| Entry::clone(e)))
            }
        };
        let Some(first) = first else {
            return;
        };
        let id = format!("drag{}", self.work.number());
        let mut props = vec![
            val("types", types_of(&paths, false)),
            val("actions", "copy,move"),
            val("x", "10"),
            val("y", "10"),
        ];
        if !seat.is_empty() {
            props.push(val("seat", seat));
        }
        if paths.len() == 1 {
            props.push(val("name", &*first.name));
        }
        let text = match paths.len() {
            1 => byo_kit::page::shorten(&first.name, 30),
            count => trn!("{count} file", "{count} files", count),
        };
        let names = self.icons.of(&first);
        let mut page = Page::new(&mut self.icons);
        page.put_with("drag", &id, &props, |page| {
            let class = "flex-row items-center gap-2 px-2 py-1 rounded-lg bg-raised \
                         border border-line shadow-lg";
            page.view(&format!("{id}-box"), class, |page| {
                page.named(&format!("{id}-icon"), &names, 18, "");
                let class = "text-sm text-fg whitespace-nowrap";
                page.text(&format!("{id}-text"), &text, class);
            });
        });
        page.send(&self.out);
        self.work.drags.insert(id, paths);
    }

    /// A `drag` of ours was let go. Whoever has taken it says so later.
    pub fn end_drag(&mut self, id: &str, is_over: bool) {
        if is_over && self.work.drags.remove(id).is_some() {
            self.out.batch(|em| em.destroy("drag", id));
        }
    }

    /// Something is dragged over a view. Returns what would be done with it, if it can be.
    pub fn dragged_over(&mut self, object: &str, id: &str, props: &[Prop]) -> Option<String> {
        let Some(Object::View(view)) = self.objects.get_mut(object) else {
            return None;
        };
        let drag = get(props, "drag")?;
        let own = own_drag(drag).and_then(|id| self.work.drags.get(id));
        let target = view.drop_at(get(props, "target").unwrap_or_default());
        // What is next to the places belongs to the list, so only we know that this is meant.
        let target = target.or_else(|| view.drop_at(id).filter(|_| id.ends_with("-places")));
        // Archives also open if nothing can be put into them.
        let archive = target
            .clone()
            .filter(|(folder, _)| !place::is_local(folder));
        let (sources, devices) = (&self.sources, &self.icons.devices);
        // What others drag stays theirs until we have it, so it can't wait for a connection.
        let is_taken = |folder: &Path| match (device_in(folder), own) {
            (Some(id), Some(paths)) => devices.takes(id, paths).is_some(),
            (Some(_), None) => false,
            (None, _) => sources.can(folder, "write"),
        };
        let target = target.filter(|(folder, _)| is_taken(folder));
        let place = target.and_then(|(folder, place)| {
            let Some(paths) = own else {
                if folder.as_os_str().is_empty() {
                    return None;
                }
                let types: Vec<&str> = get(props, "types")?.split(',').collect();
                byo::mime::choose(&types, WANTED)?;
                return Some((folder, place, "copy"));
            };
            if device_in(&folder).is_some() {
                return Some((folder, place, "copy"));
            }
            // Next to the places, folders become one.
            if folder.as_os_str().is_empty() {
                let is_right = paths.iter().all(|p| p.is_dir());
                return is_right.then_some((folder, place, "copy"));
            }
            let action = action_for(paths, &folder, props);
            let is_into_itself = paths.iter().any(|p| place::is_inside(&folder, p));
            let is_there = action == "move" && paths.iter().all(|p| p.parent() == Some(&folder));
            if is_there && !is_into_itself && view.can_arrange() {
                return Some((folder, place, ARRANGE));
            }
            (!is_into_itself && !is_there).then_some((folder, place, action))
        });
        let (over, place) = match place {
            Some((folder, place, action)) => (Some((folder, action.to_owned())), Some(place)),
            None => (None, None),
        };
        let mut page = Page::new(&mut self.icons);
        let at = over.as_ref().zip(place.as_ref());
        let at = at.map(|((folder, _), (_, id))| (folder.clone(), id.clone()));
        let at = at.or_else(|| archive.map(|(folder, (_, id))| (folder, id)));
        // Anywhere on the desktop is right, so there is nothing to show.
        let is_arranged = over.as_ref().is_some_and(|(_, action)| action == ARRANGE);
        view.show_over(place.filter(|_| !is_arranged), &mut page);
        let told = view.hover(at.as_ref(), &mut self.folders, &mut page);
        page.send(&self.out);
        self.tell(object, told);
        let action = over.as_ref().map(|(_, action)| match &**action {
            ARRANGE => "move".to_owned(),
            other => other.to_owned(),
        });
        match over {
            Some(over) => self.work.over.insert(drag.to_owned(), over),
            None => self.work.over.remove(drag),
        };
        action
    }

    pub fn dropped(&mut self, object: &str, props: &[Prop]) {
        self.leave(object, false);
        let drag = get(props, "drag").unwrap_or_default();
        let Some((folder, action)) = self.work.over.remove(drag) else {
            return;
        };
        let local = own_drag(drag).unwrap_or_default();
        let at = |name| byo_kit::props::number(props, name).unwrap_or(0.0);
        let at = (at("x"), at("y"));
        if let Some(Object::View(view)) = self.objects.get_mut(object)
            && view.is_desk()
        {
            if let Some(paths) = self.work.drags.get(local).filter(|_| action == ARRANGE) {
                let mut page = Page::new(&mut self.icons);
                view.arrange_at(paths, at, &mut page);
                page.send(&self.out);
                return self.end_drag(local, true);
            }
            if folder == view.path {
                view.land_at(at);
            }
        }
        match self.work.drags.get(local).cloned() {
            Some(paths) if folder.as_os_str().is_empty() => {
                self.favor(object, &paths, true);
                self.end_drag(local, true);
            }
            Some(paths) if let Some(device) = device_in(&folder) => {
                self.give_to_device(object, device, paths);
                self.end_drag(local, true);
            }
            Some(paths) => {
                let job = match &*action {
                    "move" => Job::Move(paths, folder),
                    _ => Job::Copy(paths, folder),
                };
                self.run(object, job);
                self.end_drag(local, true);
            }
            None => self.ask_for_files(object, folder, drag, None, true, false),
        }
    }

    /// Something was dropped on what an app has for a view, such as its tab.
    pub fn drop_here(&mut self, object: &str, props: &[Prop]) {
        let Some(Object::View(view)) = self.objects.get(object) else {
            return;
        };
        let folder = view.here().to_owned();
        let drag = get(props, "drag").unwrap_or_default();
        let local = own_drag(drag).unwrap_or_default();
        if drag.is_empty() || !self.sources.can(&folder, "write") {
            return self.end_drag(local, true);
        }
        let Some(paths) = self.work.drags.get(local).cloned() else {
            return self.ask_for_files(object, folder, drag, None, true, false);
        };
        self.end_drag(local, true);
        let action = action_for(&paths, &folder, props);
        let is_there = action == "move" && paths.iter().all(|p| p.parent() == Some(&*folder));
        if is_there || paths.iter().any(|p| place::is_inside(&folder, p)) {
            return;
        }
        let job = match action {
            "move" => Job::Move(paths, folder),
            _ => Job::Copy(paths, folder),
        };
        self.run(object, job);
    }

    /// Nothing is dragged there any more. With `is_back`, it shows the folder from before.
    pub fn leave(&mut self, object: &str, is_back: bool) {
        let mut page = Page::new(&mut self.icons);
        let mut told = Vec::new();
        if let Some(Object::View(view)) = self.objects.get_mut(object) {
            view.show_over(None, &mut page);
            told = view.unhover(is_back, &mut self.folders, &mut page);
        }
        page.send(&self.out);
        self.tell(object, told);
    }
}
