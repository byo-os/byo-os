//! Shows files for everyone: `file-view`, `file-browser`, `file-dialog` and `file-icon`.
//! See `FILES.md`.
//!
//! It only knows what files are called and how large they are. What is in them is shown by
//! whoever claims `thumbnail` and `file-preview`.

mod dialog;
mod edit;
mod folder;
mod ops;
mod page;
mod panel;
mod peek;
mod view;
mod work;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};

use byo::protocol::RequestKind;
use byo::{Command, Prop};
use byo_kit::out::{SharedOut, val};

use crate::dialog::{Dialog, End, new_folder};
use crate::folder::{Entry, Folders};
use crate::page::{Icons, Page};
use crate::panel::Measured;
use crate::view::{Settings, Told, View, join_paths};
use crate::work::Work;
use byo_kit::props::{get, has};

/// What the main loop waits for.
enum Input {
    Commands(Vec<Command>),
    Read(PathBuf, Result<Vec<Entry>, String>),
    /// Someone wants to see what fits a search. The flag is whether files have changed since.
    Search(PathBuf, bool),
    /// Something at a path isn't as it was.
    Changed(PathBuf),
    /// How far something is, by its number
    Progress(u64, ops::Progress),
    Done(u64, ops::Done),
    /// How large all is that a view has selected
    Measured(String, Vec<PathBuf>, Measured),
    End,
}

/// Something that an app has made.
enum Object {
    View(Box<View>),
    Dialog(Box<Dialog>),
    /// The start of its IDs, and what it is of
    Icon,
}

struct Files {
    out: SharedOut,
    icons: Icons,
    folders: Folders,
    /// By the ID that the app gave them
    objects: HashMap<String, Object>,
    /// By the number that is in the names of their parts
    numbers: HashMap<u64, String>,
    next: u64,
    sequences: HashMap<&'static str, u64>,
    work: Work,
    /// The object that finds files, and what it was asked for
    finder: Option<String>,
    searches: HashMap<u64, PathBuf>,
    sender: Sender<Input>,
}

/// How many files are shown at most that were found
const FOUND: &str = "300";

/// What others make that matters here
const OBSERVED: [&str; 4] = ["application", "opener", "clipboard", "search"];

const TYPES: [&str; 4] = ["file-view", "file-browser", "file-dialog", "file-icon"];

const MESSAGES: [&str; 8] = [
    "back",
    "forward",
    "up",
    "navigate",
    "reveal",
    "new-folder",
    "do",
    "focus",
];

impl Files {
    fn new(out: SharedOut, sender: Sender<Input>) -> Self {
        Self {
            icons: Icons::new(),
            out,
            work: Work::new(sender.clone()),
            folders: Folders::new(sender.clone()),
            finder: None,
            searches: HashMap::new(),
            sender,
            objects: HashMap::new(),
            numbers: HashMap::new(),
            next: 0,
            sequences: HashMap::new(),
        }
    }

    fn start(&self) {
        self.out.batch(|em| {
            em.claim_many(&TYPES)?;
            em.observe_many(&OBSERVED)?;
            for kind in ["file-view", "file-browser"] {
                for name in MESSAGES {
                    em.handle(&format!("{kind}?{name}"))?;
                }
            }
            Ok(())
        });
    }

    fn update(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => commands.into_iter().for_each(|c| self.command(c)),
            Input::Changed(path) => self.folders.changed(&path),
            Input::Read(path, content) => {
                if self.folders.read(&path, content) {
                    self.show_changes(&path);
                }
            }
            Input::Progress(number, progress) => self.progress(number, progress),
            Input::Search(path, is_again) => self.search(path, is_again),
            Input::Done(number, done) => {
                self.done(number, done);
                self.folders.search_again();
            }
            Input::Measured(id, paths, measured) => {
                let mut page = Page::new(&mut self.icons);
                if let Some(Object::View(view)) = self.objects.get_mut(&id) {
                    view.measured(&paths, measured, &mut page);
                }
                page.send(&self.out);
            }
            Input::End => {}
        }
        let shown = &self.objects;
        self.folders.keep(|path| {
            shown.values().any(|o| match o {
                Object::View(view) => view.shows(path),
                Object::Dialog(dialog) => dialog.view.shows(path),
                Object::Icon => false,
            })
        });
    }

    /// Have files searched. They come as if they were read from a folder.
    fn search(&mut self, path: PathBuf, is_again: bool) {
        let Some((text, folder)) = folder::search_of(&path) else {
            return;
        };
        let Some(finder) = &self.finder else {
            let error = "Nothing that can search is running".to_owned();
            let _ = self.sender.send(Input::Read(path, Err(error)));
            return;
        };
        let next = self.sequences.entry("search").or_default();
        let seq = *next;
        *next += 1;
        let mut props = vec![
            val("text", text),
            val("in", folder.to_string_lossy()),
            val("limit", FOUND),
        ];
        props.extend(is_again.then(|| byo_kit::out::flag("fresh")));
        self.out
            .batch(|em| em.request("search", seq, finder, &props));
        self.searches.insert(seq, path);
    }

    fn found(&mut self, seq: u64, props: &[Prop]) {
        let Some(path) = self.searches.remove(&seq) else {
            return;
        };
        let paths = get(props, "paths").unwrap_or_default().to_owned();
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            // Those that are gone by now aren't there.
            let entries = paths.lines().filter_map(|p| Entry::of(Path::new(p)));
            let _ = sender.send(Input::Read(path, Ok(entries.collect())));
        });
    }

    fn show_changes(&mut self, path: &Path) {
        let mut told = Vec::new();
        for (id, object) in &mut self.objects {
            let mut page = Page::new(&mut self.icons);
            match object {
                Object::View(view) => {
                    let mut new = Vec::new();
                    if view.changed(path, &mut self.folders, &mut page) {
                        new.push(Told::Selected);
                    }
                    view.update_panel(&mut page, &mut new);
                    told.push((id.clone(), new));
                }
                Object::Dialog(dialog) => {
                    if dialog.view.changed(path, &mut self.folders, &mut page) {
                        dialog.told(vec![Told::Selected], &mut page);
                    }
                }
                Object::Icon => {}
            }
            page.send(&self.out);
        }
        for (id, told) in told {
            self.tell(&id, told);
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
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                match kind {
                    RequestKind::Expand => self.expand(seq, &target, &props),
                    kind if kind.as_str() == "paste" => self.give(seq, &target, &props),
                    kind => self.out.batch(|em| {
                        let kind = kind.as_str();
                        em.response(kind, seq, &[val("error", "unhandled")])
                    }),
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let answer = self.event(kind.as_str(), &id, &props);
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => self.message(kind.as_str(), &target, &props),
            Command::Response {
                kind, seq, props, ..
            } => match kind.as_str() {
                "paste" => self.answer_paste(seq, &props),
                "search" => self.found(seq, &props),
                "apps" => self.answer_apps(&props),
                _ => {}
            },
            Command::Upsert { kind, id, .. } if kind == "search" => {
                self.finder = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "search" => self.finder = None,
            Command::Upsert { kind, id, props } => {
                if let Some(old) = self.work.observe(&kind, &id, &props) {
                    self.out.batch(|em| em.destroy("clipboard", &old));
                }
            }
            Command::Patch { kind, id, props } => self.work.patch(&kind, &id, &props),
            Command::Destroy { kind, id } if OBSERVED.contains(&&*kind) => {
                self.work.forget(&kind, &id);
            }
            Command::Destroy { id, .. } => {
                if let Some(object) = self.objects.remove(id.as_ref()) {
                    if let Object::View(mut view) = object {
                        let mut page = Page::new(&mut self.icons);
                        view.end(&mut page);
                        page.send(&self.out);
                    }
                    self.numbers.retain(|_, object| **object != *id);
                }
            }
            _ => {}
        }
    }

    fn expand(&mut self, seq: u64, id: &str, props: &[Prop]) {
        let kind = get(props, "kind").unwrap_or_default().to_owned();
        let mut told = Vec::new();
        let mut page = Page::new(&mut self.icons);
        if kind == "file-icon" {
            self.next += 1;
            let prefix = format!("i{}", self.next);
            draw_icon(&prefix, props, &mut page);
            self.objects.insert(id.to_owned(), Object::Icon);
        } else if kind == "file-dialog" {
            // What was chosen in it stays if the app changes its props.
            if !matches!(self.objects.get(id), Some(Object::Dialog(_))) {
                self.next += 1;
                self.numbers.insert(self.next, id.to_owned());
                let client = id.split(':').next().unwrap_or_default();
                let dialog = Dialog::new(format!("v{}", self.next), client, props);
                self.objects
                    .insert(id.to_owned(), Object::Dialog(Box::new(dialog)));
            }
            if let Some(Object::Dialog(dialog)) = self.objects.get_mut(id) {
                dialog.draw(&mut self.folders, &mut page);
            }
        } else {
            let mut settings = Settings::parse(props, kind == "file-browser");
            // IDs in props belong to whoever says them.
            if let (Some(window), Some((client, _))) = (&mut settings.window, id.split_once(':'))
                && !window.contains(':')
            {
                *window = format!("{client}:{window}");
            }
            if let Some(Object::View(view)) = self.objects.get_mut(id) {
                view.set(settings);
            } else {
                self.next += 1;
                self.numbers.insert(self.next, id.to_owned());
                let view = View::new(format!("v{}", self.next), settings);
                self.objects
                    .insert(id.to_owned(), Object::View(Box::new(view)));
            }
            if let Some(Object::View(view)) = self.objects.get_mut(id) {
                told = view.draw(&mut self.folders, &mut page);
            }
        }
        // The icons in it were uploaded already.
        let commands = std::mem::take(&mut page.commands);
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&commands)));
        self.tell(id, told);
    }

    /// Returns what to answer.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Vec<Prop> {
        let local = id.split_once(':').map_or(id, |(_, local)| local);
        if local.starts_with("job") {
            self.task_event(kind, local);
            return vec![val("handled", "true")];
        }
        if local.starts_with("drag") {
            if kind == "dragend" {
                self.end_drag(local, get(props, "action").is_none());
            }
            return vec![val("handled", "true")];
        }
        if kind == "close" && local.ends_with("-menu") {
            // Whether what it was for is still there or not
            self.out.batch(|em| em.destroy("popup", local));
        }
        if matches!(kind, "dragover" | "dragleave" | "drop") {
            let number = local.strip_prefix('v').and_then(|i| i.split_once('-'));
            let object = number.and_then(|(n, _)| self.numbers.get(&n.parse().ok()?));
            let object = object.cloned().unwrap_or_default();
            let action = match kind {
                "dragover" => self.dragged_over(&object, props),
                "drop" => {
                    self.dropped(&object, props);
                    return vec![val("handled", "true")];
                }
                _ => {
                    self.leave(&object, true);
                    return vec![val("handled", "true")];
                }
            };
            let mut answer = vec![val("handled", action.is_some().to_string())];
            answer.extend(action.map(|a| val("action", a)));
            return answer;
        }
        let mut answer = vec![val("handled", self.view_event(kind, id, props).to_string())];
        if kind == "pointerdown" && local.ends_with("-trail0") {
            // It has to know when that is dragged, also next to it.
            answer.push(val("capture", "true"));
        }
        answer
    }

    fn view_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        // Whether this still runs
        if kind == "ping" {
            return true;
        }
        let id = id.split_once(':').map_or(id, |(_, local)| local);
        let Some((number, part)) = id.strip_prefix('v').and_then(|i| i.split_once('-')) else {
            return false;
        };
        let object = number.parse().ok().and_then(|n| self.numbers.get(&n));
        let Some(object) = object.cloned() else {
            return false;
        };
        let folders = &mut self.folders;
        let mut page = Page::new(&mut self.icons);
        match self.objects.get_mut(&object) {
            Some(Object::View(view)) => {
                let mut told = Vec::new();
                let handled = view.event(kind, part, props, folders, &mut page, &mut told);
                page.send(&self.out);
                self.tell(&object, told);
                handled
            }
            Some(Object::Dialog(dialog)) => {
                let (handled, end) = dialog.event(kind, part, props, folders, &mut page);
                page.send(&self.out);
                match end {
                    Some(End::Chosen(props)) => self.emit("select", &object, &props),
                    Some(End::Closed) => self.emit("close", &object, &[]),
                    None => {}
                }
                handled
            }
            _ => false,
        }
    }

    fn message(&mut self, kind: &str, id: &str, props: &[Prop]) {
        if kind == "dropped" {
            // Whoever has it did what there was to do, also if it was to be moved.
            let id = id.split_once(':').map_or(id, |(_, id)| id);
            return self.end_drag(id, true);
        }
        let Some(Object::View(view)) = self.objects.get_mut(id) else {
            return;
        };
        let seat = get(props, "seat").unwrap_or_default();
        let path = get(props, "path").map(PathBuf::from);
        let folders = &mut self.folders;
        let mut page = Page::new(&mut self.icons);
        let before = view.options();
        let mut told = match (kind, path) {
            ("focus", _) => {
                view.focus(seat, &mut page);
                Vec::new()
            }
            ("back", _) => view.change(seat, folders, &mut page, View::back),
            ("forward", _) => view.change(seat, folders, &mut page, View::forward),
            ("up", _) => view.change(seat, folders, &mut page, View::up),
            ("navigate", Some(p)) => view.change(seat, folders, &mut page, |v| v.navigate(p)),
            ("reveal", Some(p)) => view.change(seat, folders, &mut page, |v| v.reveal(p)),
            ("do", _) if get(props, "name") == Some("toolbar") => {
                view.customize(seat, &mut page);
                Vec::new()
            }
            ("do", _) => {
                let Some((key, mods)) = edit::keys_of(get(props, "name").unwrap_or_default())
                else {
                    return;
                };
                let mut all = vec![val("key", key)];
                all.extend(mods.iter().map(|m| byo_kit::out::flag(m)));
                let mut told = Vec::new();
                view.key(&all, seat, folders, &mut page, &mut told);
                told
            }
            ("new-folder", _) => {
                match new_folder(view.here(), get(props, "name").unwrap_or("New folder")) {
                    Ok(p) => {
                        folders.changed(&p);
                        view.change(seat, folders, &mut page, |v| v.reveal(p))
                    }
                    Err(e) => {
                        tracing::warn!("{id}: {e}");
                        Vec::new()
                    }
                }
            }
            _ => Vec::new(),
        };
        view.finish(&before, &mut page, &mut told);
        page.send(&self.out);
        self.tell(id, told);
    }

    /// Tell the app that made a view what has happened in it.
    fn tell(&mut self, id: &str, told: Vec<Told>) {
        let Some(Object::View(view)) = self.objects.get(id) else {
            return;
        };
        let here = view.here().to_string_lossy().into_owned();
        let mut name = view::name_of(view.here());
        if let Some((text, _)) = view.search() {
            name = match text.trim() {
                "" => format!("Search in {name}"),
                text => format!("“{}” in {name}", byo_kit::page::shorten(text, 40)),
            };
        }
        let selected = join_paths(view.selected());
        for one in told {
            match one {
                Told::Selected => self.emit("select", id, &[val("paths", &*selected)]),
                Told::Moved => {
                    self.emit("navigate", id, &[val("path", &*here), val("name", &*name)]);
                }
                Told::Run(job) => self.run(id, job),
                Told::Act(act, seat) => self.act(id, act, &seat),
                Told::Options => {
                    if let Some(Object::View(view)) = self.objects.get(id) {
                        let options = view.options();
                        self.emit("options", id, &options);
                    }
                }
                Told::Measure(paths, stop) => self.measure(id, paths, stop),
                Told::Open(path) => {
                    self.emit("open", id, &[val("path", path.to_string_lossy())]);
                }
            }
        }
    }

    fn emit(&mut self, kind: &'static str, id: &str, props: &[Prop]) {
        let next = self.sequences.entry(kind).or_default();
        let seq = *next;
        *next += 1;
        self.out.batch(|em| em.event(kind, seq, id, props));
    }
}

/// The icon of a file, or of a kind of files.
fn draw_icon(id: &str, props: &[Prop], page: &mut Page) {
    let size = get(props, "size").and_then(|s| s.parse().ok());
    let size: u32 = size.unwrap_or(32).clamp(8, 256);
    let path = get(props, "path").map(PathBuf::from);
    let entry = path.as_deref().and_then(Entry::of);
    let kind = get(props, "type");
    let names = match (kind, entry) {
        (None, Some(entry)) => page.icons.of(&entry),
        (kind, _) => {
            let name = path.as_deref().and_then(|p| p.file_name()?.to_str());
            let by_name = || name.and_then(byo_kit::types::by_name);
            let kind = kind.or_else(by_name).unwrap_or("application/octet-stream");
            format!("mime:{kind}")
        }
    };
    let class = get(props, "class").unwrap_or_default();
    let mut all = vec![
        val("name", names),
        val("size", size.to_string()),
        val("class", class),
    ];
    byo_kit::page::flag_if(&mut all, "hidden", has(props, "hidden"));
    page.put("icon", id, &all);
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let mut files = Files::new(SharedOut::new(io::stdout()), sender.clone());
    files.start();
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    for input in inputs {
        if matches!(input, Input::End) {
            break;
        }
        files.update(input);
    }
}

#[cfg(test)]
mod tests;
