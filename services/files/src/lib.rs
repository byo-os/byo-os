//! Shows files for everyone: `file-view`, `file-browser`, `file-dialog` and `file-icon`.
//! See `FILES.md`.
//!
//! It only knows what files are called and how large they are. What is in them is shown by
//! whoever claims `thumbnail` and `file-preview`.

mod banner;
mod book;
mod connect;
mod desk;
mod devices;
mod dialog;
mod edit;
mod facts;
mod flight;
mod folder;
mod groups;
mod layout;
mod narrow;
mod ops;
mod origin;
mod page;
mod panel;
mod peek;
mod place;
mod sources;
mod system;
mod transfer;
mod versions;
mod view;
mod work;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};

use byo::pipes::Io;
use byo::protocol::RequestKind;
use byo::{Command, Prop};
use byo_kit::formats;
use byo_kit::mirror;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::shorten;
use byo_kit::tr;

use crate::dialog::{Dialog, End, new_folder};
use crate::folder::{Entry, Folders};
use crate::ops::Job;
use crate::page::{Icons, Page};
use crate::panel::Measured;
use crate::sources::{Change, Sources, Who};
use crate::view::{Settings, Told, View, join_paths};
use crate::work::Work;
use byo_kit::props::{get, has};

/// What the main loop waits for.
enum Input {
    Commands(Vec<Command>),
    Read(PathBuf, Result<Vec<Entry>, String>),
    /// The first of what is there, if the rest takes longer
    Part(PathBuf, Vec<Entry>),
    /// Someone wants to see what fits a search. The flag is whether files have changed since.
    Search(PathBuf, bool),
    /// Something at a path isn't as it was.
    Changed(PathBuf),
    /// A folder that couldn't be read may be there by now.
    Again(PathBuf),
    /// How far something is, by its number
    Progress(u64, ops::Progress),
    Done(u64, ops::Done),
    /// How large all is that a view has selected
    Measured(String, Vec<PathBuf>, Measured),
    /// There is a copy of a file, to show what is in it.
    Copied(PathBuf),
    /// Files should have arrived in the stacks of a view by now.
    Settled(String),
    /// Sources want to know something from people.
    Questions,
    /// Nobody has to say anything to that question any more.
    Answered(u64),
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
    /// The `app-actions` that there are
    acting: HashMap<String, Vec<Prop>>,
    work: Work,
    /// The object that finds files, and what it was asked for
    finder: Option<String>,
    searches: HashMap<u64, PathBuf>,
    /// What waits for the place of an icon
    measuring: HashMap<u64, origin::Then>,
    sources: Sources,
    /// Our own dialogs, the views that they are for, and what is to be extracted to what someone
    /// chooses in them
    extracting: HashMap<String, (String, Vec<PathBuf>)>,
    sender: Sender<Input>,
    /// Whether the platform has file dialogs
    native: byo_kit::native::Native,
    /// The language and so on that everything was drawn in
    written: formats::Since,
}

/// How many files are shown at most that were found
const FOUND: &str = "300";

/// What others make that matters here
const LOOK: &str = "appearance";
const OBSERVED: [&str; 10] = [
    "screen",
    "application",
    "opener",
    "clipboard",
    "search",
    "file-source",
    "file-mount",
    "file-progress",
    "versions",
    "repository",
];

/// Whether opening an archive extracts it or goes into it
const OPEN_ARCHIVES: &str = "open-archives";

const TYPES: [&str; 4] = ["file-view", "file-browser", "file-dialog", "file-icon"];

const MESSAGES: [&str; 10] = [
    "open",
    "back",
    "forward",
    "up",
    "navigate",
    "reveal",
    "new-folder",
    "do",
    "drop",
    "focus",
];

impl Files {
    fn new(out: SharedOut, sender: Sender<Input>) -> Self {
        let sources = Sources::new(out.clone(), sender.clone());
        Self {
            icons: Icons::new(sources.clone()),
            out,
            work: Work::new(sender.clone()),
            folders: Folders::new(sender.clone(), sources.clone()),
            sources,
            extracting: HashMap::new(),
            finder: None,
            searches: HashMap::new(),
            measuring: HashMap::new(),
            sender,
            native: Default::default(),
            objects: HashMap::new(),
            numbers: HashMap::new(),
            next: 0,
            sequences: HashMap::new(),
            acting: HashMap::new(),
            written: formats::Since::now(),
        }
    }

    fn start(&self) {
        self.out.batch(|em| {
            em.claim_many(&TYPES)?;
            em.observe_many(&OBSERVED)?;

            em.observe(LOOK)?;
            em.observe(byo_kit::native::TYPE)?;
            em.observe_many(&byo_kit::linked::OBSERVED)?;
            let archives = [
                val("domain", "files"),
                val("key", OPEN_ARCHIVES),
                val("default", "extract"),
            ];
            em.upsert("setting", OPEN_ARCHIVES, &archives)?;
            for kind in ["file-view", "file-browser"] {
                for name in MESSAGES {
                    em.handle(&format!("{kind}?{name}"))?;
                }
            }
            Ok(())
        });
        formats::observe(&self.out);
    }

    /// Everything is said in another language from now on. Whoever claims types again is asked for all of them.
    fn translate(&mut self) {
        let mut page = Page::new(&mut self.icons);
        for object in self.objects.values_mut() {
            let view = match object {
                Object::View(view) => view,
                Object::Dialog(dialog) => &mut dialog.view,
                Object::Icon => continue,
            };
            // All of it is drawn soon, so this doesn't have to be sent.
            view.renew_places(&mut page);
            view.reload_all(&mut self.folders, &mut page);
        }
        drop(page);
        self.out.batch(|em| {
            em.unclaim_many(&TYPES)?;
            em.claim_many(&TYPES)
        });
    }

    #[cfg(test)]
    fn update(&mut self, input: Input) {
        self.take(input);
        self.follow();
    }

    fn take(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                let is_new = self.written.has_changed();
                commands.into_iter().for_each(|c| self.command(c));
                if is_new {
                    self.translate();
                }
            }
            Input::Changed(path) => self.folders.changed(&path),
            Input::Again(path) => self.folders.try_again(&path),
            Input::Read(path, content) => {
                if self.folders.read(&path, content) {
                    self.show_changes(&path);
                }
            }
            Input::Part(path, entries) => {
                if self.folders.read_part(&path, entries) {
                    self.show_changes(&path);
                }
            }
            Input::Copied(path) => self.each_view(|_, view, page| view.copied(&path, page)),
            Input::Settled(id) => {
                let mut page = Page::new(&mut self.icons);
                if let Some(Object::View(view)) = self.objects.get_mut(&id) {
                    view.settle(&mut page);
                }
                page.send(&self.out);
            }
            Input::Questions => {}
            Input::Answered(number) => {
                self.each_view(|_, view, page| view.answered(number, page));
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
    }

    /// Do what follows from whatever has changed.
    fn follow(&mut self) {
        self.ask_for_places();
        self.show_devices();
        self.show_versions();
        let shown = &self.objects;
        self.folders.keep(|path| {
            shown.values().any(|o| match o {
                Object::View(view) => view.shows(path),
                Object::Dialog(dialog) => dialog.view.shows(path),
                Object::Icon => false,
            })
        });
        self.sources.show(&self.folders.places());
        let questions = self.sources.questions(|question| match &question.who {
            Who::View(id) => shown.contains_key(id),
            _ => shown.values().any(|o| match o {
                Object::View(view) => view.lists(&question.place),
                _ => false,
            }),
        });
        self.each_view(|id, view, page| {
            view.ask(id, &questions, page);
            view.update_banner(page);
            view.update_branch(page);
        });
        self.tell_actions();
    }

    fn each_view(&mut self, mut f: impl FnMut(&str, &mut View, &mut Page)) {
        let mut page = Page::new(&mut self.icons);
        for (id, object) in &mut self.objects {
            if let Object::View(view) = object {
                f(id, view, &mut page);
            }
        }
        page.send(&self.out);
    }

    /// Have badges for the folders that people can change files in.
    fn show_versions(&mut self) {
        let views = self.objects.values().filter_map(|o| match o {
            Object::View(view) => Some(view),
            _ => None,
        });
        let folders = views.flat_map(|v| v.folders_with_badges()).collect();
        self.icons.versions.show(folders, &self.out);
    }

    /// What sources have, or say about it, is something else now.
    fn sources_changed(&mut self, change: Change) {
        match change {
            Change::Sources => self.mark_again(),
            Change::Places(places) => self.folders.refresh(&places),
            Change::Facts => {}
        }
        self.renew_side();
    }

    /// Archives may be something that one can go into now, or not any more.
    fn mark_again(&mut self) {
        for path in self.folders.mark_again() {
            self.show_changes(&path);
        }
    }

    /// Have files searched. They come as if they were read from a folder.
    fn search(&mut self, path: PathBuf, is_again: bool) {
        let Some((text, folder)) = folder::search_of(&path) else {
            return;
        };
        if !place::is_local(folder) {
            let error = tr!("Only folders on this computer can be searched").to_owned();
            let _ = self.sender.send(Input::Read(path, Err(error)));
            return;
        }
        let Some(finder) = &self.finder else {
            let error = tr!("Search isn’t available. The search service isn’t running.").to_owned();
            let _ = self.sender.send(Input::Read(path, Err(error)));
            return;
        };
        let next = self.sequences.entry("search").or_default();
        let seq = *next;
        *next += 1;
        let mut props = vec![
            val("text", text),
            val("in", place::text(folder)),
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
        self.icons.versions.changed(path);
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
                    view.tell_desk(&mut new);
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
        self.native.learn(&command);
        if byo_kit::device::learn_screen(&command) || self.hear_of_devices(&command) {
            return;
        }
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
                "file-states" => {
                    let files = self.icons.versions.answered(seq, &props);
                    self.each_view(|_, view, page| view.redraw_badges(&files, page));
                }
                "measure" => self.place_found(seq, &props),
                "apps" => self.answer_apps(&props),
                devices::REQUEST => self.icons.devices.answered(&props, &self.out),
                devices::ADD | devices::CONNECT => self.icons.devices.heard(seq, &props),
                kind if sources::REQUESTS.contains(&kind) => self.sources.answered(seq, props),
                _ => {}
            },
            Command::Upsert { kind, id, props } if sources::KINDS.contains(&&*kind) => {
                let change = self.sources.observe(&kind, &id, &props, false);
                self.sources_changed(change);
            }
            Command::Patch { kind, id, props } if sources::KINDS.contains(&&*kind) => {
                let change = self.sources.observe(&kind, &id, &props, true);
                self.sources_changed(change);
            }
            Command::Destroy { kind, id } if sources::KINDS.contains(&&*kind) => {
                let change = self.sources.forget(&kind, &id);
                self.sources_changed(change);
            }
            Command::Upsert { kind, id, props } if versions::KINDS.contains(&&*kind) => {
                self.icons.versions.observe(&kind, &id, &props, false);
            }
            Command::Patch { kind, id, props } if versions::KINDS.contains(&&*kind) => {
                self.icons.versions.observe(&kind, &id, &props, true);
            }
            Command::Destroy { kind, id } if versions::KINDS.contains(&&*kind) => {
                let files = self.icons.versions.forget(&kind, &id);
                self.each_view(|_, view, page| view.redraw_badges(&files, page));
            }
            Command::Upsert { kind, props, .. } if kind == LOOK => {
                if view::set_usual_size(&props) {
                    let mut page = Page::new(&mut self.icons);
                    for object in self.objects.values_mut() {
                        if let Object::View(view) = object {
                            // Nobody has chosen that, so the app doesn't have to know.
                            view.change("", &mut self.folders, &mut page, |v| {
                                v.follow_usual_size();
                            });
                        }
                    }
                    page.send(&self.out);
                }
            }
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
                let mut dialog = Dialog::new(format!("v{}", self.next), client, props);
                dialog
                    .view
                    .add_places(&page.icons.sources, &page.icons.devices);
                // Some platforms only give files to apps.
                let is_folder = get(props, "mode") == Some("folder");
                let is_there = match self.native.can("photo-picker") {
                    // It is the only way to files of others, whatever all looks like.
                    true => self.native.can("file-dialog"),
                    false => self.native.has("file-dialog"),
                };
                if is_there && !(is_folder && self.native.can("no-folder")) {
                    dialog.use_platform(props);
                }
                self.objects
                    .insert(id.to_owned(), Object::Dialog(Box::new(dialog)));
            }
            if let Some(Object::Dialog(dialog)) = self.objects.get_mut(id) {
                dialog.draw(&mut self.folders, &mut page);
            }
        } else {
            let mut settings = Settings::parse(props, kind == "file-browser");
            let path = settings.path.take();
            settings.path = path.map(|p| page.icons.devices.translated(p));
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
                let mut view = View::new(format!("v{}", self.next), settings);
                view.add_places(&page.icons.sources, &page.icons.devices);
                self.objects
                    .insert(id.to_owned(), Object::View(Box::new(view)));
            }
            if let Some(Object::View(view)) = self.objects.get_mut(id) {
                view.place(props);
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
        // Everything is measured from where lines begin.
        let props = &*mirror::event(props);
        let local = id.split_once(':').map_or(id, |(_, local)| local);
        if local.starts_with("job") {
            self.task_event(kind, local);
            return vec![val("handled", "true")];
        }
        if local.starts_with("share") {
            if matches!(kind, "done" | "close") {
                self.out.batch(|em| em.destroy("share", local));
            }
            return vec![val("handled", "true")];
        }
        if local.starts_with(devices::FAILED) {
            self.out.batch(|em| em.destroy("alert", local));
            return vec![val("handled", "true")];
        }
        if local == OPEN_ARCHIVES {
            self.folders.browses = get(props, "value") == Some("browse");
            self.mark_again();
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
                "dragover" => self.dragged_over(&object, local, props),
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
        if kind == "pointerdown" && (local.ends_with("-trail0") || self.is_tile_pressed(local)) {
            // It has to know when that is dragged, also next to it.
            answer.push(val("capture", "true"));
        }
        answer
    }

    /// Whether something on the desktop is pressed, which may be dragged then
    fn is_tile_pressed(&self, id: &str) -> bool {
        let number = id.strip_prefix('v').and_then(|i| i.split_once('-'));
        let object = number.and_then(|(n, _)| self.numbers.get(&n.parse().ok()?));
        match object.and_then(|o| self.objects.get(o)) {
            Some(Object::View(view)) => view.is_tile_pressed(),
            _ => false,
        }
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
        if kind == "press" && part.ends_with("-note-again") {
            return self.try_again(&object, part);
        }
        if kind == "press" && part.ends_with("-note-cancel") {
            return self.stop_trying(&object, part);
        }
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
                    Some(end) if self.is_own_dialog(&object) => {
                        self.end_dialog(&object, &end);
                    }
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
        let path = path.map(|p| self.icons.devices.translated(p));
        if kind == "open" {
            return self.open_path(id, path.unwrap_or_default(), seat);
        }
        if kind == "drop" {
            return self.drop_here(id, props);
        }
        if kind == "new-folder" && !place::is_local(view.here()) {
            let job = Job::Folder(view.here().to_owned());
            return self.run(id, job);
        }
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
                let name = get(props, "name").unwrap_or_default();
                let Some((key, mods)) = edit::keys_of(name) else {
                    // These have no keys.
                    let mut told = Vec::new();
                    let is_right = matches!(name, "open" | "share" | "versions" | "changes")
                        || ["stack-", "by-"].iter().any(|s| name.starts_with(s))
                        || edit::ARCHIVES.contains(&name) && view.settings.is_editable;
                    if is_right {
                        view.choose_item(name, seat, folders, &mut page, &mut told);
                    }
                    view.finish(&before, &mut page, &mut told);
                    page.send(&self.out);
                    return self.tell(id, told);
                };
                let mut all = vec![val("key", key)];
                all.extend(mods.iter().map(|m| byo_kit::out::flag(m)));
                let mut told = Vec::new();
                view.key(&all, seat, folders, &mut page, &mut told);
                told
            }
            ("new-folder", _) => {
                match new_folder(
                    view.here(),
                    get(props, "name").unwrap_or(tr!("Untitled Folder")),
                ) {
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
        let here = place::text(view.here());
        let mut name = view::name_of(view.here());
        let root = place::root_of(view.here());
        if let Some(root) = root.filter(|r| r != view.here()) {
            name = format!("{name} – {}", view::name_of(&root));
        }
        if let Some((text, _)) = view.search() {
            name = match text.trim() {
                // Translators: {name} is the folder in which one searches
                "" => tr!("Search “{name}”", name),
                // Translators: what was searched for, and the name of the folder
                text => tr!("“{text}” in {name}", text = shorten(text, 40), name),
            };
        }
        let selected = join_paths(view.selected());
        let share = view.settings.toolbar.is_some().then(|| {
            let props = [match view.can_share() {
                true => Prop::remove("disabled"),
                false => byo_kit::out::flag("disabled"),
            }];
            (format!("{}-act-share", view.prefix), props)
        });
        for one in told {
            match one {
                Told::Selected => {
                    if let Some((button, props)) = &share {
                        self.out.batch(|em| em.patch("button", button, props));
                    }
                    self.emit("select", id, &[val("paths", &*selected)]);
                }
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
                Told::Own(name, seat) => {
                    let seat = (!seat.is_empty()).then(|| val("seat", seat));
                    let props: Vec<_> = std::iter::once(val("name", name)).chain(seat).collect();
                    self.emit("do", id, &props);
                }
                Told::Measure(paths, stop) => self.measure(id, paths, stop),
                Told::Settle => {
                    let (sender, id) = (self.sender.clone(), id.to_owned());
                    std::thread::spawn(move || {
                        std::thread::sleep(desk::SETTLE);
                        let _ = sender.send(Input::Settled(id));
                    });
                }
                Told::Tab(path) => {
                    let props = [
                        val("path", place::text(&path)),
                        val("name", view::name_of(&path)),
                    ];
                    self.emit("new-tab", id, &props);
                }
                Told::Open(path) => self.open(id, path),
            }
        }
    }

    /// Someone opens a file. What is in an archive is for us, everything else for the app.
    fn open(&mut self, id: &str, path: PathBuf) {
        let Some(Object::View(view)) = self.objects.get(id) else {
            return;
        };
        let Settings {
            is_editable,
            is_desktop,
            ..
        } = view.settings;
        if !place::is_local(&path) {
            let to = view.entry_of(&path).and_then(|e| view.leads_to(e));
            return match to {
                Some(to) => self.go(id, to, ""),
                None => self.fetch_to_open(id, path),
            };
        }
        let mount = Entry::of(&path).and_then(|e| self.sources.mount_for(e.kind, &path));
        // Whoever opens it from the desktop gets another window for what is in it.
        let is_ours = is_editable && !(is_desktop && self.folders.browses);
        match mount.filter(|_| is_ours) {
            Some(mount) => self.open_archive(id, path, mount, ""),
            None => {
                let icon = view.icon_of(&path);
                let then = origin::Then::Open(id.to_owned(), path);
                self.icons.questions.push((icon, then));
            }
        }
    }

    /// The app wants something opened in a view.
    fn open_path(&mut self, id: &str, path: PathBuf, seat: &str) {
        if !place::is_local(&path) || path.is_dir() {
            return self.go(id, path, seat);
        }
        let mount = Entry::of(&path).and_then(|e| self.sources.mount_for(e.kind, &path));
        match mount {
            Some(mount) => self.open_archive(id, path, mount, seat),
            None => {
                let name = place::name_of(&path);
                self.complain(id, tr!("“{name}” can’t be opened", name));
            }
        }
    }

    fn open_archive(&mut self, id: &str, file: PathBuf, mount: PathBuf, seat: &str) {
        // Nobody wants new files in the trash.
        match self.folders.browses || ops::is_in_trash(&file) {
            true => self.go(id, mount, seat),
            false => self.run(id, Job::Extract(vec![file], None)),
        }
    }

    fn go(&mut self, id: &str, path: PathBuf, seat: &str) {
        let Some(Object::View(view)) = self.objects.get_mut(id) else {
            return;
        };
        let mut page = Page::new(&mut self.icons);
        let before = view.options();
        let mut told = view.change(seat, &mut self.folders, &mut page, |v| v.navigate(path));
        view.finish(&before, &mut page, &mut told);
        page.send(&self.out);
        self.tell(id, told);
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

/// Until the input ends
pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let mut files = Files::new(SharedOut::new(io.output), sender.clone());
    files.start();
    std::thread::spawn(sources::clean_up);
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)));
        });
        let _ = sender.send(Input::End);
    });
    'all: while let Ok(first) = inputs.recv() {
        // A file that is written says so many times, and all that follows from it only has to be done once.
        let mut changed = std::collections::HashSet::new();
        for input in std::iter::once(first).chain(inputs.try_iter().take(500)) {
            match input {
                Input::End => break 'all,
                Input::Changed(path) if !changed.insert(path.clone()) => {}
                input => files.take(input),
            }
        }
        files.follow();
    }
    sources::remove_own_copies();
    0
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod sources_tests;

#[cfg(test)]
mod devices_tests;
