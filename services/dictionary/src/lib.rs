//! Looks up words for everyone: definitions, synonyms, translations and so on, from dictionaries on this computer. It
//! asks nobody else. It also has the small panel that shows them next to a word. See `DICTIONARY.md`.

mod dictd;
mod file;
mod forms;
mod index;
mod library;
mod panel;
mod thesaurus;
mod wordnet;

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::component::{items, list as components};
use byo_kit::dictionary::{Installed, url_of, write};
use byo_kit::floating::{self, Rect};
use byo_kit::opening;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, cut};
use byo_kit::props::{get, has, number};
use byo_kit::tr;

use index::LONGEST;
use library::{Answer, Dictionary, Folders, Kind, Library, Task};
use panel::{Panel, Shown};

/// The object that everyone asks
const ALL: &str = "all";

/// Those that Settings can remove, although it doesn't know them
const ITEMS: &str = "installed";

const DOMAIN: &str = "dictionary";

/// Lists of IDs: the order that someone has chosen, and those that aren't used
const SETTINGS: [&str; 2] = ["order", "off"];

/// The app with more about each word
const APP: &str = "apps:byo-lexicon";

/// It works wherever the focus is.
const KEYS: &str = "Ctrl+Meta+D";

/// How long to wait for someone to say what is selected, and where that is
const PATIENCE: Duration = Duration::from_millis(500);

/// When nobody has looked up anything for that long, the dictionaries are closed.
const UNUSED: Duration = Duration::from_secs(600);

/// How many words `?words` has at most
const MOST_WORDS: usize = 500;

/// For the thread that reads dictionaries
enum Job {
    Scan,
    Use(Vec<Dictionary>),
    Do(u64, Task),
}

enum Input {
    Commands(Vec<Command>),
    /// The dictionaries that there are
    Scanned(Vec<Dictionary>),
    Answer(u64, Answer),
    End,
}

/// What a [`Task`] is for
enum Wants {
    /// The number of a request
    Request(u64),
    /// Something that someone looks up in the panel of this seat
    Panel(String),
}

/// Something that someone has asked about with the menu or the shortcut, until it is clear what and where that is
struct Wish {
    seat: String,
    /// It is empty if we have to find out what is selected.
    word: String,
    /// Where it is, once someone has said that
    anchor: Option<Rect>,
    state: State,
    /// When to go on without that
    until: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    /// Our `ime` hears what has the focus.
    Focus,
    /// That was asked for the text in it, with this number.
    Context(u64),
    /// Someone was asked where the word is.
    Place(u64),
    /// It is looked up.
    Looking,
}

struct Service {
    out: SharedOut,
    work: Box<dyn FnMut(Job)>,
    folders: Folders,
    /// All of them, in the usual order
    installed: Vec<Dictionary>,
    order: Vec<String>,
    off: Vec<String>,
    /// The next number of a task or a request
    next: u64,
    waiting: HashMap<u64, Wants>,
    wishes: Vec<Wish>,
    panels: Vec<Panel>,
    /// There is no object to ask before it is known what there is.
    has_looked: bool,
    version: u64,
    now: Instant,
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

fn list(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.map(str::to_owned).collect()
}

/// The word that a caret is in, or at the end of
fn word_at(before: &str, after: &str) -> String {
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '\'' | '’');
    let start = before.trim_end_matches(is_word).len();
    let end = after.len() - after.trim_start_matches(is_word).len();
    let word = format!("{}{}", &before[start..], &after[..end]);
    word.trim_matches(|c: char| !c.is_alphanumeric()).to_owned()
}

impl Service {
    fn new(out: SharedOut, folders: Folders, work: impl FnMut(Job) + 'static) -> Self {
        Self {
            out,
            work: Box::new(work),
            folders,
            installed: Vec::new(),
            order: Vec::new(),
            off: Vec::new(),
            next: 0,
            waiting: HashMap::new(),
            wishes: Vec::new(),
            panels: Vec::new(),
            has_looked: false,
            version: 0,
            now: Instant::now(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn start(&mut self) {
        byo_kit::formats::observe(&self.out);
        self.page(|page| {
            // Settings can install and remove dictionaries, too.
            page.write(|em| em.observe("components"));
            for key in SETTINGS {
                let props = [val("domain", DOMAIN), val("key", key), val("default", "")];
                page.put("setting", &format!("set-{key}"), &props);
            }
            page.put("shortcut", "look-up", &[val("keys", KEYS)]);
        });
        (self.work)(Job::Scan);
    }

    // -- Which dictionaries there are -------------------------------------------

    /// Everyone sees by the version that there is something else to ask for.
    fn tell(&mut self) {
        self.version += 1;
        let props = [
            val("version", self.version.to_string()),
            val("count", self.used().len().to_string()),
        ];
        let own = items::write("dictionary", tr!("Dictionary"), &self.unknown());
        self.page(|page| {
            page.put("dictionary", ALL, &props);
            page.put(items::TYPE, ITEMS, &own);
        });
    }

    /// Those of the user that aren't components, such as one that someone has copied into the folder
    fn unknown(&self) -> Vec<items::Item> {
        let is_known = |d: &Dictionary| {
            let there = format!("lexicon/{}", d.id);
            components::all().iter().any(|e| e.there == there)
        };
        let own = self.installed.iter().filter(|d| d.is_own && !is_known(d));
        let item = |d: &Dictionary| items::Item {
            id: d.id.clone(),
            name: d.name.clone(),
            bytes: d.size,
        };
        own.map(item).collect()
    }

    /// All in the order that someone wants. New ones are at the end: first those that say what a word means, then
    /// those with similar ones, and then translations.
    fn sorted(&self) -> Vec<Dictionary> {
        let place = |d: &Dictionary| self.order.iter().position(|id| *id == d.id);
        let mut all = self.installed.clone();
        let kind = |d: &Dictionary| match d.kind {
            _ if d.from != d.to => 2,
            Kind::Thesaurus => 1,
            _ => 0,
        };
        all.sort_by_key(|d| (place(d).unwrap_or(usize::MAX), kind(d)));
        all
    }

    fn used(&self) -> Vec<Dictionary> {
        let mut all = self.sorted();
        all.retain(|d| !self.off.contains(&d.id));
        all
    }

    fn scanned(&mut self, all: Vec<Dictionary>) {
        if !self.has_looked || self.installed != all {
            (self.installed, self.has_looked) = (all, true);
            self.changed();
        }
    }

    fn changed(&mut self) {
        if !self.has_looked {
            return;
        }
        let used = self.used();
        (self.work)(Job::Use(used));
        self.tell();
    }

    fn set(&mut self, key: &str, ids: Vec<String>) {
        let props = [val("value", ids.join("\n")), val("type", "list")];
        self.page(|page| page.message("set", &format!("set-{key}"), &props));
        match key {
            "order" => self.order = ids,
            _ => self.off = ids,
        }
        self.changed();
    }

    fn installed(&self) -> Prop {
        let one = |d: Dictionary| Installed {
            is_on: !self.off.contains(&d.id),
            is_own: d.is_own,
            size: d.size,
            id: d.id,
            name: d.name,
            from: d.from,
            to: d.to,
            license: d.license,
            website: d.website,
        };
        Installed::write(&self.sorted().into_iter().map(one).collect::<Vec<_>>())
    }

    fn remove(&mut self, id: &str) -> Vec<Prop> {
        let Some(one) = self.installed.iter().find(|d| d.id == id) else {
            return vec![val("error", tr!("The dictionary doesn’t exist."))];
        };
        if !one.is_own {
            let error = tr!("This dictionary was installed by your system’s package manager.");
            return vec![val("error", error)];
        }
        if let Err(e) = self.folders.remove(id) {
            return vec![val(
                "error",
                tr!("The dictionary couldn’t be removed: {error}", error = e),
            )];
        }
        self.installed.retain(|d| d.id != id);
        self.changed();
        Vec::new()
    }

    // -- Requests ---------------------------------------------------------------

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn work(&mut self, task: Task, wants: Wants) {
        let number = self.number();
        self.waiting.insert(number, wants);
        (self.work)(Job::Do(number, task));
    }

    fn respond(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    fn request(&mut self, kind: &str, seq: u64, target: &str, props: &[Prop]) {
        let text = get(props, "text").unwrap_or_default().to_owned();
        let answer = match kind {
            "remove" if local(target) == ITEMS => {
                let id = get(props, "id").unwrap_or_default();
                self.remove(id)
            }
            _ if local(target) != ALL => vec![val("error", "unhandled")],
            "define" => return self.work(Task::Define(text), Wants::Request(seq)),
            "words" => {
                let count = number(props, "count").map_or(50, |n| n.max(0.0) as usize);
                let task = Task::Words(text, count.min(MOST_WORDS));
                return self.work(task, Wants::Request(seq));
            }
            "dictionaries" => vec![self.installed()],
            "remove" => self.remove(get(props, "id").unwrap_or_default()),
            _ => vec![val("error", "unhandled")],
        };
        self.respond(kind, seq, &answer);
    }

    fn answer(&mut self, number: u64, answer: Answer) {
        match (self.waiting.remove(&number), answer) {
            (Some(Wants::Request(seq)), Answer::Definition { articles, near }) => {
                let mut props = vec![
                    val("count", articles.len().to_string()),
                    val("articles", write(&articles)),
                ];
                if !near.is_empty() {
                    props.push(val("near", near.join("\n")));
                }
                self.respond("define", seq, &props);
            }
            (Some(Wants::Request(seq)), Answer::Words(words)) => {
                self.respond("words", seq, &[val("words", words.join("\n"))]);
            }
            (Some(Wants::Panel(seat)), Answer::Definition { articles, near }) => {
                let shown = match articles.is_empty() {
                    true if self.used().is_empty() => Shown::Nothing,
                    true => Shown::Unknown(near),
                    false => Shown::Found(articles),
                };
                self.show(&seat, &shown);
            }
            _ => {}
        }
    }

    // -- What someone looks up where they are -----------------------------------

    /// Someone wants to know something about what is selected, or closes what is there.
    fn toggle(&mut self, seat: &str) {
        if self.panels.iter().any(|p| p.seat == seat) {
            return self.close(seat);
        }
        self.forget(seat);
        self.wish(seat, "", State::Focus);
        // It is told what has the focus, and only exists for that moment, so it doesn't see what is typed.
        self.page(|page| page.put("ime", "ime", &[val("seat", seat)]));
    }

    fn wish(&mut self, seat: &str, word: &str, state: State) {
        self.wishes.push(Wish {
            seat: seat.to_owned(),
            word: word.to_owned(),
            anchor: None,
            state,
            until: self.now + PATIENCE,
        });
    }

    /// Whatever someone wanted to know before
    fn forget(&mut self, seat: &str) {
        self.end_ime(seat);
        self.wishes.retain(|w| w.seat != seat);
        self.waiting
            .retain(|_, w| !matches!(w, Wants::Panel(s) if s == seat));
    }

    fn end_ime(&self, seat: &str) {
        let is_there = |w: &Wish| w.seat == seat && w.state == State::Focus;
        if self.wishes.iter().any(is_there) {
            self.page(|page| page.remove("ime", "ime"));
        }
    }

    /// `.look-up` of someone who knows the word
    fn look_up(&mut self, props: &[Prop]) {
        let seat = get(props, "seat").unwrap_or_default();
        let word = get(props, "text").unwrap_or_default().trim();
        self.forget(seat);
        if word.is_empty() {
            return;
        }
        // One that was moved is used again.
        if self.panels.iter().any(|p| p.seat == seat && !p.is_pinned) {
            self.close(seat);
        }
        let point = Rect::measured(props);
        self.wish(seat, word, State::Looking);
        match (get(props, "at").filter(|at| !at.is_empty()), point) {
            (Some(at), _) => {
                let index = get(props, "index").map(|i| val("index", i));
                self.measure(seat, at, index);
            }
            (None, point) => self.placed(seat, point),
        }
    }

    fn wish_of(&mut self, seat: &str) -> Option<&mut Wish> {
        self.wishes.iter_mut().find(|w| w.seat == seat)
    }

    fn measure(&mut self, seat: &str, at: &str, index: Option<Prop>) {
        let number = self.number();
        self.out
            .batch(|em| em.request("measure", number, at, index.as_slice()));
        if let Some(wish) = self.wish_of(seat) {
            wish.state = State::Place(number);
        }
    }

    /// Something has the focus, which can say what is selected.
    fn focused(&mut self, seat: &str, props: &[Prop]) {
        let target = get(props, "target").unwrap_or_default();
        let is_waiting = |w: &Wish| w.seat == seat && w.state == State::Focus;
        if target.is_empty() || !self.wishes.iter().any(is_waiting) {
            return;
        }
        if get(props, "purpose") == Some("password") {
            return self.forget(seat);
        }
        self.end_ime(seat);
        let number = self.number();
        let about = [val("seat", seat)];
        self.out
            .batch(|em| em.request("text-context", number, target, &about));
        if let Some(wish) = self.wish_of(seat) {
            wish.state = State::Context(number);
        }
    }

    /// An answer of someone else
    fn heard(&mut self, seq: u64, props: &[Prop]) {
        let is_it = |w: &&Wish| matches!(w.state, State::Context(n) | State::Place(n) if n == seq);
        let Some(wish) = self.wishes.iter().find(is_it) else {
            return;
        };
        let seat = wish.seat.clone();
        if wish.state == State::Place(seq) {
            return self.placed(&seat, Rect::measured(props));
        }
        let of = |name| get(props, name).unwrap_or_default();
        let word = match of("selected").trim() {
            "" => word_at(of("before"), of("after")),
            selected => selected.to_owned(),
        };
        if word.is_empty() {
            return self.open_app(&seat, &[]);
        }
        if let Some(wish) = self.wish_of(&seat) {
            wish.word = word;
        }
        let caret = get(props, "caret").filter(|c| !c.is_empty() && !c.ends_with(':'));
        match caret {
            Some(caret) => {
                let index = get(props, "caret-index").map(|i| val("index", i));
                self.measure(&seat, caret, index);
            }
            None => self.placed(&seat, None),
        }
    }

    /// It is known where the panel goes.
    fn placed(&mut self, seat: &str, anchor: Option<Rect>) {
        let Some(wish) = self.wish_of(seat) else {
            return;
        };
        (wish.anchor, wish.state) = (anchor, State::Looking);
        // A whole page isn't a word.
        let word = cut(&wish.word, LONGEST);
        self.work(Task::Define(word), Wants::Panel(seat.to_owned()));
    }

    fn show(&mut self, seat: &str, shown: &Shown) {
        let mut page = Page::new(());
        let wish = self.wishes.iter().position(|w| w.seat == seat);
        if let Some(wish) = wish.map(|at| self.wishes.remove(at)) {
            let at = match self.panels.iter().position(|p| p.seat == seat) {
                Some(at) => at,
                None => {
                    let id = format!("p{}", self.number());
                    let seat = seat.to_owned();
                    self.panels
                        .push(Panel::open(id, seat, wish.anchor, &mut page));
                    self.panels.len() - 1
                }
            };
            self.panels[at].word = wish.word;
            self.panels[at].draw(shown, &mut page);
            self.panels[at].focus(&mut page);
        }
        page.send(&self.out);
    }

    fn close(&mut self, seat: &str) {
        let gone: Vec<_> = self.panels.extract_if(.., |p| p.seat == seat).collect();
        self.page(|page| gone.iter().for_each(|p| page.remove(floating::KIND, &p.id)));
    }

    /// Show the app instead, with the word if there is one. It comes out of what was pressed in the event `by`, if any.
    fn open_app(&mut self, seat: &str, by: &[Prop]) {
        let word = self.panels.iter().find(|p| p.seat == seat);
        let word = word.map(|p| p.word.clone()).unwrap_or_default();
        self.forget(seat);
        self.close(seat);
        let mut props = Vec::new();
        if self.used().is_empty() {
            props.push(val("action", "dictionaries"));
        } else if !word.is_empty() {
            props.push(val("url", url_of(&word)));
        }
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        props.extend(opening::place(by).map(|from| val("from", from)));
        let number = self.number();
        self.out
            .batch(|em| em.request("launch", number, APP, &props));
    }

    /// What has to be done after some time
    fn wait(&mut self, now: Instant) {
        self.now = now;
        let late = |w: &&Wish| w.state != State::Looking && w.until <= now;
        let late: Vec<_> = self.wishes.iter().filter(late).collect();
        let late: Vec<_> = late.iter().map(|w| (w.seat.clone(), w.state)).collect();
        for (seat, state) in late {
            match state {
                State::Place(_) => self.placed(&seat, None),
                // There is no text where the focus is.
                _ => self.open_app(&seat, &[]),
            }
        }
    }

    fn next_wait(&self) -> Option<Instant> {
        let waiting = self.wishes.iter().filter(|w| w.state != State::Looking);
        waiting.map(|w| w.until).min()
    }

    // -- Commands -----------------------------------------------------------------

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let id = local(id);
        let seat = get(props, "seat").unwrap_or_default();
        match (id, kind) {
            // Whether this still runs
            (_, "ping") => {}
            ("look-up", "activate") => self.toggle(seat),
            ("ime", "focus") => {
                self.focused(seat, props);
                return false;
            }
            ("set-order" | "set-off", "change") => {
                let ids = list(get(props, "value").unwrap_or_default());
                let old = match id {
                    "set-order" => &mut self.order,
                    _ => &mut self.off,
                };
                // We hear back what we have set ourselves.
                if *old != ids {
                    *old = ids;
                    self.changed();
                }
            }
            _ => return self.panel_event(kind, id, props),
        }
        true
    }

    fn panel_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let start = id.split('-').next().unwrap_or_default();
        let Some(panel) = self.panels.iter_mut().find(|p| p.id == start) else {
            return false;
        };
        let seat = panel.seat.clone();
        if let Some(word) = panel.pressed(id, props).filter(|_| kind == "pointerdown") {
            self.forget(&seat);
            self.wish(&seat, &word, State::Looking);
            self.work(Task::Define(word), Wants::Panel(seat));
            return true;
        }
        let has_mod = ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m));
        match (id.strip_prefix(start).unwrap_or_default(), kind) {
            ("", "close") => self.close(&seat),
            ("", "moved") => panel.is_pinned = true,
            ("-panel", "keydown") if !has_mod => match get(props, "key") {
                Some("Escape") => self.close(&seat),
                Some("Enter") => self.open_app(&seat, &[]),
                _ => return false,
            },
            ("-app", "press") => self.open_app(&seat, props),
            _ => return false,
        }
        true
    }

    fn command(&mut self, command: Command, now: Instant) {
        self.now = now;
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                self.request(kind.as_str(), seq, &target, &props);
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } => self.heard(seq, &props),
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                if kind == "components" && has(&props, "version") =>
            {
                (self.work)(Job::Scan);
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if local(&target) == ALL => match kind.as_str() {
                "look-up" => self.look_up(&props),
                // Someone has put another one there.
                "look-again" => (self.work)(Job::Scan),
                "arrange" => self.set("order", list(get(&props, "ids").unwrap_or_default())),
                "use" => {
                    let id = get(&props, "id").unwrap_or_default().to_owned();
                    if library::is_id(&id) {
                        let mut off = self.off.clone();
                        off.retain(|o| *o != id);
                        off.extend(has(&props, "off").then_some(id));
                        self.set("off", off);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}

/// Reads dictionaries for as long as someone wants that
fn read(jobs: &mpsc::Receiver<Job>, folders: &Folders, tell: impl Fn(Input)) {
    let mut library = Library::default();
    loop {
        let job = match library.is_open() {
            true => jobs.recv_timeout(UNUSED),
            false => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match job {
            Ok(Job::Scan) => tell(Input::Scanned(folders.scan())),
            Ok(Job::Use(all)) => library.set(all),
            Ok(Job::Do(number, task)) => tell(Input::Answer(number, library.answer(&task))),
            Err(RecvTimeoutError::Timeout) => library.close(),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Until the input ends
pub fn run(io: Io, _: Vec<String>) -> i32 {
    let folders = Folders::new();
    let (sender, inputs) = mpsc::channel();
    let (work, jobs) = mpsc::channel();
    let (from, answers) = (folders.clone(), sender.clone());
    // Nobody listens any more if everything ends.
    std::thread::spawn(move || read(&jobs, &from, |input| drop(answers.send(input))));
    let out = SharedOut::new(io.output);
    let mut service = Service::new(out, folders, move |job| drop(work.send(job)));
    service.start();
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        let _ = sender.send(Input::End);
    });
    loop {
        let wait = service.next_wait().map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => {
                let now = Instant::now();
                // Some are called what their languages are.
                if byo_kit::formats::is_new(&commands) {
                    (service.work)(Job::Scan);
                }
                commands.into_iter().for_each(|c| service.command(c, now));
            }
            Ok(Input::Scanned(all)) => service.scanned(all),
            Ok(Input::Answer(number, answer)) => service.answer(number, answer),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return 0,
            Err(RecvTimeoutError::Timeout) => {}
        }
        service.wait(Instant::now());
    }
}

#[cfg(test)]
mod tests;
