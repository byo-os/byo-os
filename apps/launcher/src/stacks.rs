//! Folders in the dock, and dropping files on it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use byo::{Prop, byo_write};
use byo_kit::found::{self, Hit};
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, place_in};
use byo_kit::uri;

use crate::reorder::TYPE;
use crate::{Found, Launcher, draw, text, write};

/// How long something is held over a folder until that opens
const HOLD: Duration = Duration::from_millis(600);

/// How many of each kind there are besides files
const EACH: usize = 3;
/// And of all kinds
const MOST_THINGS: usize = 12;

/// The longest list of files, in bytes
const MOST: u64 = 1 << 20;

const FILES: &str = "text/uri-list";

impl Launcher {
    pub fn close_stack(&mut self) {
        if self.stack.take().is_some() {
            self.out.batch(|em| em.destroy("view", "stack"));
        }
    }

    pub fn open_stack(&mut self, at: usize, along: f64) {
        self.close_stack();
        let Some(path) = self.stacks.get(at) else {
            return;
        };
        let mut page = Page::new(());
        let side = self.place.side;
        let length = if side.is_level() {
            self.width
        } else {
            self.height
        };
        let mut order = vec![self.panel_order()];
        order.extend(self.place.on.prop());
        let side = (side, self.place.space());
        draw::open_stack(path, along, length, side, order, &mut page);
        page.send(&self.out);
        self.stack = Some(at);
    }

    /// Open a file or folder with the app that is there for it. `from` is where its icon is, which the window
    /// comes out of. Without it, that is what was pressed.
    pub fn open_file(&mut self, path: &Path, seat: Option<&str>, from: Option<&str>) {
        let opener = self.tree.objects_of_type("opener").pop();
        let Some(opener) = opener.map(|o| o.id.clone()) else {
            return;
        };
        let seq = self.seq("open");
        let mut props = vec![val("paths", path.to_string_lossy())];
        props.extend(seat.map(|s| val("seat", s)));
        let from = from.map(str::to_owned).or_else(|| self.pressed.clone());
        props.extend(from.map(|f| val("from", f)));
        props.extend(self.asked_here());
        self.out
            .batch(|em| em.request("open", seq, &opener, &props));
    }

    /// Open a file that was found, once it is known where its icon is. That is gone afterwards.
    pub fn open_found(&mut self, path: &Path, seat: Option<&str>) {
        let is_it = |f: &Found| matches!(f, Found::File(p, _) if p == path);
        let Some(at) = self.found().iter().position(is_it) else {
            self.open(false, seat);
            return self.open_file(path, seat, None);
        };
        let seq = self.seq("measure");
        self.opening = Some((seq, path.to_owned(), seat.map(str::to_owned)));
        let icon = format!("result-{at}-icon");
        self.out
            .batch(|em| em.request("measure", seq, &icon, &[] as &[Prop]));
    }

    /// `.measure`
    pub fn icon_measured(&mut self, seq: u64, props: &[Prop]) {
        if let Some((_, path, seat)) = self.opening.take_if(|(s, ..)| *s == seq) {
            self.open(false, seat.as_deref());
            self.open_file(&path, seat.as_deref(), place_in(props).as_deref());
        }
    }

    /// Ask for files that fit what someone types. They come later.
    pub fn find_files(&mut self) {
        let text = self.query.trim().to_owned();
        self.asked_more = None;
        if text.chars().count() < 2 {
            self.asked = None;
            self.things.clear();
            return self.files_found.clear();
        }
        // Everything, or only files if there isn't that
        let search = self.tree.objects_of_type("search-all").pop();
        let is_all = search.is_some();
        let search = search.or_else(|| self.tree.objects_of_type("search").pop());
        let Some(search) = search.map(|s| s.id.clone()) else {
            return;
        };
        let seq = self.seq("search");
        self.asked = Some(seq);
        let limit = if is_all { "40" } else { "8" };
        let props = [
            val("text", text),
            val("limit", limit),
            val("for", "launcher"),
        ];
        self.out
            .batch(|em| em.request("search", seq, &search, &props));
    }

    pub fn take_found(&mut self, seq: u64, props: &[Prop]) {
        if self.asked != Some(seq) {
            return;
        }
        self.things.clear();
        if get(props, "paths").is_none() {
            self.files_found.clear();
            return self.add_things(props);
        }
        let mut snippets = get(props, "snippets").unwrap_or_default().split('\n');
        let paths = get(props, "paths").unwrap_or_default().lines();
        let paths = paths.map(|p| (p.into(), snippets.next().unwrap_or_default().to_owned()));
        self.files_found = paths.collect();
    }

    pub fn take_more(&mut self, seq: u64, props: &[Prop]) {
        if self.asked_more.take_if(|s| *s == seq).is_some() {
            self.add_things(props);
        }
    }

    /// Those of a kind are together, and new ones come after them, so little moves below the pointer.
    fn add_things(&mut self, props: &[Prop]) {
        for thing in found::read(props) {
            let is_file = !thing.path.is_empty();
            if is_file {
                let path = PathBuf::from(&thing.path);
                if self.files_found.iter().all(|(p, _)| *p != path) {
                    self.files_found.push((path, thing.snippet));
                }
                continue;
            }
            let of_kind = self
                .things
                .iter()
                .filter(|t| t.order() == thing.order())
                .count();
            if of_kind < EACH && self.things.len() < MOST_THINGS && !self.things.contains(&thing) {
                self.things.push(thing);
            }
        }
        self.things.sort_by_key(Hit::order);
        let search = self
            .tree
            .objects_of_type("search-all")
            .pop()
            .map(|s| s.id.clone());
        if let (Some(token), Some(search)) = (found::more(props), search) {
            let seq = self.seq("more");
            self.asked_more = Some(seq);
            (self.out).batch(|em| em.request("more", seq, &search, &[val("token", token)]));
        }
    }

    /// What someone chooses comes first the next time.
    pub fn note_used(&self, found: &Found) {
        let props = match found {
            Found::File(path, _) => vec![
                val("path", path.to_string_lossy()),
                val("text", self.query.trim()),
            ],
            Found::Thing(thing) => thing.used(self.query.trim()),
            _ => return,
        };
        if let Some(search) = self.tree.objects_of_type("search-all").pop() {
            self.out.batch(|em| em.message("used", &search.id, &props));
        }
    }

    pub fn open_thing(&mut self, thing: &Hit, seat: Option<&str>) {
        if !thing.place.is_empty() {
            return self.open_file(Path::new(&thing.place), seat, None);
        }
        // Only the app that it is from gets the address, as anyone could have one that others open.
        let Some(app) = self.app(&thing.app).map(|a| a.id.clone()) else {
            return;
        };
        let seq = self.seq("launch");
        let mut props = vec![val("url", thing.uri.as_str())];
        props.extend(self.pressed.as_ref().map(|from| val("from", from.as_str())));
        props.extend(self.asked_here());
        props.extend(seat.map(|s| val("seat", s)));
        self.out.batch(|em| em.request("launch", seq, &app, &props));
    }

    /// All that one can do with the computer. Whoever has that menu does it, too, so it is the same everywhere.
    pub fn open_system_menu(&mut self, at: &str, seat: Option<&str>) {
        let Some(system) = self.system() else {
            return;
        };
        let menu = byo_kit::bar::whole(text(system, "menu"), system);
        let mut props = vec![val("menu", menu), val("at", at)];
        props.extend(seat.map(|s| val("seat", s)));
        self.out.batch(|em| em.upsert("popup", "menu", &props));
        self.menu = Some((String::new(), Vec::new()));
    }

    pub fn choose_system(&mut self, name: &str, seat: Option<&str>) {
        let Some(menu) = self.system().map(|m| m.id.clone()) else {
            return;
        };
        self.open(false, seat);
        let mut props = vec![val("name", name)];
        props.extend(seat.map(|s| val("seat", s)));
        props.extend(self.pressed.clone().map(|from| val("from", from)));
        self.out.batch(|em| em.message("choose", &menu, &props));
    }

    pub fn save_stacks(&self) {
        if let Some(files) = &self.files {
            let lines = self.stacks.iter().map(|p| format!("{}\n", p.display()));
            write(&files.stacks, &lines.collect::<String>());
        }
    }

    /// Something is dragged over the dock. Apps open files, folders open to show what is in them,
    /// and a folder that is dropped anywhere else stays in the dock.
    pub fn drag_event(&mut self, kind: &str, seq: u64, view: &str, props: &[Prop]) {
        let types = get(props, "types").unwrap_or_default();
        let has_files = types.split(',').any(|t| t.trim() == FILES);
        let number = view.rsplit_once('-').and_then(|(_, n)| n.parse().ok());
        let app = number.filter(|_| view.starts_with("app-"));
        let app = app.and_then(|n: usize| self.numbers.get(n)).cloned();
        let takes = match &app {
            // Those that aren't installed can't be asked to open something.
            Some(app) => (self.app(app)).is_some_and(|a| !text(a, "types").is_empty()),
            None => matches!(view, "glass" | "tasks"),
        };
        let is_taken = has_files && takes;
        let answer = match (kind, is_taken) {
            ("dragover", true) => " handled=true action=copy",
            ("dragover", false) => " handled=false",
            _ => "",
        };
        let answer = format!("!ack {kind} {seq}{answer}");
        self.out.batch(|em| em.raw(answer.as_bytes()));
        match kind {
            "dragover" => {
                self.preview.cancel();
                let stack = number.filter(|_| view.starts_with("stack-"));
                let since = match &self.held {
                    Some((held, since)) if held == view => *since,
                    _ => {
                        let now = Instant::now();
                        // It bubbles, and only the first of them is what is below the pointer.
                        if !matches!(view, "glass" | "tasks") {
                            self.held = Some((view.to_owned(), now));
                        }
                        now
                    }
                };
                if let Some(at) = stack.filter(|_| has_files && since.elapsed() >= HOLD)
                    && self.stack != Some(at)
                {
                    self.open_stack(at, self.along(props));
                }
                if since.elapsed() >= HOLD && !types.contains(TYPE) {
                    // To drop something in that window
                    self.raise_task(view, get(props, "seat"));
                }
            }
            "drop" if is_taken => {
                self.held = None;
                let Some(drag) = get(props, "drag").map(str::to_owned) else {
                    return;
                };
                let seq = self.seq("paste");
                self.out
                    .batch(|em| byo_write!(em, ?paste {seq} {drag.as_str()} type={FILES}));
                let seat = get(props, "seat").map(str::to_owned);
                let to = app.unwrap_or_default();
                self.dropped.insert(seq, (drag, to, seat));
            }
            _ => self.held = None,
        }
    }

    /// The files that were dropped on an app, or on the dock itself
    pub fn take_dropped(&mut self, seq: u64, props: &[Prop]) {
        let Some((drag, app, seat)) = self.dropped.remove(&seq) else {
            return;
        };
        let list = match (get(props, "text"), get(props, "path")) {
            (Some(text), _) => text.to_owned(),
            (_, Some(path)) => match byo::memory::read(path, MOST) {
                Ok(data) => String::from_utf8_lossy(&data).into_owned(),
                Err(e) => {
                    tracing::warn!("can't read what was dropped: {e}");
                    String::new()
                }
            },
            _ => String::new(),
        };
        let paths = uri::to_paths(&list);
        let done = [val("action", "copy")];
        let done = if paths.is_empty() { &[][..] } else { &done };
        self.out.batch(|em| em.message("dropped", &drag, done));
        if app.is_empty() {
            let is_new = |p: &PathBuf| p.is_dir() && !self.stacks.contains(p);
            let new: Vec<PathBuf> = paths.into_iter().filter(is_new).collect();
            if !new.is_empty() {
                // The trash stays at the end.
                let trash = byo_kit::folders::trash_files();
                let at = self.stacks.iter().position(|p| *p == trash);
                let at = at.unwrap_or(self.stacks.len());
                self.stacks.splice(at..at, new);
                self.save_stacks();
            }
            return;
        }
        let Some(target) = self.app(&app).map(|a| a.id.clone()) else {
            return;
        };
        let paths: Vec<_> = paths.iter().map(|p| p.to_string_lossy()).collect();
        if paths.is_empty() {
            return;
        }
        let seq = self.seq("launch");
        let mut props = vec![val("paths", paths.join("\n"))];
        props.extend(seat.map(|s| val("seat", s)));
        self.out
            .batch(|em| em.request("launch", seq, &target, &props));
    }
}
