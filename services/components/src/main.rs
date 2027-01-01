//! Knows everything of others that our programs can use: whether it is there, how large it is and who needs it. Installs it,
//! and removes it again. See `../COMPONENTS.md`.

mod bundle;
mod look;
mod managers;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::mpsc::{self, Sender};

use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::component::items::{self, Item};
use byo_kit::component::list::{self, Entry};
use byo_kit::component::{Heard, Installer, Job, News, Package, Way, What};
use byo_kit::formats;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::tr;

use look::{By, There, names};
use managers::Here;

/// Our object, and its type
const OBJECT: &str = "components";

/// Where people see all of this
const APP: &str = "org.byo.Preferences";
const ADDRESS: &str = "byo-settings:components";

/// The question, and the task while something is being removed
const ASK: &str = "ask";
const TASK: &str = "removing";

enum Input {
    Commands(Vec<Command>),
    Looked(Vec<There>),
    /// About the installation with this number
    News(u64, News),
    Checked(Checked),
    /// About what is being removed
    Removing(What),
    End,
}

/// Whether something may be removed, and what for that is to do
struct Checked {
    entry: &'static Entry,
    parent: String,
    result: Result<Option<&'static Package>, String>,
}

/// What takes a while, in threads
trait Work {
    fn look(&mut self);
    fn check(&mut self, entry: &'static Entry, parent: String);
    fn installer(&mut self, entry: &'static Entry, number: u64) -> Installer;
    fn remove(&mut self, entry: &'static Entry, package: Option<&'static Package>);
}

struct Worker(Sender<Input>);

impl Work for Worker {
    fn look(&mut self) {
        let inputs = self.0.clone();
        std::thread::spawn(move || {
            // Nobody listens any more if everything ends.
            let _ = inputs.send(Input::Looked(look::look_at_all(&Here)));
        });
    }

    fn check(&mut self, entry: &'static Entry, parent: String) {
        let inputs = self.0.clone();
        std::thread::spawn(move || {
            let there = look::look(
                entry,
                &list::own_folder(),
                &list::shared_folders(),
                Entry::path,
                &Here,
            );
            let result = look::may_remove(&there, &Here);
            let _ = inputs.send(Input::Checked(Checked {
                entry,
                parent,
                result,
            }));
        });
    }

    fn installer(&mut self, entry: &'static Entry, number: u64) -> Installer {
        let mut installer = Installer::new(&entry.component, APP);
        let inputs = self.0.clone();
        installer.tell(move |news| drop(inputs.send(Input::News(number, news))));
        installer
    }

    fn remove(&mut self, entry: &'static Entry, package: Option<&'static Package>) {
        let inputs = self.0.clone();
        let ended = |result| Input::Removing(What::Ended(result));
        let Some(package) = package else {
            std::thread::spawn(move || {
                let result = look::remove_files(entry, &list::own_folder());
                let _ = inputs.send(ended(result.map_err(|e| e.to_string())));
            });
            return;
        };
        let Some(mut command) = managers::removal(package, &Here) else {
            let why = tr!("The package manager can’t be found.").to_owned();
            let _ = inputs.send(ended(Err(why)));
            return;
        };
        let said = inputs.clone();
        let job = Job::start(&mut command, move |what| {
            drop(said.send(Input::Removing(what)));
        });
        if let Err(e) = job {
            let _ = inputs.send(ended(Err(e.to_string())));
        }
    }
}

enum Busy {
    Installs(&'static Entry, Installer),
    Removes(&'static Entry),
}

/// What is to be removed once someone has agreed to it
enum Question {
    Component(&'static Entry, Option<&'static Package>),
    Item(Named),
}

/// What someone else has, who also removes it
struct Others {
    /// The whole ID of the object
    object: String,
    kind: String,
    used_by: String,
    items: Vec<Item>,
}

/// One of these
struct Named {
    object: String,
    item: Item,
}

/// What we call one of them
fn id_of(object: &str, item: &Item) -> String {
    let client = object.split(':').next().unwrap_or_default();
    format!("from-{client}-{}", item.id)
}

struct Components {
    out: SharedOut,
    work: Box<dyn Work>,
    all: Vec<There>,
    others: Vec<Others>,
    /// Who opens addresses
    opener: Option<String>,
    /// The number of the last request, and what those that remove something are about
    asked: u64,
    removals: HashMap<u64, String>,
    is_looking: bool,
    /// Something has changed since that began.
    looks_again: bool,
    /// Who waits for what there is
    waiting: Vec<u64>,
    busy: Option<Busy>,
    /// What to install after that
    queue: VecDeque<&'static Entry>,
    /// How many were installed, as one that was stopped may still say something
    number: u64,
    question: Option<Question>,
    version: u64,
    told: Vec<Prop>,
}

/// The names of the props of an answer. The lines of all of them belong together.
const COLUMNS: [&str; 15] = [
    "ids",
    "names",
    "kinds",
    "to",
    "used-by",
    "from",
    "licenses",
    "sizes",
    "bytes",
    "versions",
    "states",
    "by",
    "removable",
    "ways",
    "commands",
];

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

fn show(all: &[There], others: &[Others]) -> Vec<Prop> {
    let mut rows: Vec<[String; COLUMNS.len()]> = all.iter().map(row).collect();
    for from in others {
        rows.extend(from.items.iter().map(|item| row_of_item(from, item)));
    }
    let column = |(i, name): (usize, &&str)| {
        let lines = rows.iter().map(|r| r[i].replace(['\n', '\r'], " "));
        val(name, lines.collect::<Vec<_>>().join("\n"))
    };
    COLUMNS.iter().enumerate().map(column).collect()
}

fn row_of_item(from: &Others, item: &Item) -> [String; COLUMNS.len()] {
    let size = match item.bytes {
        0 => String::new(),
        bytes => formats::bytes(bytes),
    };
    let bytes = item.bytes.to_string();
    let id = id_of(&from.object, item);
    COLUMNS.map(|column| match column {
        "ids" => id.clone(),
        "names" => item.name.clone(),
        "kinds" => from.kind.clone(),
        "used-by" => from.used_by.clone(),
        "sizes" => size.clone(),
        "bytes" => bytes.clone(),
        "states" => "installed".to_owned(),
        "by" => "other".to_owned(),
        "removable" => "yes".to_owned(),
        _ => String::new(),
    })
}

fn row(t: &There) -> [String; COLUMNS.len()] {
    let Entry {
        id,
        component,
        kind,
        ..
    } = t.entry;
    let way = way_of(t);
    COLUMNS.map(|column| {
        let text = match column {
            "ids" => *id,
            "names" => component.shown_name(),
            "kinds" => *kind,
            "to" => component.shown_to(),
            "used-by" => return look::apps(t.entry.used_by),
            "from" => component.from,
            "licenses" => component.shown_license(),
            "sizes" => match (t.by, t.bytes) {
                // What it would have
                (By::Nobody, _) => component.size,
                (_, 0) => "",
                (_, bytes) => return formats::bytes(bytes),
            },
            "bytes" if t.by != By::Nobody => return t.bytes.to_string(),
            "versions" => return t.version.clone(),
            "states" => match t.by {
                By::Nobody => "missing",
                By::Download { is_old: true } => "old",
                _ => "installed",
            },
            "by" => match t.by {
                By::Nobody => "",
                By::Download { .. } => "download",
                By::Package(package) => package.manager.key(),
                By::System => "system",
                By::Other => "other",
            },
            "removable" if t.is_removable => "yes",
            "removable" => "no",
            "ways" => match &way {
                None => "",
                Some(Way::Download(_) | Way::Brew(..) | Way::Install(..)) => "install",
                Some(Way::Type(_)) => "type",
                Some(Way::Unknown) => "none",
            },
            "commands" => match &way {
                Some(Way::Brew(_, p) | Way::Install(_, p) | Way::Type(p)) => return p.command(),
                _ => "",
            },
            _ => "",
        };
        text.to_owned()
    })
}

/// How something can be installed that isn't there
fn way_of(there: &There) -> Option<Way> {
    let is_missing = matches!(there.by, By::Nobody | By::Download { is_old: true });
    is_missing.then(|| there.entry.component.way())
}

impl Components {
    fn new(out: SharedOut, work: Box<dyn Work>) -> Self {
        let mut new = Self {
            out,
            work,
            all: Vec::new(),
            others: Vec::new(),
            opener: None,
            asked: 0,
            removals: HashMap::new(),
            is_looking: false,
            looks_again: false,
            waiting: Vec::new(),
            busy: None,
            queue: VecDeque::new(),
            number: 0,
            question: None,
            version: 0,
            told: Vec::new(),
        };
        new.out
            .batch(|em| em.observe_many(&[items::TYPE, "opener"]));
        formats::observe(&new.out);
        new.tell();
        new
    }

    /// Say what is on its way, and that something is different.
    fn tell(&mut self) {
        let mut props = vec![val("version", self.version.to_string())];
        match &self.busy {
            Some(Busy::Installs(entry, installer)) => {
                props.extend([val("busy", entry.id), val("doing", "install")]);
                props.extend(installer.percent().map(|p| val("progress", p.to_string())));
                props.push(val("status", installer.shown().status()));
            }
            Some(Busy::Removes(entry)) => props.extend([
                val("busy", entry.id),
                val("doing", "remove"),
                val("status", tr!("Removing…")),
            ]),
            None => {}
        }
        if props != self.told {
            self.out.batch(|em| em.upsert(OBJECT, OBJECT, &props));
            self.told = props;
        }
    }

    // -- What there is ----------------------------------------------------------

    fn look(&mut self) {
        match self.is_looking {
            true => self.looks_again = true,
            false => {
                self.is_looking = true;
                self.work.look();
            }
        }
    }

    fn looked(&mut self, all: Vec<There>) {
        self.is_looking = false;
        if std::mem::take(&mut self.looks_again) {
            return self.look();
        }
        let answer = show(&all, &self.others);
        let has_changed = std::mem::replace(&mut self.all, all) != self.all;
        let waiting = std::mem::take(&mut self.waiting);
        // Those who have asked know it already, but others may show it, too.
        if has_changed {
            self.version += 1;
        }
        for seq in waiting {
            self.out.batch(|em| em.response("components", seq, &answer));
        }
        self.tell();
    }

    /// What someone else has is different.
    fn others(&mut self, object: &str, props: Option<&[Prop]>) {
        self.others.retain(|o| o.object != object);
        if let Some(props) = props {
            let text = |name| get(props, name).unwrap_or_default().to_owned();
            self.others.push(Others {
                object: object.to_owned(),
                kind: text("kind"),
                used_by: text("used-by"),
                items: items::read(props),
            });
            self.others.sort_by(|a, b| a.object.cmp(&b.object));
        }
        self.version += 1;
        self.tell();
    }

    fn item(&self, id: &str) -> Option<Named> {
        let mut all = self
            .others
            .iter()
            .flat_map(|o| o.items.iter().map(move |i| (&o.object, i)));
        let (object, item) = all.find(|(object, item)| id_of(object, item) == id)?;
        Some(Named {
            object: object.clone(),
            item: item.clone(),
        })
    }

    /// Open the page that shows all of it, at one of them or a kind, or at the start.
    fn show(&mut self, id: &str) {
        let Some(opener) = &self.opener else {
            return;
        };
        let is_known = list::find(id).is_some()
            || list::KINDS.iter().any(|(kind, _)| *kind == id)
            || self.item(id).is_some();
        let url = match is_known {
            true => format!("{ADDRESS}/{id}"),
            false => ADDRESS.to_owned(),
        };
        self.asked += 1;
        self.out
            .batch(|em| em.request("open", self.asked, opener, &[val("url", url)]));
    }

    // -- Installing -------------------------------------------------------------

    fn install(&mut self, entry: &'static Entry) {
        let is_known = self.queue.iter().any(|e| e.id == entry.id)
            || matches!(&self.busy, Some(Busy::Installs(e, _)) if e.id == entry.id);
        if !is_known && entry.is_for(std::env::consts::OS) {
            self.queue.push_back(entry);
            self.next();
        }
    }

    /// One after the other, as package managers can't do more at once.
    fn next(&mut self) {
        while self.busy.is_none() {
            let Some(entry) = self.queue.pop_front() else {
                break;
            };
            self.number += 1;
            let mut installer = self.work.installer(entry, self.number);
            installer.act("get-component", &self.out);
            if installer.is_running() {
                self.busy = Some(Busy::Installs(entry, installer));
                break;
            }
            let why = match (installer.trouble(), installer.command()) {
                (Some(why), _) => why.to_owned(),
                (None, Some(command)) => tr!("Run this command in a terminal: {command}", command),
                (None, None) => tr!("There is no version for this computer.").to_owned(),
            };
            self.complain("install", entry.component.shown_name(), &why, "");
        }
        self.tell();
    }

    fn news(&mut self, number: u64, news: News) {
        if number != self.number {
            return;
        }
        let Some(Busy::Installs(entry, installer)) = &mut self.busy else {
            return;
        };
        let entry = *entry;
        match installer.hear(news, &self.out) {
            Heard::Nothing => return,
            Heard::Changed if installer.is_running() => return self.tell(),
            Heard::Changed => {
                if let Some(why) = installer.trouble().map(str::to_owned) {
                    self.complain("install", entry.component.shown_name(), &why, "");
                }
            }
            Heard::Installed => {}
        }
        self.finish();
    }

    fn stop(&mut self, id: &str) {
        self.queue.retain(|e| e.id != id);
        if let Some(Busy::Installs(entry, installer)) = &mut self.busy
            && entry.id == id
        {
            installer.act("stop-component", &self.out);
            self.has_stopped();
        }
    }

    /// A download has ended right away, but a package manager may go on.
    fn has_stopped(&mut self) {
        match &self.busy {
            Some(Busy::Installs(_, installer)) if installer.is_running() => self.tell(),
            _ => self.finish(),
        }
    }

    fn finish(&mut self) {
        self.busy = None;
        self.look();
        self.next();
    }

    // -- Removing ---------------------------------------------------------------

    fn checked(&mut self, checked: Checked) {
        let Checked {
            entry,
            parent,
            result,
        } = checked;
        let package = match result {
            Ok(package) => package,
            Err(why) => {
                return self.complain("remove", entry.component.shown_name(), &why, &parent);
            }
        };
        let mut text = tr!(
            "It’s used by {app} to {purpose}. You can install it again at any time.",
            app = look::apps(entry.used_by),
            purpose = entry.component.shown_to(),
        );
        let also = package.map(|p| look::also_in(entry, p)).unwrap_or_default();
        if !also.is_empty() {
            text += " ";
            text += &tr!("This also removes {name}.", name = names(&also));
        }
        if package.is_some() {
            text += " ";
            text += tr!("Packages that were installed with it aren’t removed.");
        }
        self.question = Some(Question::Component(entry, package));
        let alert = Alert::new(&tr!(
            "Remove “{name}”?",
            name = entry.component.shown_name()
        ))
        .text(&text)
        .danger("remove", tr!("Remove"))
        .cancel();
        self.put(alert, &parent);
    }

    /// The same for what someone else has
    fn ask_about(&mut self, named: Named, parent: &str) {
        let title = tr!("Remove “{name}”?", name = named.item.name);
        let text = tr!(
            "It isn’t one of the components that can be installed here, so you can’t get it back here."
        );
        self.question = Some(Question::Item(named));
        let alert = Alert::new(&title)
            .text(text)
            .danger("remove", tr!("Remove"))
            .cancel();
        self.put(alert, parent);
    }

    fn put(&self, alert: Alert, parent: &str) {
        // Only people may agree.
        let alert = alert.with("app-id", APP).with("only-people", "true");
        let alert = match parent {
            "" => alert,
            parent => alert.parent(parent),
        };
        let mut page = Page::new(());
        alert.put(ASK, &mut page);
        page.send(&self.out);
    }

    fn complain(&mut self, what: &str, name: &str, why: &str, parent: &str) {
        self.question = None;
        let title = match what {
            "install" => tr!("Couldn’t install “{name}”", name),
            _ => tr!("Couldn’t remove “{name}”", name),
        };
        self.put(Alert::new(&title).text(why).button("ok", tr!("OK")), parent);
    }

    fn answered(&mut self, answer: Answer) {
        self.out.batch(|em| em.destroy("alert", ASK));
        let question = self.question.take();
        if answer.button != "remove" {
            return;
        }
        match question {
            Some(Question::Component(entry, package)) => self.remove(entry, package),
            Some(Question::Item(Named { object, item })) => {
                self.asked += 1;
                self.removals.insert(self.asked, item.name);
                let id = [val("id", item.id)];
                self.out
                    .batch(|em| em.request("remove", self.asked, &object, &id));
            }
            None => {}
        }
    }

    fn remove(&mut self, entry: &'static Entry, package: Option<&'static Package>) {
        if self.busy.is_some() {
            let why = tr!("Wait until the current installation has finished.");
            return self.complain("remove", entry.component.shown_name(), why, "");
        }
        self.busy = Some(Busy::Removes(entry));
        let task = [
            val(
                "title",
                tr!("Removing {name}", name = entry.component.shown_name()),
            ),
            val("app-id", APP),
            val("icon", "sf:trash fd:user-trash"),
        ];
        self.out.batch(|em| em.upsert("task", TASK, &task));
        self.tell();
        self.work.remove(entry, package);
    }

    fn removing(&mut self, what: What) {
        let (Some(Busy::Removes(entry)), What::Ended(result)) = (&self.busy, what) else {
            return;
        };
        let entry = *entry;
        self.out.batch(|em| em.destroy("task", TASK));
        if let Err(why) = result {
            self.complain("remove", entry.component.shown_name(), &why, "");
        }
        self.finish();
    }

    // -- Commands ---------------------------------------------------------------

    fn message(&mut self, kind: &str, props: &[Prop]) {
        if kind == "look" {
            return self.look();
        }
        let id = get(props, "id").unwrap_or_default();
        if kind == "show" {
            return self.show(id);
        }
        let Some(entry) = list::find(id) else {
            if let Some(named) = self.item(id).filter(|_| kind == "remove") {
                if self.question.is_none() {
                    self.ask_about(named, get(props, "parent").unwrap_or_default());
                }
                return;
            }
            tracing::warn!("there is no component {id:?}");
            return;
        };
        match kind {
            "install" => self.install(entry),
            "stop" => self.stop(entry.id),
            // There is one question at a time.
            "remove" if self.question.is_none() => {
                let parent = get(props, "parent").unwrap_or_default();
                self.work.check(entry, parent.to_owned());
            }
            _ => {}
        }
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) {
        let id = local(id);
        if (kind, id) == ("press", ASK) {
            return self.answered(Answer::of(props));
        }
        if let Some(Busy::Installs(_, installer)) = &mut self.busy
            && installer.event(kind, id, &self.out)
        {
            self.has_stopped();
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind, seq, targets, ..
            } => {
                let is_ours = targets.iter().any(|t| local(t) == OBJECT);
                if is_ours && kind.as_str() == "components" {
                    self.waiting.push(seq);
                    return self.look();
                }
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if local(&target) == OBJECT => self.message(kind.as_str(), &props),
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "remove" => {
                // If it is gone, whoever had it says so by itself.
                if let Some(name) = self.removals.remove(&seq)
                    && let Some(why) = get(&props, "error")
                {
                    let why = match why {
                        "unhandled" => tr!("The program that uses it isn’t running."),
                        why => why,
                    };
                    self.complain("remove", &name, why, "");
                }
            }
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Upsert { kind, id, props } if kind == items::TYPE => {
                self.others(&id, Some(&props));
            }
            Command::Destroy { kind, id } if kind == items::TYPE => self.others(&id, None),
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = [val("handled", "true")];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                self.event(kind.as_str(), &id, &props);
            }
            _ => {}
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if !arguments.is_empty() {
        std::process::exit(bundle::run(&arguments));
    }
    let (sender, inputs) = mpsc::channel();
    let out = SharedOut::new(io::stdout());
    let mut components = Components::new(out, Box::new(Worker(sender.clone())));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    for input in inputs {
        match input {
            Input::Commands(commands) => {
                let is_new = formats::is_new(&commands);
                for command in commands {
                    components.command(command);
                }
                if is_new {
                    components.version += 1;
                    components.tell();
                }
            }
            Input::Looked(all) => components.looked(all),
            Input::News(number, news) => components.news(number, news),
            Input::Checked(checked) => components.checked(checked),
            Input::Removing(what) => components.removing(what),
            Input::End => return,
        }
    }
}
