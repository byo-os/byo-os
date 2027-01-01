//! Looks up words. `byo-dictionary` does that, see `DICTIONARY.md`. This is the window for it, and where people get
//! dictionaries, and choose which of them count.

mod downloads;
mod draw;

use std::collections::HashMap;
use std::sync::mpsc;

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::copied::Copied;
use byo_kit::dictionary::{self, Article, Installed, word_of};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, number};
use byo_kit::tr;
use byo_kit::{component, form, routes, share};

use downloads::{Downloads, Said};

const APP: &str = "org.byo.Dictionary";

/// How many words are in the list
const WORDS: usize = 300;

/// How many of those that were looked up are kept, until the app ends
const RECENT: usize = 50;

enum Input {
    Commands(Vec<Command>),
    Download(Said),
    End,
}

/// What is shown next to the list
#[derive(Debug, Clone, PartialEq)]
enum Place {
    Start,
    Word(String),
    /// Those that are installed, and those that one can get
    Dictionaries,
}

/// What was asked for
#[derive(Debug, Clone, PartialEq)]
enum Asked {
    Dictionaries,
    Words,
    /// This word
    Article(String),
    /// What a dictionary that is removed was called
    Remove(String),
}

/// What there is about the word that is shown
#[derive(Debug, Clone, PartialEq)]
struct Found {
    word: String,
    articles: Vec<Article>,
    /// What could have been meant, if there is nothing
    near: Vec<String>,
}

struct Lexicon {
    out: SharedOut,
    is_open: bool,
    width: f64,
    languages: Vec<String>,
    /// The object that knows everything, once it is there
    service: Option<String>,
    /// All dictionaries, once we have heard which there are
    installed: Option<Vec<Installed>>,
    downloads: Downloads,
    place: Place,
    past: Vec<Place>,
    future: Vec<Place>,
    /// The last word was chosen in the list, so the next one there takes its place in the history.
    is_from_list: bool,
    /// What is in the field
    text: String,
    /// Words that start with it
    words: Vec<String>,
    recent: Vec<String>,
    found: Option<Found>,
    /// How often another article was drawn, for its IDs
    round: usize,
    /// The words in it that can be pressed
    links: Vec<String>,
    /// Which rows the list wants
    range: (usize, usize),
    /// If there is no space for both, whether it is the list that is shown
    has_side: bool,
    /// The dictionary that someone is asked about, before it is removed
    removing: Option<String>,
    /// What went wrong with one
    trouble: Option<String>,
    /// The `clipboard` object that we have made, and what is in it
    copied: Copied,
    asked: HashMap<u64, Asked>,
    next: u64,
    bar: Parts,
    side: Parts,
    main: Parts,
    titles: Parts,
}

impl Lexicon {
    fn new(out: SharedOut, languages: Vec<String>) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe("dictionary")?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        Self {
            out,
            is_open: false,
            width: 0.0,
            languages,
            service: None,
            installed: None,
            downloads: Downloads::default(),
            place: Place::Start,
            past: Vec::new(),
            future: Vec::new(),
            is_from_list: false,
            text: String::new(),
            words: Vec::new(),
            recent: Vec::new(),
            found: None,
            round: 0,
            links: Vec::new(),
            range: (0, 60),
            has_side: false,
            removing: None,
            trouble: None,
            copied: Copied::default(),
            asked: HashMap::new(),
            next: 0,
            bar: Parts::default(),
            side: Parts::default(),
            main: Parts::default(),
            titles: Parts::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn open(&mut self, seat: &str) {
        if self.is_open {
            let seat = (!seat.is_empty()).then(|| val("seat", seat));
            return self.page(|page| page.message("activate", "w", seat.as_slice()));
        }
        self.is_open = true;
        self.page(draw::window);
        self.draw();
        self.page(|page| page.focus("find", seat));
    }

    fn close(&mut self) {
        self.is_open = false;
        self.downloads.stop(&self.out);
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// What is in the list: words that start with what is typed, or else those of before
    fn list(&self) -> &[String] {
        match self.text.trim() {
            "" => &self.recent,
            _ => &self.words,
        }
    }

    fn row(&self) -> Option<usize> {
        let Place::Word(word) = &self.place else {
            return None;
        };
        self.list().iter().position(|w| w == word)
    }

    /// Whether we have heard that there is nothing to look words up in
    fn is_empty(&self) -> bool {
        self.installed.as_ref().is_some_and(Vec::is_empty)
    }

    // -- The service ------------------------------------------------------------

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) {
        let Some(service) = &self.service else {
            return;
        };
        self.next += 1;
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, service, props));
        // Only the last answer counts.
        let is_same = |a: &Asked| std::mem::discriminant(a) == std::mem::discriminant(&asked);
        if !matches!(asked, Asked::Remove(_)) {
            self.asked.retain(|_, a| !is_same(a));
        }
        self.asked.insert(seq, asked);
    }

    fn tell(&self, kind: &str, props: &[Prop]) {
        if let Some(service) = &self.service {
            self.page(|page| page.message(kind, service, props));
        }
    }

    /// Something about the dictionaries is different, so everything is asked again.
    fn changed(&mut self) {
        self.ask("dictionaries", &[], Asked::Dictionaries);
        self.search();
        self.load();
    }

    fn search(&mut self) {
        let text = self.text.trim().to_owned();
        if !text.is_empty() {
            let props = [val("text", text), val("count", WORDS.to_string())];
            self.ask("words", &props, Asked::Words);
        }
    }

    fn load(&mut self) {
        if let Place::Word(word) = &self.place {
            let word = word.clone();
            self.ask("define", &[val("text", &*word)], Asked::Article(word));
        }
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        let error = get(props, "error");
        match asked {
            Asked::Remove(name) => {
                self.trouble =
                    error.map(|e| tr!("Couldn’t remove “{name}”: {error}", name, error = e));
                if error.is_none() {
                    // Settings shows it, too.
                    self.page(|page| page.message("look", component::SERVICE, &[]));
                }
            }
            _ if error.is_some() => return,
            Asked::Dictionaries => self.installed = Some(Installed::read(props)),
            Asked::Words => self.words = lines(props, "words"),
            Asked::Article(word) => {
                let articles = dictionary::read(get(props, "articles").unwrap_or_default());
                if !articles.is_empty() && !self.recent.contains(&word) {
                    self.recent.insert(0, word.clone());
                    self.recent.truncate(RECENT);
                }
                let found = Found {
                    word,
                    articles,
                    near: lines(props, "near"),
                };
                if self.found.as_ref() != Some(&found) {
                    self.round += 1;
                    self.found = Some(found);
                }
            }
        }
        self.draw();
    }

    // -- Going somewhere ----------------------------------------------------------

    fn show(&mut self, place: Place) {
        self.has_side = false;
        self.is_from_list = false;
        if self.place != place {
            self.place = place;
            self.load();
        }
        self.draw();
    }

    fn go(&mut self, place: Place) {
        if self.place != place {
            let old = std::mem::replace(&mut self.place, place.clone());
            if old != Place::Start {
                self.past.push(old);
            }
            self.future.clear();
            self.load();
        }
        self.show(place);
    }

    fn look_up(&mut self, word: &str) {
        let word = word.trim();
        if !word.is_empty() {
            self.go(Place::Word(word.to_owned()));
        }
    }

    /// Someone goes through the list, maybe with keys, so not each word on the way is one to go back to.
    fn choose(&mut self, row: Option<usize>) {
        let Some(word) = row.and_then(|r| self.list().get(r).cloned()) else {
            return;
        };
        match self.is_from_list {
            true => self.show(Place::Word(word)),
            false => self.look_up(&word),
        }
        self.is_from_list = true;
    }

    fn route(&self) -> String {
        match &self.place {
            Place::Start => "/".to_owned(),
            Place::Word(word) => routes::of(["words", word]),
            Place::Dictionaries => routes::of(["dictionaries"]),
        }
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let place = match routes::parts(route).as_deref() {
            Some([]) => Place::Start,
            Some([kind, word]) if kind == "words" && !word.trim().is_empty() => {
                Place::Word(word.trim().to_owned())
            }
            Some([kind]) if kind == "dictionaries" => Place::Dictionaries,
            _ => return false,
        };
        self.go(place);
        true
    }

    fn step(&mut self, is_back: bool) -> bool {
        let (from, to) = match is_back {
            true => (&mut self.past, &mut self.future),
            false => (&mut self.future, &mut self.past),
        };
        let Some(place) = from.pop() else {
            return false;
        };
        if self.place != Place::Start {
            to.push(self.place.clone());
        }
        self.show(place);
        true
    }

    // -- What people do -------------------------------------------------------------

    /// The article that is shown, if there is one
    fn article(&self) -> Option<&Found> {
        let found = self.found.as_ref().filter(|f| !f.articles.is_empty());
        found.filter(|f| self.place == Place::Word(f.word.clone()))
    }

    fn copy(&mut self, seat: &str) -> bool {
        let Some(text) = self.article().map(|f| dictionary::plain(&f.articles)) else {
            return false;
        };
        let mut page = Page::new(());
        self.copied.put(&mut page, text, seat);
        page.send(&self.out);
        true
    }

    fn share(&self, seat: &str) -> bool {
        let Some(found) = self.article() else {
            return false;
        };
        let text = dictionary::plain(&found.articles);
        let what = vec![val("text", text), val("title", &*found.word)];
        self.page(|page| share::ask("share", "w", what, seat, page));
        true
    }

    /// Something from the menu or the toolbar. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        match name {
            "share" => return self.share(seat),
            "copy" => return self.copy(seat),
            "back" => return self.step(true),
            "forward" => return self.step(false),
            "find" => self.page(|page| page.focus("find", seat)),
            "dictionaries" if self.place != Place::Dictionaries => self.go(Place::Dictionaries),
            // The button is also how to leave it.
            "dictionaries" => {
                if !self.step(true) {
                    self.show(Place::Start);
                }
            }
            "toolbar" => {
                let seat = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &seat));
            }
            "close" => self.close(),
            _ => return false,
        }
        true
    }

    /// The field takes what we say for old, unless it hears back everything that is typed.
    fn set_field(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        // On a phone, one only sees a button while nobody types.
        let selected = match text.is_empty() {
            true => Prop::remove("selected"),
            false => flag("selected"),
        };
        self.page(|page| {
            page.patch("text-field", "find", &[val("value", text)]);
            page.patch("toolbar-item", "search", &[selected]);
        });
    }

    fn typed(&mut self, text: &str) {
        let is_new = text != self.text;
        self.set_field(text);
        if is_new {
            self.is_from_list = false;
            self.has_side = self.is_narrow() && !text.trim().is_empty();
            self.search();
            self.draw();
        }
    }

    /// Someone has put the dictionaries into another order. It counts at once, and the service says it again.
    fn arrange(&mut self, props: &[Prop]) {
        let (rows, _) = form::reordered(props);
        let ids: Vec<String> = rows
            .iter()
            .filter_map(|r| r.strip_prefix("dict-"))
            .map(str::to_owned)
            .collect();
        if let Some(all) = &mut self.installed {
            all.sort_by_key(|d| ids.iter().position(|id| *id == d.id).unwrap_or(usize::MAX));
        }
        self.tell("arrange", &[val("ids", ids.join("\n"))]);
        self.draw();
    }

    fn switch(&mut self, id: &str, is_on: bool) {
        let all = self.installed.iter_mut().flatten();
        for of in all.filter(|d| d.id == id) {
            of.is_on = is_on;
        }
        let mut props = vec![val("id", id)];
        props.extend((!is_on).then(|| flag("off")));
        self.tell("use", &props);
        self.draw();
    }

    fn remove(&mut self, id: &str) {
        let one = self.installed.iter().flatten().find(|d| d.id == id);
        if let Some(name) = one.filter(|d| d.is_own).map(|d| d.name.clone()) {
            self.removing = Some(id.to_owned());
            self.page(|page| draw::ask_to_remove(&name, page));
        }
    }

    fn answered(&mut self, button: &str) {
        self.page(|page| page.remove("alert", "ask"));
        let Some(id) = self.removing.take().filter(|_| button == "remove") else {
            return;
        };
        let one = self.installed.iter().flatten().find(|d| d.id == id);
        let name = one.map(|d| d.name.clone()).unwrap_or_default();
        self.trouble = None;
        self.ask("remove", &[val("id", id)], Asked::Remove(name));
    }

    // -- Commands -------------------------------------------------------------------

    /// What the app was opened with
    fn open_with(&mut self, url: &str, seat: &str) {
        if let Some(word) = word_of(url) {
            self.look_up(&word);
        }
        self.open(seat);
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if self.downloads.event(kind, id, &self.out) {
            self.draw();
            return true;
        }
        let of = |name| get(props, name).unwrap_or_default();
        let seat = of("seat");
        let at = |name| Some(number(props, name)?.max(0.0) as usize);
        match (id, kind) {
            ("main", "open") => self.open_with(of("url"), seat),
            ("main", "activate") => self.open(seat),
            ("main", "action") if of("name") == "dictionaries" => {
                self.open(seat);
                self.go(Place::Dictionaries);
            }
            ("w", "close") => self.close(),
            ("w", "configure") => {
                byo_kit::device::configured("w", props);
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => {
                // On a phone, that brings up the keyboard, which would be on top of what someone reads.
                let is_read = byo_kit::device::is_phone("w") && self.place != Place::Start;
                let target = if is_read { "body" } else { "find" };
                self.page(|page| page.focus(target, seat));
            }
            ("nav", "navigate") => return self.go_to(get(props, "route").unwrap_or_default()),
            ("nav", "back") => {
                // It is the only button to go back in a narrow window. A word from the list leads back to it, and one from an
                // article to that one.
                if self.is_from_list || !self.step(true) {
                    self.has_side = true;
                    self.draw();
                }
            }
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("body", "keydown") if self.has_side && of("key") == "Escape" => {
                self.has_side = false;
                self.draw();
            }
            ("body", "keydown") => return self.key(props, seat),
            ("find-box", "keydown") => match of("key") {
                "ArrowDown" if !self.list().is_empty() => {
                    self.page(|page| page.focus("words", seat));
                }
                "Enter" => {
                    let text = self.text.clone();
                    self.look_up(&text);
                }
                "Escape" if !self.text.is_empty() => self.typed(""),
                _ => return false,
            },
            ("find", "input") => self.typed(of("value")),
            ("words", "range") => {
                let last = at("last").map_or(0, |l| l.saturating_add(1));
                self.range = (at("first").unwrap_or(0), last);
                self.draw();
            }
            ("words", "select") => self.choose(of("selected").parse().ok()),
            ("words", "open") => self.choose(at("index")),
            ("installed", "reorder") => self.arrange(props),
            ("ask", "press") => self.answered(Answer::of(props).button),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            (_, "ping") => {}
            _ => return self.press(kind, id, props),
        }
        true
    }

    fn press(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let start = draw::article_id(self);
        if kind == "pointerdown" {
            let word = dictionary::pressed(&start, &self.links, id, props).cloned();
            return word.is_some_and(|word| {
                self.look_up(&word);
                true
            });
        }
        match (id.split_once('-'), kind) {
            (Some(("do" | "menu", name)), "press" | "activate") => return self.act(name, seat),
            (Some(("use", id)), "change") => {
                let is_on = get(props, "checked") == Some("true");
                self.switch(id, is_on);
            }
            (Some(("drop", id)), "press") => self.remove(id),
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let found = byo_kit::menus::pressed(&draw::MENUS, props);
        match found {
            Some(name) => self.act(name, seat),
            None => false,
        }
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        if byo_kit::formats::is_new(std::slice::from_ref(&command)) {
            self.draw();
            return true;
        }
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return !(kind.as_str() == "quit" && id == "main") && self.is_open;
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = self.copied.answer(kind.as_str(), &target, &props);
                let answer = answer.unwrap_or_else(|| vec![val("error", "unhandled")]);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
                }
            }
            Command::Upsert { kind, id, .. } if kind == "dictionary" => {
                self.service = Some(id.to_string());
                self.changed();
            }
            Command::Patch { kind, .. } if kind == "dictionary" => self.changed(),
            Command::Destroy { kind, .. } if kind == "dictionary" => {
                self.service = None;
                self.asked.clear();
            }
            _ => {}
        }
        true
    }

    fn heard(&mut self, said: Said) {
        if self.downloads.hear(said, &self.out) {
            self.tell("look-again", &[]);
        }
        self.draw();
    }
}

fn lines(props: &[Prop], name: &str) -> Vec<String> {
    let text = get(props, name).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let out = SharedOut::new(io.output);
    let mut lexicon = Lexicon::new(out, downloads::system_languages());
    let said = sender.clone();
    lexicon
        .downloads
        .tell(move |what| drop(said.send(Input::Download(what))));
    match args.first().map(String::as_str) {
        Some("--dictionaries") => {
            lexicon.open("");
            lexicon.go(Place::Dictionaries);
        }
        url => lexicon.open_with(url.unwrap_or_default(), ""),
    }
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        let _ = sender.send(Input::End);
    });
    for input in inputs {
        match input {
            Input::Commands(commands) => {
                if !commands.into_iter().all(|c| lexicon.command(c)) {
                    break;
                }
            }
            Input::Download(said) => lexicon.heard(said),
            Input::End => break,
        }
    }
    // Nothing goes on without the window.
    lexicon.downloads.stop(&lexicon.out);
    0
}

#[cfg(test)]
mod tests;
