//! Knows everything of others that our programs can use: whether it is there, how large it is and who needs it. Installs it,
//! and removes it again. See `../COMPONENTS.md`.

mod look;
mod managers;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::io;
use std::sync::mpsc::{self, Sender};

use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::component::list::{self, Entry, megabytes};
use byo_kit::component::{Heard, Installer, Job, News, Package, Way, What};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;

use look::{By, There, names};
use managers::Here;

/// Our object, and its type
const OBJECT: &str = "components";

/// Where people see all of this
const APP: &str = "org.byo.Preferences";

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
            let there = look::look(entry, &list::own_folder(), Entry::path, &Here);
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
            let why = "The package manager can’t be found.".to_owned();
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

/// Something that someone has to agree to
struct Question {
    entry: &'static Entry,
    package: Option<&'static Package>,
}

struct Components {
    out: SharedOut,
    work: Box<dyn Work>,
    all: Vec<There>,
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

/// One value per line, for each of them
fn lines(name: &str, all: &[There], f: impl Fn(&There) -> String) -> Prop {
    let one = |t: &There| f(t).replace(['\n', '\r'], " ");
    let all: Vec<_> = all.iter().map(one).collect();
    val(name, all.join("\n"))
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

fn show(all: &[There]) -> Vec<Prop> {
    let of = |f: fn(&Entry) -> &str| move |t: &There| f(t.entry).to_owned();
    vec![
        lines("ids", all, of(|e| e.id)),
        lines("names", all, of(|e| e.component.name)),
        lines("kinds", all, of(|e| e.kind)),
        lines("to", all, of(|e| e.component.to)),
        lines("used-by", all, |t| names(t.entry.used_by)),
        lines("from", all, of(|e| e.component.from)),
        lines("licenses", all, of(|e| e.component.license)),
        lines("sizes", all, |t| match (t.by, t.bytes) {
            // What it would have
            (By::Nobody, _) => t.entry.component.size.to_owned(),
            (_, 0) => String::new(),
            (_, bytes) => megabytes(bytes),
        }),
        lines("versions", all, |t| t.version.clone()),
        lines("states", all, |t| {
            let state = match t.by {
                By::Nobody => "missing",
                By::Download { is_old: true } => "old",
                _ => "installed",
            };
            state.to_owned()
        }),
        lines("by", all, |t| {
            let by = match t.by {
                By::Nobody => "",
                By::Download { .. } => "download",
                By::Package(package) => package.manager.key(),
                By::Other => "other",
            };
            by.to_owned()
        }),
        lines("removable", all, |t| {
            let is = if t.is_removable { "yes" } else { "no" };
            is.to_owned()
        }),
        lines("ways", all, |t| {
            let way = match way_of(t) {
                None => "",
                Some(Way::Download(_) | Way::Brew(..) | Way::Install(..)) => "install",
                Some(Way::Type(_)) => "type",
                Some(Way::Unknown) => "none",
            };
            way.to_owned()
        }),
        lines("commands", all, |t| match way_of(t) {
            Some(Way::Brew(_, p) | Way::Install(_, p) | Way::Type(p)) => p.command(),
            _ => String::new(),
        }),
    ]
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
                val("status", "Removing…"),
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
        let answer = show(&all);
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
                (None, Some(command)) => format!("Run this command in a terminal: {command}"),
                (None, None) => "There is no version for this computer.".to_owned(),
            };
            self.complain("install", entry, &why, "");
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
                    self.complain("install", entry, &why, "");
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
            Err(why) => return self.complain("remove", entry, &why, &parent),
        };
        let mut text = format!(
            "It’s used by {} to {}. You can install it again at any time.",
            names(entry.used_by),
            entry.component.to
        );
        let also = package.map(|p| look::also_in(entry, p)).unwrap_or_default();
        if !also.is_empty() {
            text += &format!(" This also removes {}.", names(&also));
        }
        if package.is_some() {
            text += " Packages that were installed with it aren’t removed.";
        }
        self.question = Some(Question { entry, package });
        let alert = Alert::new(&format!("Remove “{}”?", entry.component.name))
            .text(&text)
            .danger("remove", "Remove")
            .cancel();
        self.put(alert, &parent);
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

    fn complain(&mut self, what: &str, entry: &Entry, why: &str, parent: &str) {
        self.question = None;
        let title = format!("Couldn’t {what} “{}”", entry.component.name);
        self.put(Alert::new(&title).text(why).button("ok", "OK"), parent);
    }

    fn answered(&mut self, answer: Answer) {
        self.out.batch(|em| em.destroy("alert", ASK));
        let question = self.question.take();
        if let Some(Question { entry, package }) = question
            && answer.button == "remove"
        {
            self.remove(entry, package);
        }
    }

    fn remove(&mut self, entry: &'static Entry, package: Option<&'static Package>) {
        if self.busy.is_some() {
            let why = "Wait until the current installation has finished.";
            return self.complain("remove", entry, why, "");
        }
        self.busy = Some(Busy::Removes(entry));
        let task = [
            val("title", format!("Removing {}", entry.component.name)),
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
            self.complain("remove", entry, &why, "");
        }
        self.finish();
    }

    // -- Commands ---------------------------------------------------------------

    fn message(&mut self, kind: &str, props: &[Prop]) {
        if kind == "look" {
            return self.look();
        }
        let id = get(props, "id").unwrap_or_default();
        let Some(entry) = list::find(id) else {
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
                for command in commands {
                    components.command(command);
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
