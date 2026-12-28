//! Translates texts. `byo-assistant` does that, with the provider that people have chosen for the writing tools, see “Translations in
//! an app” in `ASSISTANT.md`. This is the window for it, and what was translated before.

mod draw;
mod store;
mod words;

use std::io;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, number};
use byo_kit::text_tools::TextTools;
use byo_kit::{detect, folders, share};

use store::{Entry, Store};
use words::{code_of, name_of, parts, targets};

const APP: &str = "org.byo.Translate";

const TEXT: &str = "text/plain;charset=utf-8";

/// How long nobody types until it is translated by itself
const PAUSE: Duration = Duration::from_millis(500);

/// Longer texts are only translated if someone wants that, as it takes a while each time.
const LIVE: usize = 2_000;

/// Files that are larger than this aren't opened.
const LARGEST: u64 = 1 << 20;

const FILTERS: &str = "Text:*.txt *.md *.markdown;All:*";

enum Input {
    Commands(Vec<Command>),
    End,
}

/// What is in the sidebar
#[derive(Debug, Clone, Copy, PartialEq)]
enum List {
    History,
    Favorites,
    Phrases,
}

/// Where it is with the translation
#[derive(Debug, Clone, PartialEq)]
enum State {
    /// It fits the text, or both are empty.
    Done,
    /// The text or a language is another one since.
    Old,
    Working(Work),
    /// Why it didn't work, for people
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
struct Work {
    /// The number of the request
    seq: u64,
    /// The parts that are still to do, the next one first. That one was asked for.
    left: Vec<String>,
    done: String,
    /// What is translated, as it was when it began
    what: Entry,
    is_local: bool,
}

struct Translate {
    out: SharedOut,
    client: String,
    is_open: bool,
    width: f64,
    tools: TextTools,
    /// It has said that the text wouldn't stay on this computer, although the provider is here.
    leaves: bool,
    text: String,
    /// The language of the text, if someone has chosen it
    from: Option<String>,
    detected: Option<&'static str>,
    /// The one that the field was told
    lang: &'static str,
    to: String,
    result: String,
    /// Who made it
    who: String,
    state: State,
    /// When it is translated by itself
    due: Option<Instant>,
    /// What this text was when it was translated last, as long as someone goes on with it
    last: Option<Entry>,
    store: Store,
    list: List,
    has_side: bool,
    /// What went wrong with a file
    trouble: Option<String>,
    copied: Option<(String, String)>,
    next: u64,
    bar: Parts,
    side: Parts,
    top: Parts,
    main: Parts,
    source_foot: Parts,
    result_foot: Parts,
    titles: Parts,
    /// What the field for the translation has
    shown_result: String,
}

/// A name for the system's language, or another one if that is what most texts are in anyway
fn first_target() -> String {
    let own = byo_kit::language::main_part(&byo_kit::language::system());
    match name_of(&own) {
        Some(name) if name != "English" => name,
        _ => "Spanish",
    }
    .to_owned()
}

impl Translate {
    fn new(out: SharedOut, client: String, store: Store) -> Self {
        out.batch(|em| {
            em.observe_many(&["writing-tools", "dictionary", "speech"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let to = match store.to.is_empty() {
            true => first_target(),
            false => store.to.clone(),
        };
        Self {
            out,
            client,
            is_open: false,
            width: 0.0,
            tools: TextTools::default(),
            leaves: false,
            text: String::new(),
            from: None,
            detected: None,
            lang: "",
            to,
            result: String::new(),
            who: String::new(),
            state: State::Done,
            due: None,
            last: None,
            store,
            list: List::History,
            has_side: false,
            trouble: None,
            copied: None,
            next: 0,
            bar: Parts::default(),
            side: Parts::default(),
            top: Parts::default(),
            main: Parts::default(),
            source_foot: Parts::default(),
            result_foot: Parts::default(),
            shown_result: String::new(),
            titles: Parts::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn open(&mut self, seat: &str) {
        if self.is_open {
            let seat = (!seat.is_empty()).then(|| val("seat", seat));
            return self.page(|page| page.message("activate", "w", seat.as_slice()));
        }
        self.is_open = true;
        self.page(draw::window);
        self.draw();
        self.page(|page| page.focus("source", seat));
    }

    fn close(&mut self) {
        self.is_open = false;
        self.cancel();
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

    // -- Who does it ---------------------------------------------------------------

    /// Who gets the text, if it leaves this computer
    fn who_gets_it(&self) -> Option<&str> {
        get(self.tools.about_writer(), "who")
    }

    /// Whether it may be translated without anyone asking for it: only if it stays here, and costs nothing
    fn is_live(&self) -> bool {
        self.tools.writer().is_some() && self.who_gets_it().is_none() && !self.leaves
    }

    fn languages(&self) -> Vec<String> {
        targets(get(self.tools.about_writer(), "languages").unwrap_or_default())
    }

    /// The language of the text, if anyone knows it
    fn source(&self) -> Option<&str> {
        let detected = self.detected.and_then(name_of);
        self.from.as_deref().or(detected)
    }

    fn now(&self) -> Entry {
        Entry {
            from: self.source().unwrap_or_default().to_owned(),
            to: self.to.clone(),
            text: self.text.clone(),
            result: self.result.clone(),
            is_favorite: false,
        }
    }

    /// What is shown, if it is a translation of the text
    fn finished(&self) -> Option<Entry> {
        let is_done = self.state == State::Done && !self.result.trim().is_empty();
        is_done.then(|| self.now())
    }

    // -- Translating -----------------------------------------------------------------

    fn cancel(&mut self) {
        self.due = None;
        if matches!(self.state, State::Working(_)) {
            self.state = State::Old;
            let to = format!("{}:main", self.client);
            if let Some(place) = self.tools.writer() {
                self.page(|page| page.message("stop", place, &[val("for", to)]));
            }
        }
    }

    /// The text or a language is another one now.
    fn changed(&mut self) {
        self.cancel();
        if self.from.is_none() {
            let usual = byo_kit::language::main_part(&byo_kit::language::system());
            self.detected = detect::detect(&self.text, &usual);
        }
        // Spelling is checked in that.
        let lang = self.source().and_then(code_of).unwrap_or_default();
        if lang != self.lang {
            self.lang = lang;
            self.page(|page| page.patch("text-field", "source", &[val("lang", lang)]));
        }
        if self.text.trim().is_empty() {
            self.result.clear();
            self.who.clear();
            self.state = State::Done;
            // What comes now is another text.
            self.last = None;
        } else {
            self.state = State::Old;
            let is_short = self.text.chars().count() <= LIVE;
            self.due = (self.is_live() && is_short).then(|| Instant::now() + PAUSE);
        }
        self.draw();
    }

    /// Whether there is something to do that only happens if someone wants it
    fn can_translate(&self) -> bool {
        let is_new = matches!(self.state, State::Old | State::Failed(_));
        is_new && self.tools.writer().is_some() && !self.text.trim().is_empty()
    }

    fn begin(&mut self, is_local: bool, seat: &str) {
        self.due = None;
        if !self.can_translate() {
            return;
        }
        let work = Work {
            seq: 0,
            left: parts(&self.text).into_iter().map(str::to_owned).collect(),
            done: String::new(),
            what: self.now(),
            is_local,
        };
        self.go_on(work, seat);
        self.draw();
    }

    /// Ask for the next part.
    fn go_on(&mut self, mut work: Work, seat: &str) {
        // Nobody can translate empty lines.
        while work.left.first().is_some_and(|p| p.trim().is_empty()) {
            work.done += &work.left.remove(0);
        }
        let Some(part) = work.left.first() else {
            return self.finish(work);
        };
        let Some(place) = self.tools.writer() else {
            self.state = State::Old;
            return;
        };
        self.next += 1;
        work.seq = self.next;
        let mut props = vec![
            val("text", part.as_str()),
            val("language", work.what.to.as_str()),
            val("for", format!("{}:main", self.client)),
        ];
        let from = &work.what.from;
        props.extend((!from.is_empty()).then(|| val("from", from.as_str())));
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        props.extend(work.is_local.then(|| flag("local")));
        self.out
            .batch(|em| em.request("translate", work.seq, place, &props));
        self.state = State::Working(work);
    }

    fn finish(&mut self, work: Work) {
        self.result = work.done;
        self.state = State::Done;
        let new = Entry {
            result: self.result.clone(),
            ..work.what
        };
        self.store.add(new.clone(), self.last.as_ref());
        self.last = Some(new);
        self.save();
    }

    fn save(&mut self) {
        if let Err(e) = self.store.save() {
            tracing::warn!("the history can't be saved: {e}");
        }
    }

    /// Something of the translation is there.
    fn partly(&mut self, props: &[Prop]) {
        let State::Working(work) = &self.state else {
            return;
        };
        if get(props, "request") == Some(work.seq.to_string().as_str()) {
            self.result = format!("{}{}", work.done, get(props, "text").unwrap_or_default());
            self.who = get(props, "who").unwrap_or_default().to_owned();
            self.draw();
        }
    }

    fn answered(&mut self, seq: u64, props: &[Prop]) {
        let State::Working(work) = &self.state else {
            return;
        };
        if work.seq != seq {
            return;
        }
        let mut work = work.clone();
        match get(props, "error") {
            None => {
                work.done += get(props, "text").unwrap_or_default();
                work.left.remove(0);
                self.result.clone_from(&work.done);
                self.who = get(props, "who").unwrap_or_default().to_owned();
                self.go_on(work, "");
            }
            Some("leaves") => {
                // From now on, there is a button.
                self.leaves = true;
                self.state = State::Old;
            }
            Some("cancelled") => self.state = State::Old,
            Some("off" | "unhandled") => {
                self.state = State::Failed("Translating isn’t available.".to_owned());
            }
            Some(why) => self.state = State::Failed(why.to_owned()),
        }
        self.draw();
    }

    // -- The text ----------------------------------------------------------------------

    /// Someone types. The field has to hear it back.
    fn typed(&mut self, text: &str) {
        let is_new = text != self.text;
        text.clone_into(&mut self.text);
        self.page(|page| page.patch("text-field", "source", &[val("value", text)]));
        if is_new {
            self.trouble = None;
            self.changed();
        }
    }

    /// Another text, from elsewhere
    fn put(&mut self, text: &str, from: Option<String>) {
        self.last = None;
        self.from = from;
        self.result.clear();
        self.who.clear();
        self.has_side = false;
        self.trouble = None;
        text.clone_into(&mut self.text);
        self.page(|page| page.patch("text-field", "source", &[val("value", text)]));
        self.changed();
    }

    /// One of the history
    fn show(&mut self, entry: Entry) {
        self.cancel();
        self.last = None;
        self.trouble = None;
        self.from = Some(entry.from).filter(|f| !f.is_empty());
        self.detected = None;
        (self.to, self.text, self.result) = (entry.to, entry.text, entry.result);
        self.who.clear();
        self.state = State::Done;
        self.has_side = false;
        let props = [val("value", self.text.as_str())];
        self.page(|page| page.patch("text-field", "source", &props));
        self.draw();
    }

    fn swap(&mut self) {
        let Some(from) = self.source().map(str::to_owned) else {
            return;
        };
        // Such as `Chinese` for `Simplified Chinese`
        let to = code_of(&self.to).and_then(name_of).unwrap_or(&self.to);
        let to = to.to_owned();
        match self.finished() {
            Some(entry) => self.show(Entry {
                from: to,
                to: from,
                text: entry.result,
                result: entry.text,
                is_favorite: false,
            }),
            None => {
                (self.from, self.to) = (Some(to), from);
                self.changed();
            }
        }
        self.keep_target();
    }

    fn keep_target(&mut self) {
        if self.store.to != self.to {
            self.store.to.clone_from(&self.to);
            self.save();
        }
    }

    fn read_file(&mut self, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let read = || -> Result<String, String> {
            let about = std::fs::metadata(path).map_err(|e| e.to_string())?;
            if !about.is_file() {
                return Err("It isn’t a file.".into());
            }
            if about.len() > LARGEST {
                return Err("It’s larger than 1 MB.".into());
            }
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            String::from_utf8(bytes).map_err(|_| "It isn’t plain text.".into())
        };
        match read() {
            Ok(text) => self.put(&text.replace("\r\n", "\n"), None),
            Err(why) => {
                self.trouble = Some(format!("“{name}” can’t be opened: {why}"));
                self.draw();
            }
        }
    }

    // -- What people do --------------------------------------------------------------------

    /// What is in the list, without phrases
    fn entries(&self) -> Vec<&Entry> {
        let all = self.store.entries.iter();
        match self.list {
            List::History => all.collect(),
            List::Favorites => all.filter(|e| e.is_favorite).collect(),
            List::Phrases => Vec::new(),
        }
    }

    fn choose(&mut self, row: Option<usize>) {
        let Some(row) = row else {
            return;
        };
        if self.list == List::Phrases {
            if let Some(draw::Row::Phrase(phrase)) = draw::phrases().nth(row) {
                self.put(phrase, Some("English".to_owned()));
            }
            return;
        }
        let entry = self.entries().get(row).map(|e| (*e).clone());
        if let Some(entry) = entry {
            self.show(entry);
        }
    }

    fn copy(&mut self, text: String, seat: &str) {
        self.next += 1;
        let id = format!("copy{}", self.next);
        let mut props = vec![val("types", TEXT)];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let old = self.copied.replace((id.clone(), text));
        self.page(|page| {
            page.put("clipboard", &id, &props);
            if let Some((old, _)) = old {
                page.remove("clipboard", &old);
            }
        });
    }

    fn speak(&self, text: &str, language: Option<&'static str>, seat: &str) {
        if self.tools.is_speaking() {
            if let Some((message, place)) = self.tools.message("stop-speaking") {
                self.page(|page| page.message(message, &place, &[]));
            }
            return;
        }
        let Some(place) = self.tools.reader() else {
            return;
        };
        let mut props = vec![val("text", text)];
        props.extend(language.map(|l| val("language", l)));
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.message("speak", place, &props));
    }

    fn can(&self, name: &str) -> bool {
        let has_text = !self.text.trim().is_empty();
        let has_result = !self.result.trim().is_empty();
        match name {
            "translate" => self.can_translate(),
            "swap" => self.source().is_some_and(|from| from != self.to),
            "speak-source" => has_text && self.tools.reader().is_some(),
            "speak-result" => has_result && self.tools.reader().is_some(),
            "copy-source" | "new" => has_text,
            "copy-result" => has_result,
            "favorite" | "share" => self.finished().is_some(),
            "forget" => {
                let known = self.finished();
                known.is_some_and(|e| self.store.entries.iter().any(|k| k.text == e.text))
            }
            "clear" => self.store.entries.iter().any(|e| !e.is_favorite),
            _ => true,
        }
    }

    /// Something from the menu, or a button. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can(name) {
            return false;
        }
        match name {
            "translate" => self.begin(false, seat),
            "swap" => self.swap(),
            "new" => {
                self.put("", None);
                self.page(|page| page.focus("source", seat));
            }
            "speak-source" => {
                let language = self.source().and_then(code_of);
                self.speak(&self.text, language, seat);
            }
            "speak-result" => self.speak(&self.result, code_of(&self.to), seat),
            "copy-source" => self.copy(self.text.clone(), seat),
            "copy-result" => self.copy(self.result.clone(), seat),
            "favorite" => {
                if let Some(entry) = self.finished() {
                    let is_favorite = self.store.is_favorite(&entry);
                    self.store.set_favorite(&entry, !is_favorite);
                    self.save();
                    self.draw();
                }
            }
            "forget" => {
                if let Some(entry) = self.finished() {
                    self.store.remove(&entry);
                    self.save();
                    self.put("", None);
                }
            }
            "clear" => self.page(|page| {
                Alert::new("Clear the history?")
                    .text("Favorites are kept.")
                    .danger("clear", "Clear History")
                    .cancel()
                    .parent("w")
                    .put("ask", page);
            }),
            "share" => {
                let what = vec![val("text", self.result.as_str())];
                self.page(|page| share::ask("share", "w", what, seat, page));
            }
            "open" => {
                let props = [
                    val("parent", "w"),
                    val("mode", "open"),
                    val("filters", FILTERS),
                ];
                self.page(|page| page.put("file-dialog", "file", &props));
            }
            "provider" => {
                self.next += 1;
                let (seq, props) = (self.next, [val("url", "byo-settings:writing")]);
                (self.out).batch(|em| em.request("open", seq, "apps:opener", &props));
            }
            "history" => self.show_list(List::History),
            "favorites" => self.show_list(List::Favorites),
            "phrases" => self.show_list(List::Phrases),
            "toolbar" => {
                let seat = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &seat));
            }
            "close" => self.close(),
            _ => return false,
        }
        true
    }

    fn show_list(&mut self, list: List) {
        self.list = list;
        self.has_side = self.is_narrow();
        self.draw();
    }

    // -- Commands ------------------------------------------------------------------------------

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let of = |name| get(props, name).unwrap_or_default();
        let seat = of("seat");
        match (id, kind) {
            ("main", "activate") => self.open(seat),
            ("main", "open") => {
                self.open(seat);
                if let Some(path) = of("paths").lines().next() {
                    self.read_file(Path::new(path));
                }
            }
            ("main", "share") => {
                self.open(seat);
                if of("text").trim().is_empty() {
                    return false;
                }
                self.put(of("text"), None);
            }
            ("main", "translating") => self.partly(props),
            ("w", "close") => self.close(),
            ("w", "configure") => {
                byo_kit::device::configured("w", props);
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", "w", &size));
                }
            }
            ("w", "activate") => {
                // On a phone, the keyboard would be on top of the translation.
                let is_read = byo_kit::device::is_phone("w") && !self.text.is_empty();
                let target = if is_read { "body" } else { "source" };
                self.page(|page| page.focus(target, seat));
            }
            ("nav", "back") => {
                self.has_side = true;
                self.draw();
            }
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("body", "keydown") => return self.key(props, seat),
            ("source", "input") => self.typed(of("value")),
            ("from", "change") => {
                self.from = Some(of("value").to_owned()).filter(|f| f != draw::DETECT);
                self.changed();
            }
            ("to", "change") if !of("value").is_empty() => {
                of("value").clone_into(&mut self.to);
                self.keep_target();
                // It is the same text in another language, so both are kept.
                self.last = None;
                self.changed();
            }
            ("which", "change") => {
                self.list = match of("value") {
                    "favorites" => List::Favorites,
                    "phrases" => List::Phrases,
                    _ => List::History,
                };
                self.draw();
            }
            ("list", "select") => self.choose(of("selected").parse().ok()),
            ("list", "range") => {}
            ("ask", "press") => {
                self.page(|page| page.remove("alert", "ask"));
                if Answer::of(props).button == "clear" {
                    self.store.clear();
                    self.save();
                    self.draw();
                }
            }
            ("file", "select") => {
                self.page(|page| page.remove("file-dialog", "file"));
                if let Some(path) = of("paths").lines().next() {
                    self.read_file(Path::new(path));
                }
            }
            ("file", _) => self.page(|page| page.remove("file-dialog", "file")),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            (_, "ping") => {}
            _ => {
                return match (id.split_once('-'), kind) {
                    (Some(("do" | "menu", name)), "press" | "activate") => self.act(name, seat),
                    _ => false,
                };
            }
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let found =
            items.find(|(_, _, keys)| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props));
        match found {
            Some((name, ..)) => self.act(name, seat),
            None if self.has_side && get(props, "key") == Some("Escape") => {
                self.has_side = false;
                self.draw();
                true
            }
            None => false,
        }
    }

    /// Something about who translates, looks words up or reads aloud
    fn learn(&mut self, kind: &str, id: &str, props: &[Prop], is_new: bool) {
        let before = self.tools.about_writer().to_vec();
        if !self.tools.learn(kind, id, props, is_new) {
            return;
        }
        if before != self.tools.about_writer() {
            // It could be another provider, which nothing may be sent to by itself before we know more about it.
            self.leaves = false;
            if self.state == State::Old && self.is_live() {
                self.due = Some(Instant::now() + PAUSE);
            }
            if !self.is_live() {
                self.due = None;
            }
        }
        self.draw();
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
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
                kind, seq, targets, ..
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let target = target.rsplit(':').next().unwrap_or_default();
                let copied = self.copied.as_ref().filter(|(id, _)| id == target);
                let answer = match (kind.as_str(), copied) {
                    ("paste", Some((_, text))) => vec![val("type", TEXT), val("text", &**text)],
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "translate" => self.answered(seq, &props),
            Command::Upsert { kind, id, props } => self.learn(&kind, &id, &props, true),
            Command::Patch { kind, id, props } => self.learn(&kind, &id, &props, false),
            Command::Destroy { kind, id } => {
                if self.tools.forget(&kind, &id) {
                    // Whoever did it can't answer any more.
                    if kind == "writing-tools" {
                        self.due = None;
                        if matches!(self.state, State::Working(_)) {
                            self.state = State::Old;
                        }
                    }
                    self.draw();
                }
            }
            _ => {}
        }
        true
    }

    fn wait(&mut self, now: Instant) {
        if self.due.is_some_and(|due| due <= now) {
            self.due = None;
            if self.is_live() {
                self.begin(true, "");
            }
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "translate".into());
    let path = folders::data().join("byo-os/translate/history.json");
    let store = Store::load(&path).unwrap_or_else(|e| {
        // It stays as it is, as someone may be able to repair it.
        tracing::warn!("{} can't be read: {e}", path.display());
        Store::default()
    });
    let mut translate = Translate::new(SharedOut::new(io::stdout()), client, store);
    translate.open("");
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    loop {
        let input = match translate.due {
            Some(due) => inputs.recv_timeout(due.saturating_duration_since(Instant::now())),
            None => inputs.recv().map_err(RecvTimeoutError::from),
        };
        match input {
            Ok(Input::Commands(commands)) => {
                if !commands.into_iter().all(|c| translate.command(c)) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => translate.wait(Instant::now()),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;
