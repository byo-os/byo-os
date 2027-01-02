//! Reports about problems and crashes, and suggestions.
//!
//! A report is only text, which people see and can change before it goes anywhere. This program sends nothing: it
//! opens a page of GitHub that has the text in it, or saves a file. See `FEEDBACK.md`.

mod draw;
mod facts;
mod report;
mod save;
mod scrub;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::pipes::Io;
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::tr;

use facts::Facts;
use report::{Kind, Report};

const APP: &str = "org.byo.Feedback";
const SESSION: &str = "orchestrator:session";

/// What it is about if it isn't an app
const DESKTOP: &str = "desktop";
const DESKTOP_NAME: &str = "BYO/OS";

/// No program keeps more of what it wrote.
const MOST_LOG: usize = 1 << 20;

enum Input {
    Commands(Vec<Command>),
    Facts(Facts),
    /// The window with this number has saved its report, or why it couldn't.
    /// With how often the form had changed when that began
    Saved(u32, u64, Result<PathBuf, String>),
    End,
}

/// What was asked for, and for which window
enum Asked {
    Log(u32),
    Reopen(u32),
    /// With how often the form had changed
    Website(u32, u64),
}

/// What is in a field, and what we have put there last
#[derive(Debug, Clone, Default)]
struct Text {
    value: String,
    given: String,
}

impl Text {
    fn give(&mut self, text: String) {
        self.value.clone_from(&text);
        self.given = text;
    }

    /// Someone has typed in it.
    fn is_changed(&self) -> bool {
        self.value != self.given
    }
}

/// A window
struct Form {
    kind: Kind,
    /// The ID of a `crash` object without the client
    crash: Option<String>,
    /// How that ended
    reason: String,
    is_service: bool,
    is_reopened: bool,
    /// The ID of an `application` without the client, or [`DESKTOP`]. Empty if nobody knows which one has crashed.
    app: String,
    name: String,
    title: Text,
    text: Text,
    details: Text,
    /// What the program wrote before it crashed
    log: Vec<u8>,
    is_loading: bool,
    /// It isn't known yet what computer this is.
    needs_facts: bool,
    picture: Option<PathBuf>,
    /// What there is to say about the last thing that someone did
    note: String,
    /// It was saved or opened as it is now.
    is_kept: bool,
    /// How often something was changed
    changes: u64,
    drawn: draw::Drawn,
}

impl Form {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            crash: None,
            reason: String::new(),
            is_service: false,
            is_reopened: false,
            app: String::new(),
            name: String::new(),
            title: Text::default(),
            text: Text::default(),
            details: Text::default(),
            log: Vec::new(),
            is_loading: false,
            needs_facts: true,
            picture: None,
            note: String::new(),
            is_kept: false,
            changes: 0,
            drawn: draw::Drawn::default(),
        }
    }

    /// There will be details in a moment.
    fn is_waiting(&self) -> bool {
        self.is_loading || self.needs_facts
    }

    fn has_title(&self) -> bool {
        !self.title.value.trim().is_empty()
    }

    fn can_reopen(&self) -> bool {
        self.kind == Kind::Crash && !self.app.is_empty()
    }

    /// Someone would lose something if it was gone.
    fn is_unsaved(&self) -> bool {
        let mut fields = [&self.title, &self.text, &self.details].into_iter();
        !self.is_kept && (fields.any(Text::is_changed) || self.picture.is_some())
    }

    fn report(&self) -> Report {
        Report {
            kind: self.kind,
            about: self.name.clone(),
            title: self.title.value.clone(),
            text: self.text.value.clone(),
            details: self.details.value.clone(),
        }
    }

    /// Put together what we know, unless someone has changed it already.
    fn collect(&mut self, facts: Option<&Facts>) {
        self.needs_facts = facts.is_none();
        let Some(facts) = facts.filter(|_| !self.is_loading && !self.details.is_changed()) else {
            return;
        };
        let mut lines = vec![facts.version.clone()];
        if self.kind != Kind::Suggestion {
            lines.extend(facts.computer.iter().cloned());
        }
        if !self.reason.is_empty() {
            lines.push(format!("Ended with: {}", facts.names.clean(&self.reason)));
        }
        let log = facts.names.clean(&scrub::plain(&self.log));
        let log = report::pick(&log, report::LOG);
        if !log.is_empty() {
            lines.push(format!("\nLast messages:\n{log}"));
        }
        self.details.give(lines.join("\n"));
    }
}

/// What an address such as `byo-feedback:crash19?app=byo-notes` is about
#[derive(Debug, Default, PartialEq)]
struct Wanted {
    crash: Option<String>,
    app: Option<String>,
}

impl Wanted {
    fn read(url: &str) -> Option<Self> {
        let rest = url.strip_prefix("byo-feedback:")?;
        let (what, query) = rest.split_once('?').unwrap_or((rest, ""));
        let is_number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
        let is_crash = what.strip_prefix("crash").is_some_and(is_number);
        let is_id = |id: &str| {
            let is_part = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
            !id.is_empty() && id.bytes().all(is_part)
        };
        let mut query = query.split('&').filter_map(|p| p.strip_prefix("app="));
        Some(Self {
            crash: is_crash.then(|| what.to_owned()),
            app: query.next().filter(|id| is_id(id)).map(str::to_owned),
        })
    }
}

struct App {
    out: SharedOut,
    inputs: Sender<Input>,
    /// Applications and crashes
    tree: ObjectTree,
    facts: Option<Facts>,
    forms: BTreeMap<u32, Form>,
    /// How many windows there were
    count: u32,
    /// What opens websites
    opener: Option<String>,
    asked: HashMap<u64, Asked>,
    next: u64,
    /// How many reports are being written into files
    saving: usize,
}

impl App {
    fn new(out: SharedOut, inputs: Sender<Input>) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["crash", "application", "opener"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        Self {
            out,
            inputs,
            tree: ObjectTree::new(),
            facts: None,
            forms: BTreeMap::new(),
            count: 0,
            opener: None,
            asked: HashMap::new(),
            next: 0,
            saving: 0,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop], asked: Asked) {
        self.next += 1;
        self.asked.insert(self.next, asked);
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    // -- Windows ----------------------------------------------------------------

    fn open(&mut self, wanted: Wanted) {
        let same = |f: &Form| wanted.crash.is_some() && f.crash == wanted.crash;
        if let Some((n, _)) = self.forms.iter().find(|(_, f)| same(f)) {
            let window = format!("w-{n}");
            return self.page(|page| page.message("activate", &window, &[]));
        }
        let kind = match wanted.crash {
            Some(_) => Kind::Crash,
            None => Kind::Problem,
        };
        let mut form = Form::new(kind);
        form.app = wanted.app.unwrap_or_else(|| match kind {
            Kind::Crash => String::new(),
            _ => DESKTOP.to_owned(),
        });
        form.crash = wanted.crash;
        self.count += 1;
        let n = self.count;
        self.page(|page| draw::window(n, kind, page));
        form.is_loading = form.crash.is_some();
        self.forms.insert(n, form);
        self.load(n, 0);
        self.learn(n);
    }

    /// Ask what the program wrote before it crashed, from that place on.
    fn load(&mut self, n: u32, from: u64) {
        let crash = self.forms.get(&n).and_then(|f| f.crash.clone());
        if let Some(crash) = crash {
            let props = [
                val("process", format!("orchestrator:{crash}")),
                val("from", from.to_string()),
            ];
            self.ask("output", SESSION, &props, Asked::Log(n));
        }
    }

    /// See what is known about the crash and the app by now.
    fn learn(&mut self, n: u32) {
        let Some(form) = self.forms.get_mut(&n) else {
            return;
        };
        let mut service = "";
        if let Some(crash) = &form.crash
            && let Some(object) = self.tree.get(&format!("orchestrator:{crash}"))
        {
            text(object, "reason").clone_into(&mut form.reason);
            form.is_service = is(object, "service");
            let process = text(object, "process");
            service = process.rsplit(':').next().unwrap_or_default();
        }
        let object = self.tree.get(&format!("apps:{}", form.app));
        let name = object.map(|o| text(o, "name")).filter(|n| !n.is_empty());
        form.name = match (name, form.app.as_str()) {
            (Some(name), _) => name.to_owned(),
            (None, "") if !service.is_empty() => service.to_owned(),
            (None, "" | DESKTOP) => DESKTOP_NAME.to_owned(),
            (None, app) => app.to_owned(),
        };
        if form.kind == Kind::Crash && !form.title.is_changed() {
            // Not translated, as it is a part of the report
            form.title.give(format!("{} quit unexpectedly", form.name));
        }
        form.collect(self.facts.as_ref());
        self.draw(n);
    }

    fn learn_all(&mut self) {
        let all: Vec<u32> = self.forms.keys().copied().collect();
        all.into_iter().for_each(|n| self.learn(n));
    }

    /// What a report can be about: our own apps
    fn apps(&self) -> String {
        let apps = self.tree.objects_of_type("application").into_iter();
        let apps = apps.filter(|a| !is(a, "hidden")).filter_map(|a| {
            let id =
                a.id.strip_prefix("apps:")
                    .filter(|i| i.starts_with("byo-"))?;
            let name = text(a, "name").replace('\n', " ");
            (!name.is_empty()).then(|| (name.to_lowercase(), format!("{id}={name}")))
        });
        let mut apps: Vec<_> = apps.collect();
        apps.sort();
        let first = format!("{DESKTOP}={DESKTOP_NAME}");
        let apps = apps.into_iter().map(|(_, option)| option);
        let all: Vec<String> = std::iter::once(first).chain(apps).collect();
        all.join("\n")
    }

    fn draw(&mut self, n: u32) {
        let apps = self.apps();
        let Some(form) = self.forms.get_mut(&n) else {
            return;
        };
        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut form.drawn);
        drawn.update(n, form, &apps, &mut page);
        form.drawn = drawn;
        page.send(&self.out);
    }

    /// Close it, or ask first if something would be lost.
    fn close(&mut self, n: u32) {
        if self.forms.get(&n).is_some_and(Form::is_unsaved) {
            return self.page(|page| {
                Alert::new(tr!("Discard this report?"))
                    .text(tr!("Your changes will be lost."))
                    .danger("discard", tr!("Discard"))
                    .cancel()
                    .parent(&format!("w-{n}"))
                    .put(&format!("discard-{n}"), page);
            });
        }
        self.remove(n);
    }

    fn remove(&mut self, n: u32) {
        if self.forms.remove(&n).is_some() {
            self.page(|page| {
                page.remove("menu", &format!("bar-{n}"));
                page.remove("app-window", &format!("w-{n}"));
            });
        }
    }

    fn tell(&mut self, n: u32, note: &str) {
        if let Some(form) = self.forms.get_mut(&n) {
            note.clone_into(&mut form.note);
            self.draw(n);
        }
    }

    // -- Answers ----------------------------------------------------------------

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        let error = get(props, "error");
        match asked {
            Asked::Log(n) => self.take_log(n, props),
            Asked::Reopen(n) => {
                if error.is_some() {
                    if let Some(form) = self.forms.get_mut(&n) {
                        form.is_reopened = false;
                    }
                    self.tell(n, tr!("The app couldn’t be opened."));
                }
            }
            Asked::Website(n, changes) => {
                let note = match error {
                    Some(_) => {
                        tr!("The page couldn’t be opened. Save the report to a file instead.")
                    }
                    None => tr!("Opened in your browser. Submit the report there."),
                };
                if let Some(form) = self.forms.get_mut(&n) {
                    form.is_kept = error.is_none() && form.changes == changes;
                }
                self.tell(n, note);
            }
        }
    }

    fn take_log(&mut self, n: u32, props: &[Prop]) {
        let Some(form) = self.forms.get_mut(&n) else {
            return;
        };
        let data = get(props, "data").and_then(|d| BASE64.decode(d).ok());
        let next = get(props, "next").and_then(|n| n.parse().ok());
        if let (Some(data), Some(next)) = (data, next)
            && form.log.len() < MOST_LOG
        {
            form.log.extend(data);
            return self.load(n, next);
        }
        // That was all, or it is gone.
        form.is_loading = false;
        if let Some(reason) = get(props, "ended") {
            reason.clone_into(&mut form.reason);
        }
        self.learn(n);
    }

    fn saved(&mut self, n: u32, changes: u64, result: Result<PathBuf, String>) {
        self.saving -= 1;
        let note = match &result {
            Ok(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                tr!("Saved as “{name}”.", name)
            }
            Err(e) => e.clone(),
        };
        if let Some(form) = self.forms.get_mut(&n) {
            form.is_kept = result.is_ok() && form.changes == changes;
        }
        self.tell(n, &note);
    }

    // -- What people do ---------------------------------------------------------

    /// Say what is sent to whom before the page is opened, as the text is in its address.
    fn confirm(&self, n: u32) {
        let Some(form) = self.forms.get(&n) else {
            return;
        };
        let mut text = tr!("The title, description and details are sent to GitHub when the page opens in your browser. \
                        The report becomes public when you submit it there, which requires a GitHub account.")
            .to_owned();
        if form.picture.is_some() {
            text.push('\n');
            text += tr!("The screenshot isn’t included.");
        }
        self.page(|page| {
            Alert::new(tr!("Open this report on GitHub?"))
                .text(&text)
                .button("open", tr!("Open"))
                .cancel()
                .parent(&format!("w-{n}"))
                .put(&format!("confirm-{n}"), page);
        });
    }

    fn report(&mut self, n: u32) {
        let Some(form) = self.forms.get(&n) else {
            return;
        };
        let url = [val("url", form.report().address())];
        let asked = Asked::Website(n, form.changes);
        match self.opener.clone() {
            Some(opener) => self.ask("open", &opener, &url, asked),
            None => self.tell(
                n,
                tr!("No app can open websites. Save the report to a file instead."),
            ),
        }
    }

    fn choose_file(&self, n: u32) {
        let Some(form) = self.forms.get(&n) else {
            return;
        };
        let end = if form.picture.is_some() { "zip" } else { "md" };
        let props = [
            val("parent", format!("w-{n}")),
            val("mode", "save"),
            val("title", tr!("Save Report")),
            val("accept", tr!("Save")),
            val("name", format!("{}.{end}", form.report().file_name())),
        ];
        self.page(|page| page.put("file-dialog", &format!("to-{n}"), &props));
    }

    fn save(&mut self, n: u32, path: PathBuf) {
        let Some(form) = self.forms.get(&n) else {
            return;
        };
        let (text, picture) = (form.report().file(), form.picture.clone());
        let (changes, sender) = (form.changes, self.inputs.clone());
        self.saving += 1;
        // The picture can be large, and on a slow disk.
        std::thread::spawn(move || {
            let result = save::write(&path, &text, picture.as_deref());
            let _ = sender.send(Input::Saved(n, changes, result.map(|()| path)));
        });
    }

    fn choose_picture(&self, n: u32) {
        let kinds = save::PICTURES.map(|k| format!("*.{k}")).join(" ");
        let props = [
            val("parent", format!("w-{n}")),
            val("mode", "open"),
            val("title", tr!("Add Screenshot")),
            val("accept", tr!("Add")),
            val("filters", format!("{}:{kinds}", tr!("Images"))),
        ];
        self.page(|page| page.put("file-dialog", &format!("from-{n}"), &props));
    }

    fn act(&mut self, n: u32, name: &str) -> bool {
        let Some(form) = self.forms.get_mut(&n) else {
            return false;
        };
        match name {
            "new" => self.open(Wanted::default()),
            "close" => self.close(n),
            "save" if form.has_title() => self.choose_file(n),
            "report" if form.has_title() && form.report().excess().is_none() => self.confirm(n),
            "reopen" if form.can_reopen() => {
                form.is_reopened = true;
                let app = format!("apps:{}", form.app);
                self.ask("launch", &app, &[], Asked::Reopen(n));
                self.draw(n);
            }
            "shot" => self.choose_picture(n),
            "unshot" => {
                form.picture = None;
                self.draw(n);
            }
            _ => return false,
        }
        true
    }

    /// Something was typed or chosen.
    fn change(&mut self, n: u32, name: &str, value: &str) {
        let Some(form) = self.forms.get_mut(&n) else {
            return;
        };
        form.is_kept = false;
        form.changes += 1;
        form.note.clear();
        match name {
            "title" => value.clone_into(&mut form.title.value),
            "text" => value.clone_into(&mut form.text.value),
            "details" => value.clone_into(&mut form.details.value),
            "about" => value.clone_into(&mut form.app),
            "kind" => {
                form.kind = match value {
                    "suggestion" => Kind::Suggestion,
                    _ => Kind::Problem,
                }
            }
            _ => {}
        }
        match name {
            "about" | "kind" => self.learn(n),
            _ => self.draw(n),
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if id == "main" {
            return self.told(kind, props);
        }
        let Some((name, n)) = id.rsplit_once('-') else {
            return false;
        };
        let Some(n) = n.parse::<u32>().ok().filter(|n| self.forms.contains_key(n)) else {
            return false;
        };
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let path = get(props, "paths").and_then(|p| p.lines().next());
        match (name, kind) {
            ("w", "close") => self.close(n),
            ("w", "activate") => self.page(|page| page.focus(&format!("text-{n}"), seat)),
            ("w", "configure") => {
                self.page(|page| page.resize(id, props));
            }
            ("body", "keydown") => {
                let mut items = draw::MENU.iter();
                let is_it =
                    |keys: &str| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props);
                let found = items.find(|(.., keys)| is_it(keys));
                return found.is_some_and(|(name, ..)| self.act(n, name));
            }
            ("title" | "text" | "details", "input") | ("kind" | "about", "change") => {
                self.change(n, name, value);
            }
            ("discard", "press") => {
                self.page(|page| page.remove("alert", id));
                if Answer::of(props).button == "discard" {
                    self.remove(n);
                }
            }
            ("confirm", "press") => {
                self.page(|page| page.remove("alert", id));
                if Answer::of(props).button == "open" {
                    self.report(n);
                }
            }
            ("to" | "from", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                match (name, path.filter(|_| kind == "select")) {
                    ("to", Some(path)) => self.save(n, path.into()),
                    ("from", Some(path)) => self.add_picture(n, path.into()),
                    _ => {}
                }
            }
            (_, "press") => return self.act(n, name),
            (_, "activate") => {
                let name = name.strip_prefix("menu_");
                return name.is_some_and(|name| self.act(n, name));
            }
            _ => return false,
        }
        true
    }

    fn add_picture(&mut self, n: u32, path: PathBuf) {
        if save::kind_of(&path).is_none() {
            return self.tell(n, tr!("Only images can be added."));
        }
        if let Some(form) = self.forms.get_mut(&n) {
            form.picture = Some(path);
            form.is_kept = false;
            form.changes += 1;
            form.note.clear();
            self.draw(n);
        }
    }

    /// Events for the app itself
    fn told(&mut self, kind: &str, props: &[Prop]) -> bool {
        match kind {
            "open" => {
                let wanted = get(props, "url").and_then(Wanted::read);
                self.open(wanted.unwrap_or_default());
            }
            "activate" => {
                let last = self.forms.keys().next_back().copied();
                let seat = get(props, "seat").map(|s| val("seat", s));
                match last {
                    Some(n) => {
                        let window = format!("w-{n}");
                        self.page(|page| page.message("activate", &window, seat.as_slice()));
                    }
                    None => self.open(Wanted::default()),
                }
            }
            "quit" => {
                let all: Vec<u32> = self.forms.keys().copied().collect();
                all.into_iter().for_each(|n| self.close(n));
            }
            _ => return false,
        }
        true
    }

    // -- What others say --------------------------------------------------------

    fn command(&mut self, command: Command) {
        match command {
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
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
            _ => {}
        }
    }

    fn commands(&mut self, commands: Vec<Command>) {
        let is_object = |c: &Command| {
            matches!(
                c,
                Command::Upsert { .. }
                    | Command::Patch { .. }
                    | Command::Destroy { .. }
                    | Command::Push { .. }
                    | Command::Pop
            )
        };
        let objects: Vec<_> = commands.iter().filter(|c| is_object(c)).cloned().collect();
        if !objects.is_empty() {
            self.tree.apply(&objects, str::to_owned, |_, _| ());
            self.learn_all();
        }
        commands.into_iter().for_each(|c| self.command(c));
    }

    /// Returns whether to go on.
    fn input(&mut self, input: Input) -> bool {
        match input {
            Input::Commands(commands) => self.commands(commands),
            Input::Facts(facts) => {
                self.facts = Some(facts);
                self.learn_all();
            }
            Input::Saved(n, changes, result) => self.saved(n, changes, result),
            Input::End => return false,
        }
        !self.forms.is_empty() || self.saving > 0
    }
}

pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let mut app = App::new(SharedOut::new(io.output), sender.clone());
    let wanted = args.iter().find_map(|a| Wanted::read(a));
    app.open(wanted.unwrap_or_default());
    let facts = sender.clone();
    std::thread::spawn(move || drop(facts.send(Input::Facts(facts::find()))));
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        // Nobody is there any more. The app has a sender itself, so the channel wouldn't end.
        drop(sender.send(Input::End));
    });
    for input in inputs {
        if !app.input(input) {
            break;
        }
    }
    0
}

#[cfg(test)]
mod tests;
