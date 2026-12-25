//! Shows files for everyone: `file-view`, `file-browser`, `file-dialog` and `file-icon`.
//! See `FILES.md`.
//!
//! It only knows what files are called and how large they are. What is in them is shown by
//! whoever claims `thumbnail` and `file-preview`.

mod dialog;
mod folder;
mod page;
mod view;

use std::collections::HashMap;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};

use byo::parser::parse;
use byo::protocol::RequestKind;
use byo::scanner::{Handler, Scanner};
use byo::{Command, Prop};
use byo_icons::out::{SharedOut, val};

use crate::dialog::{Dialog, End, new_folder};
use crate::folder::{Entry, Folders};
use crate::page::{Icons, Page};
use crate::view::{Settings, Told, View, get, has, join_paths};

/// What the main loop waits for.
enum Input {
    Commands(Vec<Command>),
    Read(PathBuf, Result<Vec<Entry>, String>),
    /// Something at a path isn't as it was.
    Changed(PathBuf),
    End,
}

/// Something that an app has made.
enum Object {
    View(Box<View>),
    Dialog(Box<Dialog>),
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
}

const TYPES: [&str; 4] = ["file-view", "file-browser", "file-dialog", "file-icon"];

const MESSAGES: [&str; 7] = [
    "back",
    "forward",
    "up",
    "navigate",
    "reveal",
    "new-folder",
    "focus",
];

impl Files {
    fn new(out: SharedOut, sender: Sender<Input>) -> Self {
        Self {
            icons: Icons::new(out.clone()),
            out,
            folders: Folders::new(sender),
            objects: HashMap::new(),
            numbers: HashMap::new(),
            next: 0,
            sequences: HashMap::new(),
        }
    }

    fn start(&self) {
        self.out.batch(|em| {
            em.claim_many(&TYPES)?;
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

    fn show_changes(&mut self, path: &std::path::Path) {
        let mut told = Vec::new();
        for (id, object) in &mut self.objects {
            let mut page = Page::new(&mut self.icons);
            match object {
                Object::View(view) => {
                    if view.changed(path, &mut self.folders, &mut page) {
                        told.push(id.clone());
                    }
                }
                Object::Dialog(dialog) => {
                    if dialog.view.changed(path, &mut self.folders, &mut page) {
                        dialog.told(vec![Told::Selected], &mut page);
                    }
                }
                Object::Icon => {}
            }
            page.send();
        }
        for id in told {
            self.tell(&id, vec![Told::Selected]);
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
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => self.message(kind.as_str(), &target, &props),
            Command::Destroy { id, .. } => {
                if self.objects.remove(id.as_ref()).is_some() {
                    self.numbers.retain(|_, object| **object != *id);
                }
            }
            _ => {}
        }
    }

    fn expand(&mut self, seq: u64, id: &str, props: &[Prop]) {
        let kind = get(props, "kind").unwrap_or_default().to_owned();
        let mut page = Page::new(&mut self.icons);
        if kind == "file-icon" {
            self.objects.insert(id.to_owned(), Object::Icon);
            self.next += 1;
            draw_icon(&format!("i{}", self.next), props, &mut page);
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
            let settings = Settings::parse(props, kind == "file-browser");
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
                view.draw(&mut self.folders, &mut page);
            }
        }
        // The icons in it were uploaded already.
        let commands = std::mem::take(&mut page.commands);
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&commands)));
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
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
                page.send();
                self.tell(&object, told);
                handled
            }
            Some(Object::Dialog(dialog)) => {
                let (handled, end) = dialog.event(kind, part, props, folders, &mut page);
                page.send();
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
        let Some(Object::View(view)) = self.objects.get_mut(id) else {
            return;
        };
        let seat = get(props, "seat").unwrap_or_default();
        let path = get(props, "path").map(PathBuf::from);
        let folders = &mut self.folders;
        let mut page = Page::new(&mut self.icons);
        let told = match (kind, path) {
            ("focus", _) => {
                view.focus(seat, &mut page);
                Vec::new()
            }
            ("back", _) => view.change(seat, folders, &mut page, View::back),
            ("forward", _) => view.change(seat, folders, &mut page, View::forward),
            ("up", _) => view.change(seat, folders, &mut page, View::up),
            ("navigate", Some(p)) => view.change(seat, folders, &mut page, |v| v.navigate(p)),
            ("reveal", Some(p)) => view.change(seat, folders, &mut page, |v| v.reveal(p)),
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
        page.send();
        self.tell(id, told);
    }

    /// Tell the app that made a view what has happened in it.
    fn tell(&mut self, id: &str, told: Vec<Told>) {
        let Some(Object::View(view)) = self.objects.get(id) else {
            return;
        };
        let here = view.here().to_string_lossy().into_owned();
        let selected = join_paths(view.selected());
        for one in told {
            match one {
                Told::Selected => self.emit("select", id, &[val("paths", &*selected)]),
                Told::Moved => self.emit("navigate", id, &[val("path", &*here)]),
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
    let icon = match (kind, entry) {
        (None, Some(entry)) => page.icons.of(&entry, size),
        (kind, _) => {
            let name = path.as_deref().and_then(|p| p.file_name()?.to_str());
            let by_name = || name.and_then(byo_icons::types::by_name);
            let kind = kind.or_else(by_name).unwrap_or("application/octet-stream");
            page.icons.named(&byo_icons::types::icons_of(kind), size)
        }
    };
    let class = format!("shrink-0 {}", get(props, "class").unwrap_or_default());
    let mut all = vec![
        val("width", size.to_string()),
        val("height", size.to_string()),
        val("class", class),
        icon,
    ];
    page::flag_if(&mut all, "hidden", has(props, "hidden"));
    page.put("view", id, &all);
}

struct Commands(Sender<Input>);

impl Handler for Commands {
    fn on_byo(&mut self, payload: &[u8]) {
        let commands = std::str::from_utf8(payload)
            .map_err(|e| e.to_string())
            .and_then(|p| parse(p).map_err(|e| e.to_string()));
        match commands {
            // Nobody listens any more if everything ends.
            Ok(commands) => drop(self.0.send(Input::Commands(commands))),
            Err(e) => tracing::warn!("can't parse: {e}"),
        }
    }
}

fn read(sender: Sender<Input>) {
    let mut scanner = Scanner::new();
    let mut commands = Commands(sender.clone());
    let mut buffer = vec![0; 65536];
    loop {
        match io::stdin().read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => scanner.feed(&buffer[..count], &mut commands),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                tracing::error!("can't read stdin: {e}");
                break;
            }
        }
    }
    let _ = sender.send(Input::End);
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let mut files = Files::new(SharedOut::new(io::stdout()), sender.clone());
    files.start();
    std::thread::spawn(move || read(sender));
    for input in inputs {
        if matches!(input, Input::End) {
            break;
        }
        files.update(input);
    }
}

#[cfg(test)]
mod tests;
