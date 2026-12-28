//! Who dictates into which field, and what is still being turned into text. See `DICTATION.md`.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_capture::sound;
use byo_kit::alert::{Alert, Answer};
use byo_kit::component::list::{self, Entry};
use byo_kit::floating;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts, flag_if};
use byo_kit::props::{get, has};
use byo_speech::language::{self, LANGUAGES, main_part};
use byo_speech::setup::{self, Outcome, Setup};

use crate::draw::{self, BARS, PANEL, Shown};
use crate::listen::{Heard, Listener};

const APP: &str = "byo-dictation";

/// The object that takes messages
const ID: &str = "main";

/// The input method that there is while someone dictates
const METHOD: &str = "voice";

/// The settings, in the domain `dictation`, and what they are by default
const SETTINGS: [(&str, &str); 4] = [
    ("enabled", "false"),
    ("shortcut", "Control*2"),
    ("language", "system"),
    ("model", "balanced"),
];

pub const MODELS: [&str; 3] = ["fast", "balanced", "accurate"];

/// How long someone can say nothing until it ends
const SILENCE: Duration = Duration::from_secs(30);

/// How long nothing can have the focus, such as while a window opens
const LOST: Duration = Duration::from_millis(700);

/// How long it waits for someone to choose a field
const CHOOSING: Duration = Duration::from_secs(20);

/// How long a microphone can give nothing but zeros
const DEAD: Duration = Duration::from_secs(4);

/// How long the answer to what is before the caret can take
const PATIENCE: Duration = Duration::from_millis(600);

/// How often the levels change
const OFTEN: Duration = Duration::from_millis(60);

/// What to recognize, and with what
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub index: u64,
    pub program: PathBuf,
    pub model: PathBuf,
    pub language: String,
    pub samples: Vec<f32>,
}

/// What takes long, and happens elsewhere. The answers come as [`Input`](crate::Input).
pub trait Work {
    /// Turn the microphone on.
    fn listen(&mut self, run: u64);
    /// Turn it off.
    fn deafen(&mut self);
    /// They are recognized one after the other.
    fn recognize(&mut self, job: Job);
    /// The program and the file with the model, if they are there
    fn tools(&self, model: &str) -> Option<(PathBuf, PathBuf)>;
    fn tell(&self) -> setup::Tell;
}

/// What the program and a model are called in the list of what can be installed
pub fn needed(model: &str) -> Vec<&'static Entry> {
    let model = format!("speech-model-{model}");
    let all = ["whisper", model.as_str()];
    all.iter().filter_map(|id| list::find(id)).collect()
}

struct Session {
    run: u64,
    seat: String,
    /// The field that has the focus. The panel says that one has to choose it otherwise.
    target: Option<String>,
    /// When it lost the focus, or when all of this began
    without_since: Instant,
    /// `None` until the microphone is on
    listener: Option<Listener>,
    is_opening: bool,
    opened: Instant,
    last_said: Instant,
    levels: VecDeque<f32>,
    has_new_levels: bool,
    /// Which field each part that isn't text yet is for
    pending: HashMap<u64, String>,
    /// What will be inserted, in this order
    ready: VecDeque<(String, String)>,
    /// The first of those waits for the answer to this, until then
    question: Option<(u64, Instant)>,
    /// The microphone is off. Only what was said until then is still being written.
    is_ending: bool,
}

pub struct Service {
    out: SharedOut,
    work: Box<dyn Work>,
    settings: HashMap<String, String>,
    session: Option<Session>,
    run: u64,
    question: u64,
    /// Of the next part that is recognized. None is used twice.
    index: u64,
    setup: Option<Setup>,
    /// Who wants to dictate once everything is there
    waiting: Option<String>,
    told: Option<Vec<Prop>>,
    shortcut: Option<String>,
    has_frame: bool,
    drawn: Parts,
    drew_levels: Instant,
}

/// Whether there is no space between words
fn is_wide(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{ff00}'..='\u{ff60}')
}

/// `text` with a space in front of it if it follows a word or a sentence
fn joined(before: &str, text: &str) -> String {
    let (last, first) = (before.chars().next_back(), text.chars().next());
    let is_apart = match (last, first) {
        (Some(last), Some(first)) => {
            let opens = matches!(
                last,
                '(' | '[' | '{' | '“' | '‘' | '„' | '«' | '/' | '-' | '@' | '#'
            );
            last.is_whitespace()
                || opens
                || is_wide(last)
                || is_wide(first)
                || first.is_whitespace()
                || matches!(first, '.' | ',' | '!' | '?' | ';' | ':' | ')')
        }
        _ => true,
    };
    match is_apart {
        true => text.to_owned(),
        false => format!(" {text}"),
    }
}

/// What someone says to begin a new line. Only alone, as it could be a part of a sentence otherwise.
fn command(text: &str, language: &str) -> Option<&'static str> {
    let words = text
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    match words.as_str() {
        "new line" | "newline" if matches!(language, "en" | "auto") => Some("\n"),
        "new paragraph" if matches!(language, "en" | "auto") => Some("\n\n"),
        _ => None,
    }
}

/// What the recognizer calls a language that is set: `system`, `auto` or a code
fn recognizer_language(setting: &str) -> String {
    let code = match setting {
        "auto" => return "auto".to_owned(),
        "system" | "" => main_part(&language::system()),
        code => main_part(code),
    };
    match LANGUAGES.iter().any(|(c, _)| *c == code) {
        true => code,
        false => "auto".to_owned(),
    }
}

impl Session {
    fn is_done(&self) -> bool {
        self.is_ending && self.pending.is_empty() && self.ready.is_empty()
    }
}

impl Service {
    pub fn new(out: SharedOut, work: Box<dyn Work>) -> Self {
        Self {
            out,
            work,
            settings: HashMap::new(),
            session: None,
            run: 0,
            question: 0,
            index: 0,
            setup: None,
            waiting: None,
            told: None,
            shortcut: None,
            has_frame: false,
            drawn: Parts::default(),
            drew_levels: Instant::now(),
        }
    }

    pub fn start(&mut self) {
        self.out.batch(|em| {
            for (key, default) in SETTINGS {
                let props = [
                    val("domain", "dictation"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            Ok(())
        });
        self.tell();
    }

    fn setting(&self, key: &str) -> &str {
        self.settings.get(key).map_or("", String::as_str)
    }

    fn is_enabled(&self) -> bool {
        self.setting("enabled") == "true"
    }

    fn model(&self) -> &'static str {
        let chosen = self.setting("model");
        MODELS
            .into_iter()
            .find(|m| *m == chosen)
            .unwrap_or("balanced")
    }

    /// Say what goes on, and in which languages one can dictate.
    fn tell(&mut self) {
        let languages = LANGUAGES
            .iter()
            .map(|(code, name)| format!("{code}={name}"));
        let mut props = vec![val("languages", languages.collect::<Vec<_>>().join("\n"))];
        flag_if(&mut props, "listening", self.is_listening());
        if self.told.as_ref() != Some(&props) {
            self.out.batch(|em| em.upsert("dictation", ID, &props));
            self.told = Some(props);
        }
    }

    fn is_listening(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !s.is_ending)
    }

    /// The keys only do something if someone wants to dictate at all.
    fn set_shortcut(&mut self) {
        let keys = self.setting("shortcut");
        let is_wanted = self.is_enabled() && !matches!(keys, "" | "none");
        let new = is_wanted.then(|| keys.to_owned());
        if self.shortcut == new {
            return;
        }
        self.out.batch(|em| match &new {
            Some(keys) => em.upsert("shortcut", "start", &[val("keys", keys.as_str())]),
            None => em.destroy("shortcut", "start"),
        });
        self.shortcut = new;
    }

    // -- Until the microphone is on ----------------------------------------------

    /// Someone wants to dictate. Ask what has to be asked first.
    fn begin(&mut self, seat: &str) {
        if self.is_listening() {
            return;
        }
        if !self.is_enabled() {
            self.waiting = Some(seat.to_owned());
            let mut page = Page::new(());
            let mut alert = Alert::new("Allow Dictation to use the microphone?")
                .text("What you say is turned into text on this computer. It isn’t recorded or sent anywhere.")
                .button("deny", "Don’t Allow")
                .button("allow", "Allow");
            if !seat.is_empty() {
                alert = alert.with("seat", seat);
            }
            alert.put("ask", &mut page);
            return page.send(&self.out);
        }
        if self.work.tools(self.model()).is_none() {
            return self.install(seat, true);
        }
        let now = Instant::now();
        if let Some(session) = self.session.as_mut().filter(|s| s.seat == seat) {
            // The last words are still being written, and there are more.
            // It is another run, as the one before may still say that its microphone is gone.
            self.run += 1;
            session.run = self.run;
            session.is_ending = false;
            session.is_opening = session.target.is_some();
            session.without_since = now;
            if session.is_opening {
                self.work.listen(session.run);
            }
            return self.tell();
        }
        self.stop();
        self.run += 1;
        self.session = Some(Session {
            run: self.run,
            seat: seat.to_owned(),
            target: None,
            without_since: now,
            listener: None,
            is_opening: false,
            opened: now,
            last_said: now,
            levels: VecDeque::new(),
            has_new_levels: false,
            pending: HashMap::new(),
            ready: VecDeque::new(),
            question: None,
            is_ending: false,
        });
        // It hears about the field that has the focus.
        let props: Vec<Prop> = (!seat.is_empty())
            .then(|| val("seat", seat))
            .into_iter()
            .collect();
        self.out.batch(|em| em.upsert("ime", METHOD, &props));
        self.tell();
    }

    /// Open the window for what is missing. `begins` if someone wants to dictate right after.
    fn install(&mut self, seat: &str, begins: bool) {
        self.waiting = begins.then(|| seat.to_owned());
        if let Some(setup) = &mut self.setup {
            return setup.show(seat, &self.out);
        }
        let needed = needed(self.model());
        let tell = self.work.tell();
        self.setup = Setup::open("Dictation", APP, needed, tell, seat, &self.out);
        if self.setup.is_none() && self.work.tools(self.model()).is_none() {
            self.waiting = None;
            self.fail("The speech recognizer can’t be found.");
        }
    }

    pub fn heard_setup(&mut self, said: setup::Said) {
        if let Some(setup) = &mut self.setup {
            let outcome = setup.hear(said, &self.out);
            self.go_on(outcome);
        }
    }

    fn go_on(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Other | Outcome::GoesOn => {}
            Outcome::Done => {
                self.setup = None;
                if let Some(seat) = self.waiting.take() {
                    self.begin(&seat);
                }
            }
            Outcome::Closed => (self.setup, self.waiting) = (None, None),
        }
    }

    fn fail(&self, why: &str) {
        let mut page = Page::new(());
        let alert = Alert::new("Dictation isn’t available").text(why);
        alert.put("problem", &mut page);
        page.send(&self.out);
    }

    fn focus(&mut self, target: &str) {
        let Some(session) = self.session.as_mut().filter(|s| !s.is_ending) else {
            return;
        };
        if session.target.as_deref() != Some(target) {
            // What was said until now was for the other one.
            self.cut();
        }
        let Some(session) = &mut self.session else {
            return;
        };
        session.target = Some(target.to_owned());
        if session.listener.is_none() && !session.is_opening {
            session.is_opening = true;
            self.work.listen(session.run);
        }
    }

    fn blur(&mut self, target: &str) {
        if let Some(session) = &mut self.session
            && session.target.as_deref() == Some(target)
        {
            self.cut();
            if let Some(session) = &mut self.session {
                session.target = None;
                session.without_since = Instant::now();
            }
        }
    }

    // -- What the microphone hears ------------------------------------------------

    /// Whether it still waits for the microphone, for this run
    pub fn wants(&self, run: u64) -> bool {
        let session = self.session.as_ref();
        session.is_some_and(|s| s.run == run && !s.is_ending)
    }

    pub fn opened(&mut self, run: u64, result: Result<sound::Format, String>) {
        let Some(session) = self
            .session
            .as_mut()
            .filter(|s| s.run == run && !s.is_ending)
        else {
            return;
        };
        match result {
            Ok(format) => {
                let now = Instant::now();
                session.listener = Some(Listener::new(format.rate, format.channels));
                (session.opened, session.last_said) = (now, now);
            }
            Err(why) => {
                self.stop();
                self.fail(&why);
            }
        }
    }

    pub fn heard(&mut self, run: u64, heard: sound::Heard) {
        let Some(session) = self
            .session
            .as_mut()
            .filter(|s| s.run == run && !s.is_ending)
        else {
            return;
        };
        let samples = match heard {
            sound::Heard::Samples(samples) => samples,
            sound::Heard::Ended(why) => {
                self.finish();
                return self.fail(&why);
            }
        };
        let Some(listener) = &mut session.listener else {
            return;
        };
        let mut parts = Vec::new();
        for heard in listener.hear(&samples) {
            match heard {
                Heard::Level(level) => {
                    session.levels.push_back(level);
                    if session.levels.len() > BARS {
                        session.levels.pop_front();
                    }
                    session.has_new_levels = true;
                }
                Heard::Begins => session.last_said = Instant::now(),
                Heard::Said(samples) => parts.push(samples),
            }
        }
        for samples in parts {
            self.said(samples);
        }
    }

    /// Have it recognized, for the field that has the focus now.
    fn said(&mut self, samples: Vec<f32>) {
        let tools = self.work.tools(self.model());
        let language = recognizer_language(self.setting("language"));
        let Some(session) = &mut self.session else {
            return;
        };
        session.last_said = Instant::now();
        let (Some(target), Some((program, model))) = (&session.target, tools) else {
            return;
        };
        let index = self.index;
        self.index += 1;
        session.pending.insert(index, target.clone());
        let job = Job {
            index,
            program,
            model,
            language,
            samples,
        };
        self.work.recognize(job);
    }

    /// What was said until now belongs together.
    fn cut(&mut self) {
        let listener = self.session.as_mut().and_then(|s| s.listener.as_mut());
        if let Some(samples) = listener.and_then(Listener::end) {
            self.said(samples);
        }
    }

    // -- What was said -----------------------------------------------------------

    pub fn recognized(&mut self, index: u64, result: Result<String, String>) {
        let language = recognizer_language(self.setting("language"));
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(target) = session.pending.remove(&index) else {
            return;
        };
        match result {
            Ok(text) if text.is_empty() => {}
            Ok(text) => {
                let text = command(&text, &language).map_or(text, str::to_owned);
                session.ready.push_back((target, text));
                self.ask();
            }
            Err(why) => {
                self.stop();
                return self.fail(&why);
            }
        }
        self.end_if_done();
    }

    /// Ask what is before the caret, for the first one that is ready.
    fn ask(&mut self) {
        let Some(session) = self.session.as_mut().filter(|s| s.question.is_none()) else {
            return;
        };
        let Some((target, _)) = session.ready.front() else {
            return;
        };
        let seq = self.question;
        self.question += 1;
        let props = [val("seat", session.seat.as_str())];
        self.out
            .batch(|em| em.request("text-context", seq, target, &props));
        session.question = Some((seq, Instant::now() + PATIENCE));
    }

    /// Insert the first one that is ready. The rest of what is before it is nobody's business, so it isn't kept.
    fn insert(&mut self, before: &str) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.question = None;
        if let Some((target, text)) = session.ready.pop_front() {
            let props = [
                val("text", joined(before, &text)),
                val("seat", session.seat.as_str()),
            ];
            self.out.batch(|em| em.message("text", &target, &props));
        }
        self.ask();
        self.end_if_done();
    }

    // -- The end -----------------------------------------------------------------

    /// Turn the microphone off, and write what was said until now.
    fn finish(&mut self) {
        if !self.is_listening() {
            return;
        }
        self.cut();
        self.work.deafen();
        if let Some(session) = &mut self.session {
            session.is_ending = true;
            session.listener = None;
        }
        self.end_if_done();
        self.tell();
    }

    fn end_if_done(&mut self) {
        if self.session.as_ref().is_some_and(Session::is_done) {
            self.stop();
        }
    }

    /// End it at once.
    fn stop(&mut self) {
        let Some(session) = self.session.take() else {
            return;
        };
        if !session.is_ending {
            self.work.deafen();
        }
        self.out.batch(|em| em.destroy("ime", METHOD));
        self.tell();
    }

    /// When something has to happen, even if nobody says anything
    pub fn next(&self) -> Option<Instant> {
        let session = self.session.as_ref()?;
        let question = session.question.map(|(_, until)| until);
        if session.is_ending {
            return question;
        }
        let end = match (&session.target, &session.listener) {
            (None, Some(_)) => session.without_since + LOST,
            (None, None) => session.without_since + CHOOSING,
            (Some(_), Some(listener)) if !listener.has_sound() => session.opened + DEAD,
            (Some(_), Some(_)) => session.last_said + SILENCE,
            // It is being turned on.
            (Some(_), None) => return question,
        };
        Some(question.map_or(end, |question| question.min(end)))
    }

    pub fn wait(&mut self, now: Instant) {
        if self.next().is_none_or(|at| at > now) {
            return;
        }
        let Some(session) = &self.session else {
            return;
        };
        if session.question.is_some_and(|(_, until)| until <= now) {
            // Whoever draws it may not know.
            return self.insert("");
        }
        let listener = session.listener.as_ref();
        let is_dead = session.target.is_some() && listener.is_some_and(|l| !l.has_sound());
        self.finish();
        if is_dead {
            self.fail(match cfg!(target_os = "macos") {
                true => sound::PERMISSION,
                false => "The microphone is silent. Check that it’s connected and not muted.",
            });
        }
    }

    // -- What others say ---------------------------------------------------------

    fn set(&mut self, key: &str, value: &str) {
        let old = self.settings.insert(key.to_owned(), value.to_owned());
        match key {
            "enabled" => {
                self.set_shortcut();
                if value != "true" {
                    self.stop();
                } else if old.is_some() && self.work.tools(self.model()).is_none() {
                    // Someone has just turned it on in the settings.
                    self.install("", false);
                }
            }
            "shortcut" => self.set_shortcut(),
            "model" if old.as_deref().is_some_and(|o| o != value) && self.is_enabled() => {
                if self.setup.is_none() && self.work.tools(self.model()).is_none() {
                    self.install("", false);
                }
            }
            _ => {}
        }
    }

    fn answered(&mut self, props: &[Prop]) {
        self.out.batch(|em| em.destroy("alert", "ask"));
        let Some(seat) = self.waiting.take() else {
            return;
        };
        if Answer::of(props).button != "allow" {
            return;
        }
        let value = [val("value", "true")];
        // Whoever changes one isn't told about it.
        self.out
            .batch(|em| em.message("set", "set-enabled", &value));
        self.settings.insert("enabled".into(), "true".into());
        self.set_shortcut();
        self.begin(&seat);
    }

    /// Returns whether it was for us, so that nobody else gets it.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if let Some(setup) = &mut self.setup {
            let outcome = setup.event(kind, id, props, &self.out);
            self.go_on(outcome);
            if outcome != Outcome::Other {
                return true;
            }
        }
        let part = |name| get(props, name).unwrap_or_default();
        match (kind, id) {
            ("focus", METHOD) => self.focus(part("target")),
            ("blur", METHOD) => self.blur(part("target")),
            ("keydown", METHOD) => {
                if part("key") != "Escape" || !self.is_listening() {
                    return false;
                }
                self.finish();
            }
            ("keyup", METHOD) => return false,
            ("activate", "start") => match self.is_listening() {
                true => self.finish(),
                false => self.begin(part("seat")),
            },
            ("press", "done") | ("close", PANEL) => self.finish(),
            ("press", "ask") => self.answered(props),
            ("press", "problem") => self.out.batch(|em| em.destroy("alert", "problem")),
            ("change", id) => {
                if let Some(key) = id.strip_prefix("set-") {
                    self.set(key, part("value"));
                }
            }
            _ => {}
        }
        true
    }

    fn message(&mut self, kind: &str, props: &[Prop]) {
        match kind {
            "start" => self.begin(get(props, "seat").unwrap_or_default()),
            "stop" => self.finish(),
            _ => {}
        }
    }

    pub fn update(&mut self, commands: Vec<Command>) {
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let id = id.rsplit(':').next().unwrap_or(&id);
                    let is_ours = self.event(kind.as_str(), id, &props);
                    let handled = [val("handled", is_ours.to_string())];
                    self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                }
                Command::Message { kind, props, .. } => self.message(kind.as_str(), &props),
                Command::Request { kind, seq, .. } => {
                    let error = [val("error", "unhandled")];
                    self.out.batch(|em| em.response(kind.as_str(), seq, &error));
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "text-context" => {
                    let session = self.session.as_ref();
                    let asked = session.and_then(|s| s.question.map(|(seq, _)| seq));
                    if asked == Some(seq) {
                        let before = get(&props, "before").filter(|_| !has(&props, "error"));
                        self.insert(before.unwrap_or_default());
                    }
                }
                _ => {}
            }
        }
    }

    // -- Showing it --------------------------------------------------------------

    pub fn draw(&mut self) {
        let Some(session) = &mut self.session else {
            if std::mem::take(&mut self.has_frame) {
                self.drawn.clear();
                (self.out).batch(|em| em.destroy(floating::KIND, PANEL));
            }
            return;
        };
        let mut page = Page::new(());
        if !std::mem::replace(&mut self.has_frame, true) {
            draw::frame(&mut page);
        }
        let levels = session.levels.make_contiguous();
        let is_on = session.listener.is_some();
        let text = match (session.is_ending, &session.target, is_on) {
            (true, ..) => "Writing…",
            (_, None, _) => "Select a text field",
            (_, Some(_), false) => "Starting…",
            (_, Some(_), true) if !session.pending.is_empty() => "Writing…",
            _ => "Listening",
        };
        let shown = Shown {
            text,
            levels: is_on.then_some(&*levels),
            can_end: !session.is_ending,
        };
        let part = draw::panel(&shown);
        (self.drawn).update_in(floating::KIND, PANEL, vec![part], &mut page);
        let is_time = self.drew_levels.elapsed() >= OFTEN;
        if is_on && is_time && std::mem::take(&mut session.has_new_levels) {
            draw::levels(levels, &mut page);
            self.drew_levels = Instant::now();
        }
        page.send(&self.out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    #[derive(Default)]
    struct Done {
        did: Vec<String>,
        /// Nothing has to be installed.
        is_there: bool,
    }

    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<Done>>);

    impl Fake {
        fn did(&self, what: String) {
            self.0.borrow_mut().did.push(what);
        }
    }

    impl Work for Fake {
        fn listen(&mut self, run: u64) {
            self.did(format!("listen {run}"));
        }
        fn deafen(&mut self) {
            self.did("deafen".into());
        }
        fn recognize(&mut self, job: Job) {
            self.did(format!("recognize {} {}", job.index, job.language));
        }
        fn tools(&self, model: &str) -> Option<(PathBuf, PathBuf)> {
            let is_there = self.0.borrow().is_there;
            is_there.then(|| (PathBuf::from("/w"), PathBuf::from(model)))
        }
        fn tell(&self) -> setup::Tell {
            Arc::new(|_| ())
        }
    }

    struct Test(Service, Fake, Box<dyn Fn() -> String>);

    impl Test {
        fn new() -> Self {
            let (out, take) = test_out();
            let fake = Fake::default();
            fake.0.borrow_mut().is_there = true;
            let service = Service::new(out, Box::new(fake.clone()));
            let mut test = Self(service, fake, Box::new(take));
            test.0.start();
            test.send("!change 0 set-enabled value=true !change 1 set-language value=en");
            test
        }
        fn send(&mut self, text: &str) -> String {
            self.0.update(parse(text).unwrap());
            self.0.draw();
            (self.2)()
        }
        fn did(&self) -> Vec<String> {
            std::mem::take(&mut self.1.0.borrow_mut().did)
        }
        /// Someone says something for so many milliseconds, and then nothing.
        fn say(&mut self, run: u64, milliseconds: usize) {
            let one = |i: usize| match i < milliseconds * 16 {
                true => (i as f32 * 0.2).sin() * 0.3,
                false => 0.0005,
            };
            let samples = (0..(milliseconds + 900) * 16).map(one).collect();
            self.0.heard(run, sound::Heard::Samples(samples));
        }
        fn listening() -> Self {
            let mut test = Self::new();
            test.send(".start dictation:main seat=c:s");
            test.send("!focus 0 voice target=app:f seat=c:s");
            let format = sound::Format {
                rate: 16_000,
                channels: 1,
            };
            test.0.opened(1, Ok(format));
            assert_eq!(test.did(), ["listen 1"]);
            test
        }
    }

    #[test]
    fn from_the_key_to_the_text() {
        let mut t = Test::new();
        let out = t.send("!activate 0 start seat=c:s");
        assert!(out.contains("+ime voice seat=c:s"), "{out}");
        assert!(out.contains("Select a text field"), "{out}");
        // The microphone is off until there is a field.
        assert!(t.did().is_empty());
        t.send("!focus 0 voice target=app:f seat=c:s");
        assert_eq!(t.did(), ["listen 1"]);
        let format = sound::Format {
            rate: 16_000,
            channels: 1,
        };
        t.0.opened(1, Ok(format));
        assert!(t.send("").contains("content=Listening"));
        t.say(1, 800);
        assert_eq!(t.did(), ["recognize 0 en"]);
        t.say(1, 800);
        t.0.recognized(0, Ok("Hello there.".into()));
        assert!(t.send("").contains("?text-context 0 app:f seat=c:s"));
        // The second one waits for the first.
        t.0.recognized(1, Ok("How are you?".into()));
        assert!(!t.send("").contains("?text-context"));
        let out = t.send(".text-context 0 before=\"Hi!\" selected=\"\" after=\"\"");
        assert!(
            out.contains(".text app:f text=\" Hello there.\" seat=c:s"),
            "{out}"
        );
        assert!(out.contains("?text-context 1 app:f"), "{out}");
        let out = t.send(".text-context 1 error=unhandled");
        assert!(out.contains(".text app:f text=\"How are you?\""), "{out}");
        // The same keys end it. What was said last is still written.
        t.say(1, 800);
        t.did();
        let out = t.send("!activate 1 start seat=c:s");
        assert_eq!(t.did(), ["deafen"]);
        assert!(out.contains("Writing…") && !out.contains("-ime"), "{out}");
        // More can be said until then.
        t.send(".start dictation:main seat=c:s .stop dictation:main");
        assert_eq!(t.did(), ["listen 2", "deafen"]);
        t.0.recognized(2, Ok("New line.".into()));
        t.send("");
        let out = t.send(".text-context 2 before=a");
        assert!(out.contains(".text app:f text=\"\\n\""), "{out}");
        assert!(
            out.contains("-ime voice") && out.contains("-floating-panel panel"),
            "{out}"
        );
        assert!(t.0.session.is_none());
    }

    #[test]
    fn keys_and_other_fields() {
        let mut t = Test::listening();
        assert!(
            t.send("!keydown 0 voice key=a target=app:f")
                .contains("handled=false")
        );
        // Someone goes on in another field while they talk.
        let samples = (0..16_000).map(|i| (i as f32 * 0.2).sin() * 0.3).collect();
        t.0.heard(1, sound::Heard::Samples(samples));
        t.send("!blur 0 voice target=app:f !focus 1 voice target=app:g");
        assert_eq!(t.did(), ["recognize 0 en"]);
        t.0.recognized(0, Ok("a".into()));
        assert!(t.send("").contains("?text-context 0 app:f"));
        // Nobody answers.
        let until = t.0.next().unwrap();
        t.0.wait(until);
        assert!((t.2)().contains(".text app:f text=a"));
        let out = t.send("!keydown 1 voice key=Escape target=app:g");
        assert!(
            out.contains("handled=true") && out.contains("-ime voice"),
            "{out}"
        );
        assert_eq!(t.did(), ["deafen"]);
        // What is still said about it doesn't matter.
        t.say(1, 500);
        t.0.recognized(0, Ok("b".into()));
        assert!(t.did().is_empty());
    }

    #[test]
    fn it_ends_by_itself() {
        let mut t = Test::listening();
        t.say(1, 800);
        t.0.recognized(0, Ok(String::new()));
        let end = t.0.next().unwrap();
        assert!(end > Instant::now() + Duration::from_secs(20));
        t.0.wait(Instant::now());
        assert!(t.0.is_listening());
        t.send("!blur 0 voice target=app:f");
        let end = t.0.next().unwrap();
        assert!(end < Instant::now() + Duration::from_secs(2));
        t.0.wait(end);
        assert!(t.0.session.is_none());

        // A microphone that gives nothing
        let mut t = Test::listening();
        t.0.heard(1, sound::Heard::Samples(vec![0.0; 100]));
        let end = t.0.next().unwrap();
        t.0.wait(end);
        assert!(t.send("").contains("+alert problem"));
    }

    #[test]
    fn asking_first() {
        let mut t = Test::new();
        assert!(
            t.send("!change 0 set-shortcut value=Control*2")
                .contains("+shortcut start keys=")
        );
        assert!(
            t.send("!change 0 set-shortcut value=none")
                .contains("-shortcut start")
        );
        t.send("!change 0 set-enabled value=false");
        let out = t.send(".start dictation:main seat=c:s");
        assert!(
            out.contains("+alert ask title=\"Allow Dictation to use the microphone?\""),
            "{out}"
        );
        assert!(!out.contains("+ime"), "{out}");
        let out = t.send("!press 0 ask button=deny");
        assert!(!out.contains("+ime") && !out.contains(".set"), "{out}");
        t.send(".start dictation:main seat=c:s");
        let out = t.send("!press 1 ask button=allow");
        assert!(
            out.contains(".set set-enabled value=true") && out.contains("+ime voice"),
            "{out}"
        );
    }

    #[test]
    fn what_is_missing() {
        assert_eq!(needed("fast").len(), 2);
        for model in MODELS {
            assert!(
                list::find(&format!("speech-model-{model}")).is_some(),
                "{model}"
            );
        }
        let mut t = Test::new();
        t.0.opened(9, Err("late".into()));
        t.send(".start dictation:main");
        t.send("!focus 0 voice target=app:f");
        t.0.opened(1, Err("No microphone found.".into()));
        assert!(t.send("").contains("No microphone found."));
        assert!(t.0.session.is_none());
    }

    #[test]
    fn spaces_and_commands() {
        assert_eq!(joined("", "a"), "a");
        assert_eq!(joined("One.", "Two"), " Two");
        for before in ["One ", "One\n", "(", "東京"] {
            assert_eq!(joined(before, "two"), "two", "{before}");
        }
        assert_eq!(joined("One", ", two"), ", two");
        assert_eq!(joined("a", "東京"), "東京");
        assert_eq!(command("New paragraph.", "en"), Some("\n\n"));
        assert_eq!(command("A new line.", "en"), None);
        assert_eq!(command("New line.", "de"), None);
        assert_eq!(recognizer_language("pt-BR"), "pt");
        assert_eq!(recognizer_language("tlh"), "auto");
    }
}
