//! Who dictates into which field, and what is still being turned into text. See `DICTATION.md`.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_capture::sound::{self, Choice};
use byo_kit::address::Address;
use byo_kit::alert::{Alert, Answer};
use byo_kit::component::list::{self, Entry};
use byo_kit::floating;
use byo_kit::localized::Domain;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts, flag_if};
use byo_kit::props::{get, has};
use byo_kit::tr;
use byo_speech::language::{self, LANGUAGES, main_part};
use byo_speech::setup::{self, Outcome, Setup};

use crate::consent::{self, Agreed, Form};
use crate::draw::{self, BARS, PANEL, Shown};
use crate::engine::{Said, With};
use crate::listen::{Heard, Listener};
use crate::online;

const APP: &str = "byo-dictation";

/// The object that takes messages
const ID: &str = "main";

/// The input method that there is while someone dictates
const METHOD: &str = "voice";

/// The settings, in the domain `dictation`, and what they are by default
const SETTINGS: [(&str, &str); 9] = [
    ("enabled", "false"),
    ("shortcut", "Control*2"),
    ("language", "system"),
    // `whisper`, `live` or `online`
    ("engine", "whisper"),
    ("model", "balanced"),
    ("live-model", "accurate"),
    ("address", online::ADDRESS),
    ("online-model", online::MODEL),
    ("allowed", ""),
];

pub const MODELS: [&str; 3] = ["fast", "balanced", "accurate"];

/// Languages that have a small model of their own for `live`, as `live-fast-en` and so on
const SMALL: [&str; 3] = ["en", "de", "es"];

/// Those that the large model for `live` was made for. It finds out by itself for others, which rarely goes well.
const LIVE: [&str; 35] = [
    "ar", "bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "he", "hi", "hr", "hu", "it",
    "ja", "ko", "lt", "lv", "mt", "nl", "no", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "th", "tr",
    "uk", "vi", "zh",
];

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

/// What takes long, and happens elsewhere. The answers come as [`Input`](crate::Input).
pub trait Work {
    /// Turn the microphone on, or hear what the computer plays.
    fn listen(&mut self, run: u64, from: Choice);
    /// Turn it off.
    fn deafen(&mut self);
    /// Someone will soon say something.
    fn prepare(&mut self, with: With);
    /// Nobody dictates any more.
    fn rest(&mut self);
    /// Someone has begun a sentence, and this will recognize it. They are recognized one after the other.
    fn begin(&mut self, index: u64, with: With);
    fn more(&mut self, index: u64, samples: Vec<f32>);
    /// It is over, and this is all of it.
    fn end(&mut self, index: u64, samples: Vec<f32>);
    /// Nobody needs it any more.
    fn forget(&mut self, index: u64);
    /// The program and the file with the model, if they are there
    fn tools(&self, model: &str) -> Option<(PathBuf, PathBuf)>;
    /// The library and the folder with a model for `live`, if they are there
    fn live_tools(&self, model: &str) -> Option<(PathBuf, PathBuf)>;
    /// The key for a server, which is empty if there is none
    fn key(&self, address: &Address) -> String;
    /// Keep another one, or none if it is empty.
    fn set_key(&mut self, address: &Address, key: &str) -> io::Result<()>;
    fn tell(&self) -> setup::Tell;
}

/// What the program and a model are called in the list of what can be installed
pub fn needed(model: &str) -> Vec<&'static Entry> {
    let model = format!("speech-model-{model}");
    let all = ["whisper", model.as_str()];
    all.iter().filter_map(|id| list::find(id)).collect()
}

/// The same for `live`
pub fn needed_live(model: &str) -> Vec<&'static Entry> {
    let model = format!("speech-model-live-{model}");
    let all = ["sherpa-onnx", model.as_str()];
    all.iter().filter_map(|id| list::find(id)).collect()
}

/// Why nothing can be recognized yet
#[derive(Debug, PartialEq)]
enum Missing {
    /// Something has to be installed.
    Parts(Vec<&'static Entry>),
    /// Nobody has agreed that this server hears it.
    Consent,
}

/// Who hears what is said to a server, as it is written down if someone agrees
fn who(address: &Address) -> String {
    format!("server:{}", address.origin())
}

/// What a sentence seems to be while someone says it
struct Unfinished {
    index: u64,
    target: String,
    text: String,
    /// What is before the caret, once we know that
    before: Option<String>,
}

/// What can be seen of one in a field. It isn't a part of the text there yet.
struct Composed {
    index: u64,
    target: String,
    text: String,
    before: String,
}

/// A question about what is before the caret
struct Question {
    seq: u64,
    until: Instant,
    target: String,
}

/// What will be inserted
struct Ready {
    index: u64,
    target: String,
    text: String,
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
    /// The sentence that someone is saying
    current: Option<u64>,
    /// Which field each sentence that isn't text yet is for
    pending: BTreeMap<u64, String>,
    unfinished: Option<Unfinished>,
    composed: Option<Composed>,
    /// What will be inserted, in this order
    ready: VecDeque<Ready>,
    /// The first of those waits for the answer to this, or else the unfinished one.
    question: Option<Question>,
    /// The microphone is off. Only what was said until then is still being written.
    is_ending: bool,
    /// It is for a `voice-listener`, which is the target all the time, and hears what was said instead of getting text.
    is_listener: bool,
    /// It hears what the computer plays, for captions, and no microphone is on.
    is_computer: bool,
}

pub struct Service {
    out: SharedOut,
    work: Box<dyn Work>,
    settings: HashMap<String, String>,
    session: Option<Session>,
    /// Programs that are told everything that someone says, such as for voice control. The last one counts.
    /// Whether it is about what the computer plays is the second one.
    listeners: Vec<(String, bool)>,
    /// What was begun last is for captions.
    is_captions: bool,
    /// It was asked for, or didn't work, so it isn't tried again by itself.
    gave_up: bool,
    heard: u64,
    run: u64,
    question: u64,
    /// Of the next part that is recognized. None is used twice.
    index: u64,
    setup: Option<Setup>,
    /// The window about a server
    form: Option<Form>,
    form_parts: Parts,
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

fn is_modifier(key: &str) -> bool {
    matches!(
        key,
        "Shift"
            | "Control"
            | "Alt"
            | "AltGraph"
            | "Meta"
            | "CapsLock"
            | "NumLock"
            | "Fn"
            | "FnLock"
    )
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
    fn new(run: u64, seat: &str) -> Self {
        let now = Instant::now();
        Self {
            run,
            seat: seat.to_owned(),
            target: None,
            without_since: now,
            listener: None,
            is_opening: false,
            opened: now,
            last_said: now,
            levels: VecDeque::new(),
            has_new_levels: false,
            current: None,
            pending: BTreeMap::new(),
            unfinished: None,
            composed: None,
            ready: VecDeque::new(),
            question: None,
            is_ending: false,
            is_listener: false,
            is_computer: false,
        }
    }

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
            listeners: Vec::new(),
            is_captions: false,
            gave_up: false,
            heard: 0,
            run: 0,
            question: 0,
            index: 0,
            setup: None,
            form: None,
            form_parts: Parts::default(),
            waiting: None,
            told: None,
            shortcut: None,
            has_frame: false,
            drawn: Parts::default(),
            drew_levels: Instant::now(),
        }
    }

    pub fn start(&mut self) {
        byo_kit::formats::observe(&self.out);
        self.out.batch(|em| {
            em.observe("voice-listener")?;
            for (key, default) in SETTINGS {
                let mut props = vec![
                    val("domain", "dictation"),
                    val("key", key),
                    val("default", default),
                ];
                if key == "allowed" {
                    props.push(val("type", "list"));
                }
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

    fn address(&self) -> Option<Address> {
        Address::parse(self.setting("address"))
    }

    fn may_hear(&self, address: &Address) -> bool {
        let who = who(address);
        self.setting("allowed").lines().any(|w| w == who)
    }

    /// What recognizes the next sentence. It is never another engine than the one that someone has chosen.
    fn with(&self) -> Result<With, Missing> {
        self.with_for(self.session.as_ref().is_some_and(|s| s.is_computer))
    }

    /// Who agreed that a server hears what they say has not agreed that it hears what they watch, or those who they talk to. So
    /// captions are always made on this computer.
    fn with_for(&self, is_computer: bool) -> Result<With, Missing> {
        let engine = match self.setting("engine") {
            "online" if is_computer => "whisper",
            engine => engine,
        };
        let language = match is_computer && engine != "live" {
            // Videos are in any language.
            true => "auto".to_owned(),
            false => recognizer_language(self.setting("language")),
        };
        match engine {
            "online" => {
                let address = self.address().filter(|a| self.may_hear(a));
                let address = address.ok_or(Missing::Consent)?;
                Ok(With::Online {
                    key: self.work.key(&address),
                    address,
                    model: self.setting("online-model").to_owned(),
                    language,
                })
            }
            "live" => {
                let is_small =
                    self.setting("live-model") == "fast" && SMALL.contains(&language.as_str());
                let name = match is_small {
                    true => format!("fast-{language}"),
                    false => "accurate".to_owned(),
                };
                let Some((library, model)) = self.work.live_tools(&name) else {
                    return Err(Missing::Parts(needed_live(&name)));
                };
                let language = match LIVE.contains(&language.as_str()) {
                    true => language,
                    false => "auto".to_owned(),
                };
                Ok(With::Live {
                    library,
                    model,
                    language,
                })
            }
            _ => match self.work.tools(self.model()) {
                Some((program, model)) => Ok(With::Whisper {
                    program,
                    model,
                    language,
                }),
                None => Err(Missing::Parts(needed(self.model()))),
            },
        }
    }

    /// Who hears what is said, if it leaves this computer
    fn who_hears(&self) -> Option<String> {
        let address = self.address().filter(|a| !a.is_here());
        address
            .filter(|_| self.setting("engine") == "online")
            .map(|a| a.name())
    }

    /// Say what goes on, and in which languages one can dictate.
    fn tell(&mut self) {
        let languages = LANGUAGES
            .iter()
            .map(|(code, _)| format!("{code}={}", language::shown(code)));
        let mut props = vec![val("languages", languages.collect::<Vec<_>>().join("\n"))];
        let has_microphone = self.session.as_ref().is_some_and(|s| !s.is_computer);
        flag_if(
            &mut props,
            "listening",
            has_microphone && self.is_listening(),
        );
        props.extend(self.who_hears().map(|who| val("who", who)));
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
        if self.session.as_ref().is_some_and(|s| s.is_listener) {
            // Until someone has finished, nobody else hears anything.
            self.stop();
        }
        if self.is_listening() {
            return;
        }
        self.is_captions = false;
        if !self.is_enabled() {
            self.waiting = Some(seat.to_owned());
            let mut page = Page::new(());
            let text = match self.who_hears() {
                None => tr!("What you say is turned into text on this computer. It isn’t recorded or sent anywhere.").to_owned(),
                Some(who) => tr!("What you say is sent to {who}, which turns it into text.", who),
            };
            let mut alert = Alert::new(tr!("Allow Dictation to use the microphone?"))
                .text(&text)
                .button("deny", tr!("Don’t Allow"))
                .button("allow", tr!("Allow"));
            if !seat.is_empty() {
                alert = alert.with("seat", seat);
            }
            alert.put("ask", &mut page);
            return page.send(&self.out);
        }
        let with = match self.with() {
            Ok(with) => with,
            Err(missing) => return self.get(missing, seat, true),
        };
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
                self.work.listen(session.run, Choice::Default);
            }
            return self.tell();
        }
        self.stop();
        self.work.prepare(with);
        self.run += 1;
        self.session = Some(Session::new(self.run, seat));
        // It hears about the field that has the focus.
        let props: Vec<Prop> = (!seat.is_empty())
            .then(|| val("seat", seat))
            .into_iter()
            .collect();
        self.out.batch(|em| em.upsert("ime", METHOD, &props));
        self.tell();
    }

    /// The one that hears something. Whoever uses the computer with their voice needs that more than captions.
    fn listener(&self) -> Option<&(String, bool)> {
        let mut all = self.listeners.iter().rev();
        let voice = all.clone().find(|(_, is_computer)| !is_computer);
        voice.or_else(|| all.next())
    }

    /// Hear everything for a `voice-listener`, unless someone dictates now.
    pub fn listen(&mut self) {
        let wanted = self.listener().cloned();
        let (wanted, is_computer) = match wanted {
            Some((target, is_computer)) => (Some(target), is_computer),
            None => (None, false),
        };
        let now = self.session.as_ref();
        if now.is_some_and(|s| s.is_listener && s.target != wanted) {
            self.stop();
        }
        let Some(target) = wanted else {
            self.gave_up = false;
            return;
        };
        if self.session.is_some() || self.gave_up || self.settings.is_empty() {
            return;
        }
        self.is_captions = is_computer;
        if !self.is_enabled() && !is_computer {
            // It asks, and if someone agrees, this is tried again.
            self.gave_up = true;
            return self.begin("");
        }
        let with = match self.with_for(is_computer) {
            Ok(with) => with,
            Err(missing) => {
                self.gave_up = true;
                return self.get(missing, "", false);
            }
        };
        self.work.prepare(with);
        self.run += 1;
        let mut session = Session::new(self.run, "");
        session.target = Some(target);
        session.is_opening = true;
        session.is_listener = true;
        session.is_computer = is_computer;
        self.session = Some(session);
        let from = match is_computer {
            true => Choice::Computer,
            false => Choice::Default,
        };
        self.work.listen(self.run, from);
        self.tell();
    }

    fn tell_listener(&mut self, text: &str, is_partial: bool) {
        let Some((target, _)) = self.listener().cloned() else {
            return;
        };
        let mut props = vec![val("text", text)];
        flag_if(&mut props, "partial", is_partial);
        let seq = self.heard;
        self.heard += 1;
        self.out.batch(|em| em.event("heard", seq, &target, &props));
    }

    /// Open a window for what is missing. `begins` if someone wants to dictate right after.
    fn get(&mut self, missing: Missing, seat: &str, begins: bool) {
        match missing {
            Missing::Parts(needed) => self.install(needed, seat, begins),
            Missing::Consent => self.open_form(begins.then(|| seat.to_owned()), seat),
        }
    }

    fn install(&mut self, needed: Vec<&'static Entry>, seat: &str, begins: bool) {
        self.waiting = begins.then(|| seat.to_owned());
        if let Some(setup) = &mut self.setup {
            return setup.show(seat, &self.out);
        }
        let tell = self.work.tell();
        self.setup = Setup::open(tr!("Dictation"), APP, needed, tell, seat, &self.out);
        if self.setup.is_none() && matches!(self.with(), Err(Missing::Parts(_))) {
            self.waiting = None;
            self.fail(tr!("The speech recognizer can’t be found."));
        }
    }

    /// Someone has just turned it on, or chosen something else in the settings.
    fn get_missing(&mut self) {
        if self.is_enabled()
            && self.setup.is_none()
            && let Err(missing) = self.with()
        {
            self.get(missing, "", false);
        }
    }

    // -- Servers ------------------------------------------------------------------

    fn open_form(&mut self, begins: Option<String>, seat: &str) {
        if let Some(form) = &mut self.form {
            form.seat = begins.or(form.seat.take());
            let seat: Vec<Prop> = (!seat.is_empty())
                .then(|| val("seat", seat))
                .into_iter()
                .collect();
            return (self.out).batch(|em| em.message("activate", consent::WINDOW, &seat));
        }
        let name = self
            .address()
            .map_or_else(String::new, |a| match a.is_secure {
                // As people write it
                true => a.url("").trim_start_matches("https://").to_owned(),
                false => a.url(""),
            });
        let mut form = Form::new(&name, self.setting("online-model"), begins);
        if let Some(address) = self.address() {
            form.is_allowed = self.may_hear(&address);
            form.has_key = !self.work.key(&address).is_empty();
        }
        let mut page = Page::new(());
        form.open(&mut page);
        self.form_parts.clear();
        form.draw(&mut self.form_parts, &mut page);
        page.send(&self.out);
        self.form = Some(form);
    }

    fn close_form(&mut self) -> Option<Form> {
        let form = self.form.take();
        if form.is_some() {
            (self.out).batch(|em| em.destroy("app-window", consent::WINDOW));
        }
        form
    }

    fn change(&mut self, key: &str, value: String) {
        let kind = if key == "allowed" { "list" } else { "string" };
        let props = [val("value", &*value), val("type", kind)];
        // Whoever changes one isn't told about it.
        let id = format!("set-{key}");
        self.out.batch(|em| em.message("set", &id, &props));
        self.settings.insert(key.to_owned(), value);
    }

    /// Someone has pressed the button in our window. Only that may allow something.
    fn agreed(&mut self, agreed: Agreed) {
        let Agreed {
            address,
            model,
            key,
        } = agreed;
        if !key.is_empty()
            && let Err(e) = self.work.set_key(&address, &key)
        {
            return self.fail(&tr!("The key can’t be stored: {error}", error = e));
        }
        let begins = self.close_form().and_then(|f| f.seat);
        self.finish();
        if !self.may_hear(&address) {
            let mut all: Vec<_> = self.setting("allowed").lines().map(str::to_owned).collect();
            all.push(who(&address));
            self.change("allowed", all.join("\n"));
        }
        self.change("address", address.url(""));
        self.change("online-model", model);
        self.change("engine", "online".to_owned());
        self.tell();
        if let Some(seat) = begins {
            self.begin(&seat);
        }
    }

    /// Someone doesn't want this server to hear anything any more.
    fn revoke(&mut self) {
        self.close_form();
        self.finish();
        let Some(address) = self.address() else {
            return;
        };
        if let Err(e) = self.work.set_key(&address, "") {
            self.fail(&tr!("The key can’t be removed: {error}", error = e));
        }
        let who = who(&address);
        let rest = self.setting("allowed").lines().filter(|w| *w != who);
        let rest = rest.collect::<Vec<_>>().join("\n");
        self.change("allowed", rest);
        self.change("engine", "whisper".to_owned());
        self.tell();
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
                self.gave_up = false;
                match self.waiting.take() {
                    Some(seat) => self.begin(&seat),
                    None => self.listen(),
                }
            }
            Outcome::Closed => (self.setup, self.waiting) = (None, None),
        }
    }

    fn fail(&mut self, why: &str) {
        self.gave_up = true;
        let mut page = Page::new(());
        let title = match self.is_captions {
            true => tr!("Live Captions aren’t available"),
            false => tr!("Dictation isn’t available"),
        };
        let alert = Alert::new(title).text(why);
        alert.put("problem", &mut page);
        page.send(&self.out);
    }

    fn focus(&mut self, target: &str) {
        if let Some(session) = self.session.as_mut().filter(|s| s.is_ending) {
            // For what is said if someone goes on, as nobody says it again then
            session.target = Some(target.to_owned());
            return;
        }
        let Some(session) = &mut self.session else {
            return;
        };
        if session.target.as_deref() != Some(target) {
            // What was said until now was for the other one.
            self.leave();
        }
        let Some(session) = &mut self.session else {
            return;
        };
        session.target = Some(target.to_owned());
        if session.listener.is_none() && !session.is_opening {
            session.is_opening = true;
            self.work.listen(session.run, Choice::Default);
        }
    }

    fn blur(&mut self, target: &str) {
        if let Some(session) = &mut self.session
            && session.target.as_deref() == Some(target)
        {
            self.leave();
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
                session.listener = Some(match session.is_computer {
                    true => Listener::of_computer(format.rate, format.channels),
                    false => Listener::new(format.rate, format.channels),
                });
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
            match &heard {
                Heard::Level(level) => {
                    session.levels.push_back(*level);
                    if session.levels.len() > BARS {
                        session.levels.pop_front();
                    }
                    session.has_new_levels = true;
                }
                Heard::Begins => session.last_said = Instant::now(),
                Heard::More(_) | Heard::Said(_) => {}
            }
            parts.push(heard);
        }
        for heard in parts {
            match heard {
                Heard::Level(_) => {}
                Heard::Begins => self.begins(),
                Heard::More(samples) => {
                    if let Some(index) = self.session.as_ref().and_then(|s| s.current) {
                        self.work.more(index, samples);
                    }
                }
                Heard::Said(samples) => self.said(samples),
            }
        }
    }

    /// A sentence has begun, for the field that has the focus now.
    fn begins(&mut self) {
        let with = self.with();
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(target) = &session.target else {
            return;
        };
        let with = match with {
            Ok(with) => with,
            // It was removed, or isn't allowed any more.
            Err(missing) => {
                let seat = session.seat.clone();
                self.finish();
                return self.get(missing, &seat, true);
            }
        };
        let index = self.index;
        self.index += 1;
        session.pending.insert(index, target.clone());
        session.current = Some(index);
        self.work.begin(index, with);
    }

    /// It is over.
    fn said(&mut self, samples: Vec<f32>) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.last_said = Instant::now();
        if let Some(index) = session.current.take() {
            self.work.end(index, samples);
        }
    }

    /// What was said until now belongs together.
    fn cut(&mut self) {
        let listener = self.session.as_mut().and_then(|s| s.listener.as_mut());
        if let Some(samples) = listener.and_then(Listener::end) {
            self.said(samples);
        }
    }

    /// The field is left. What can be seen there stays as it is, which the compositor takes care of, so what the sentence is
    /// in the end doesn't matter any more.
    fn leave(&mut self) {
        let composed = self.session.as_mut().and_then(|s| s.composed.take());
        if let Some(composed) = composed {
            self.drop_sentence(composed.index);
        }
        self.cut();
    }

    fn drop_sentence(&mut self, index: u64) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.pending.remove(&index);
        session.ready.retain(|r| r.index != index);
        session.unfinished = None;
        if session.current == Some(index) {
            session.current = None;
            // What is said from now on is another one.
            if let Some(listener) = &mut session.listener {
                listener.end();
            }
        }
        self.work.forget(index);
    }

    /// Someone types while there is something unfinished. It becomes text as it is, before what they type.
    fn commit(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(composed) = session.composed.take() else {
            return;
        };
        if let Some(ready) = session.ready.front()
            && ready.index == composed.index
        {
            // We know already what it is.
            return self.insert(&composed.before);
        }
        let props = [
            val("text", composed.text),
            val("seat", session.seat.as_str()),
        ];
        (self.out).batch(|em| em.message("text", &composed.target, &props));
        self.drop_sentence(composed.index);
        self.end_if_done();
    }

    // -- What was said -----------------------------------------------------------

    pub fn hears(&mut self, index: u64, said: Said) {
        match said {
            Said::Part(text) => self.partly(index, text),
            Said::Whole(result) => self.recognized(index, result),
        }
    }

    /// What a sentence seems to be so far
    fn partly(&mut self, index: u64, text: String) {
        let Some(session) = &mut self.session else {
            return;
        };
        if session.is_listener {
            return self.tell_listener(&text, true);
        }
        let target = session.pending.get(&index);
        let Some(target) = target.filter(|t| session.target.as_ref() == Some(*t)) else {
            return;
        };
        let before = session.unfinished.take().filter(|u| u.index == index);
        session.unfinished = Some(Unfinished {
            index,
            target: target.clone(),
            text,
            before: before.and_then(|u| u.before),
        });
        self.compose();
        self.ask();
    }

    /// Show it, once we know what is before it. What was said before comes first.
    fn compose(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(Unfinished {
            index,
            target,
            text,
            before: Some(before),
        }) = &session.unfinished
        else {
            return;
        };
        if !session.ready.is_empty() {
            return;
        }
        let text = joined(before, text);
        if session.composed.as_ref().is_some_and(|c| c.text == text) {
            return;
        }
        let props = [
            val("text", text.as_str()),
            val("seat", session.seat.as_str()),
        ];
        self.out.batch(|em| em.message("compose", target, &props));
        session.composed = Some(Composed {
            index: *index,
            target: target.clone(),
            text,
            before: before.clone(),
        });
    }

    pub fn recognized(&mut self, index: u64, result: Result<String, String>) {
        let language = recognizer_language(self.setting("language"));
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(target) = session.pending.remove(&index) else {
            return;
        };
        if session
            .unfinished
            .as_ref()
            .is_some_and(|u| u.index == index)
        {
            session.unfinished = None;
        }
        if session.current == Some(index) {
            session.current = None;
        }
        match result {
            Ok(text) if session.is_listener => {
                if !text.is_empty() {
                    self.tell_listener(&text, false);
                }
                return;
            }
            Ok(text) if text.is_empty() => {
                // It was nothing after all.
                if let Some(composed) = session.composed.take_if(|c| c.index == index) {
                    let props = [val("text", ""), val("seat", session.seat.as_str())];
                    (self.out).batch(|em| em.message("compose", &composed.target, &props));
                }
            }
            Ok(text) => {
                let text = command(&text, &language).map_or(text, str::to_owned);
                session.ready.push_back(Ready {
                    index,
                    target,
                    text,
                });
                self.ask();
            }
            Err(why) => {
                self.stop();
                return self.fail(&why);
            }
        }
        self.end_if_done();
    }

    /// Ask what is before the caret, for the first one that is ready, or else for the one that isn't finished.
    fn ask(&mut self) {
        let Some(session) = self.session.as_mut().filter(|s| s.question.is_none()) else {
            return;
        };
        let unfinished = session.unfinished.as_ref().filter(|u| u.before.is_none());
        let ready = session.ready.front().map(|r| &r.target);
        let Some(target) = ready.or(unfinished.map(|u| &u.target)).cloned() else {
            return;
        };
        let seq = self.question;
        self.question += 1;
        let props = [val("seat", session.seat.as_str())];
        self.out
            .batch(|em| em.request("text-context", seq, &target, &props));
        session.question = Some(Question {
            seq,
            until: Instant::now() + PATIENCE,
            target,
        });
    }

    /// We know now what is before the caret, which is empty if nobody could say it. The rest of that is nobody's business, so it
    /// isn't kept for longer than the sentence.
    fn answer(&mut self, before: &str) {
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(Question { target, .. }) = session.question.take() else {
            return;
        };
        match (session.ready.front(), &mut session.unfinished) {
            (Some(ready), _) if ready.target == target => return self.insert(before),
            (None, Some(unfinished)) if unfinished.target == target => {
                unfinished.before = Some(before.to_owned());
                self.compose();
            }
            // It was about something that is gone.
            _ => {}
        }
        self.ask();
    }

    /// Insert the first one that is ready. It takes the place of what could be seen of it before.
    fn insert(&mut self, before: &str) {
        let Some(session) = &mut self.session else {
            return;
        };
        if let Some(Ready { target, text, .. }) = session.ready.pop_front() {
            session.composed = None;
            // An answer that is still to come would be about what was there before this.
            session.question = None;
            if let Some(next) = &mut session.unfinished {
                next.before = None;
            }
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
        if let Some(index) = session.current {
            self.work.forget(index);
        }
        self.work.rest();
        // What could be seen isn't lost.
        if let Some(composed) = session.composed {
            let props = [
                val("text", composed.text),
                val("seat", session.seat.as_str()),
            ];
            (self.out).batch(|em| em.message("text", &composed.target, &props));
        }
        self.out.batch(|em| em.destroy("ime", METHOD));
        self.tell();
    }

    /// When something has to happen, even if nobody says anything
    pub fn next(&self) -> Option<Instant> {
        let session = self.session.as_ref()?;
        let question = session.question.as_ref().map(|q| q.until);
        if session.is_ending {
            return question;
        }
        let end = match (&session.target, &session.listener) {
            (None, Some(_)) => session.without_since + LOST,
            (None, None) => session.without_since + CHOOSING,
            // Often, nothing plays.
            (Some(_), Some(_)) if session.is_computer => return question,
            (Some(_), Some(listener)) if !listener.has_sound() => session.opened + DEAD,
            (Some(_), Some(_)) if session.is_listener => return question,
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
        if session.question.as_ref().is_some_and(|q| q.until <= now) {
            // Whoever draws it may not know.
            return self.answer("");
        }
        let listener = session.listener.as_ref();
        let is_dead = session.target.is_some() && listener.is_some_and(|l| !l.has_sound());
        self.finish();
        if is_dead {
            self.fail(match cfg!(target_os = "macos") {
                true => Domain("byo-capture").of(sound::PERMISSION),
                false => {
                    tr!("The microphone is silent. Check that it’s connected and not muted.")
                }
            });
        }
    }

    // -- What others say ---------------------------------------------------------

    fn set(&mut self, key: &str, value: &str) {
        self.gave_up = false;
        let old = self.settings.insert(key.to_owned(), value.to_owned());
        match key {
            "enabled" => {
                self.set_shortcut();
                if value != "true" {
                    self.stop();
                } else if old.is_some() {
                    // Someone has just turned it on in the settings.
                    self.get_missing();
                }
            }
            "shortcut" => self.set_shortcut(),
            "engine" | "model" | "live-model" | "address" | "online-model" | "allowed"
                if old.as_deref().is_some_and(|o| o != value) =>
            {
                // What was said until now was for the other one, and the panel says who hears it.
                self.finish();
                self.tell();
                if matches!(key, "engine" | "model" | "live-model") {
                    self.get_missing();
                }
            }
            "engine" | "address" => self.tell(),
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
        if let Some(form) = &mut self.form {
            match form.event(kind, id, props) {
                consent::Outcome::Other => {}
                consent::Outcome::GoesOn => {
                    let mut page = Page::new(());
                    match (kind, get(props, "width"), get(props, "height")) {
                        ("configure", Some(width), Some(height)) => {
                            let size = [val("width", width), val("height", height)];
                            page.patch("app-window", consent::WINDOW, &size);
                        }
                        ("activate", ..) => {
                            page.focus("online-body", get(props, "seat").unwrap_or_default());
                        }
                        _ => {}
                    }
                    form.draw(&mut self.form_parts, &mut page);
                    page.send(&self.out);
                    return true;
                }
                consent::Outcome::Agreed(agreed) => {
                    self.agreed(agreed);
                    return true;
                }
                consent::Outcome::Revoked => {
                    self.revoke();
                    return true;
                }
                consent::Outcome::Closed => {
                    self.close_form();
                    return true;
                }
            }
        }
        let part = |name| get(props, name).unwrap_or_default();
        match (kind, id) {
            ("focus", METHOD) => self.focus(part("target")),
            ("blur", METHOD) => self.blur(part("target")),
            ("keydown", METHOD) => {
                if part("key") != "Escape" || !self.is_listening() {
                    if !is_modifier(part("key")) {
                        self.commit();
                    }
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
            // The window about the server
            "set-up" => self.open_form(None, get(props, "seat").unwrap_or_default()),
            _ => {}
        }
    }

    pub fn update(&mut self, commands: Vec<Command>) {
        if byo_kit::formats::is_new(&commands) {
            self.tell();
        }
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
                Command::Upsert { kind, id, props } if &*kind == "voice-listener" => {
                    self.listeners.retain(|(l, _)| *l != *id);
                    self.gave_up = false;
                    if !has(&props, "disabled") {
                        let is_computer = get(&props, "source") == Some("computer");
                        self.listeners.push((id.to_string(), is_computer));
                    }
                }
                Command::Destroy { kind, id } if &*kind == "voice-listener" => {
                    self.listeners.retain(|(l, _)| *l != *id);
                }
                Command::Request { kind, seq, .. } => {
                    let error = [val("error", "unhandled")];
                    self.out.batch(|em| em.response(kind.as_str(), seq, &error));
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "text-context" => {
                    let session = self.session.as_ref();
                    let asked = session.and_then(|s| s.question.as_ref()).map(|q| q.seq);
                    if asked == Some(seq) {
                        let before = get(&props, "before").filter(|_| !has(&props, "error"));
                        self.answer(before.unwrap_or_default());
                    }
                }
                _ => {}
            }
        }
        self.listen();
    }

    // -- Showing it --------------------------------------------------------------

    pub fn draw(&mut self) {
        let who = self.who_hears();
        // Whoever listens shows what it hears.
        let Some(session) = self.session.as_mut().filter(|s| !s.is_listener) else {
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
        let current = session.current;
        let is_writing = session.pending.keys().any(|i| Some(*i) != current);
        let text = match (session.is_ending, &session.target, is_on) {
            // Translators: What was said is being written as text
            (true, ..) => tr!("Writing…"),
            (_, None, _) => tr!("Select a text field"),
            (_, Some(_), false) => tr!("Starting…"),
            (_, Some(_), true) if is_writing => tr!("Writing…"),
            // Translators: The computer hears what someone says, for dictation
            _ => tr!("Listening"),
        };
        let shown = Shown {
            text,
            who: who.as_deref(),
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
        /// What the engines get, by the numbers of sentences
        begun: HashMap<u64, (With, usize)>,
        prepared: usize,
        key: String,
    }

    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<Done>>);

    impl Fake {
        fn did(&self, what: String) {
            self.0.borrow_mut().did.push(what);
        }
    }

    impl Work for Fake {
        fn listen(&mut self, run: u64, from: Choice) {
            self.did(match from {
                Choice::Computer => format!("captions {run}"),
                _ => format!("listen {run}"),
            });
        }
        fn deafen(&mut self) {
            self.did("deafen".into());
        }
        fn prepare(&mut self, _: With) {
            self.0.borrow_mut().prepared += 1;
        }
        fn rest(&mut self) {
            self.0.borrow_mut().prepared = 0;
        }
        fn begin(&mut self, index: u64, with: With) {
            self.0.borrow_mut().begun.insert(index, (with, 0));
        }
        fn more(&mut self, index: u64, samples: Vec<f32>) {
            self.0.borrow_mut().begun.get_mut(&index).unwrap().1 += samples.len();
        }
        fn end(&mut self, index: u64, samples: Vec<f32>) {
            let (with, heard) = self.0.borrow_mut().begun.remove(&index).unwrap();
            assert_eq!(heard, samples.len());
            let (With::Whisper { language, .. }
            | With::Live { language, .. }
            | With::Online { language, .. }) = with;
            self.did(format!("recognize {index} {language}"));
        }
        fn forget(&mut self, index: u64) {
            self.0.borrow_mut().begun.remove(&index);
            self.did(format!("forget {index}"));
        }
        fn live_tools(&self, model: &str) -> Option<(PathBuf, PathBuf)> {
            self.tools(model)
        }
        fn key(&self, _: &Address) -> String {
            self.0.borrow().key.clone()
        }
        fn set_key(&mut self, address: &Address, key: &str) -> io::Result<()> {
            self.did(format!("key {}", address.name()));
            key.clone_into(&mut self.0.borrow_mut().key);
            Ok(())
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
        /// Someone goes on talking.
        fn talk(&mut self, milliseconds: usize) {
            let one = |i: usize| (i as f32 * 0.2).sin() * 0.3;
            let samples = (0..milliseconds * 16).map(one).collect();
            self.0.heard(1, sound::Heard::Samples(samples));
        }
        fn partly(&mut self, index: u64, text: &str) -> String {
            self.0.hears(index, Said::Part(text.to_owned()));
            self.send("")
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
    fn captions_need_no_microphone() {
        let mut t = Test::new();
        t.send("!change 0 set-enabled value=false !change 1 set-engine value=online");
        t.did();
        let out = t.send("+voice-listener access:captions source=computer");
        assert!(
            !out.contains("+alert") && !out.contains("listening"),
            "{out}"
        );
        assert_eq!(t.did(), ["captions 1"]);
        let format = sound::Format {
            rate: 16_000,
            channels: 1,
        };
        t.0.opened(1, Ok(format));
        // Nothing plays, which is as usual.
        assert!(t.0.next().is_none());
        t.talk(1000);
        {
            let all = t.1.0.borrow();
            let (with, _) = all.begun.values().next().unwrap();
            // What plays never goes to a server.
            assert!(matches!(with, With::Whisper { language, .. } if language == "auto"));
        }
        let out = t.partly(0, "To be or");
        assert!(
            out.contains("!heard 0 access:captions text=\"To be or\" partial"),
            "{out}"
        );
        // Whoever speaks to the computer comes first.
        t.send("-voice-listener access:captions");
        t.send("!change 2 set-engine value=whisper !change 3 set-enabled value=true");
        t.send("+voice-listener access:captions source=computer");
        assert!(t.did().contains(&"captions 2".to_owned()));
        t.send("+voice-listener access:voice");
        assert!(t.did().contains(&"listen 3".to_owned()));
        t.send("-voice-listener access:voice");
        assert!(t.did().contains(&"captions 4".to_owned()));
    }

    #[test]
    fn listeners_hear_everything() {
        let mut t = Test::new();
        let out = t.send("+voice-listener access:voice");
        assert_eq!(t.did(), ["listen 1"]);
        assert!(!out.contains("floating-panel"), "{out}");
        let format = sound::Format {
            rate: 16_000,
            channels: 1,
        };
        t.0.opened(1, Ok(format));
        t.say(1, 800);
        let index = *t.0.session.as_ref().unwrap().pending.keys().next().unwrap();
        t.0.recognized(index, Ok("Click Save".into()));
        let out = t.send("");
        assert!(
            out.contains("!heard 0 access:voice text=\"Click Save\""),
            "{out}"
        );
        // It doesn't end by itself, and goes on after someone has dictated.
        assert_eq!(t.0.next(), None);
        t.did();
        t.send(".start dictation:main seat=c:s !focus 0 voice target=app:f seat=c:s");
        assert!(!t.0.session.as_ref().unwrap().is_listener);
        t.send(".stop dictation:main");
        assert!(t.0.session.as_ref().unwrap().is_listener);
        let out = t.send("-voice-listener access:voice");
        assert!(t.0.session.is_none(), "{out}");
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
    fn text_while_someone_talks() {
        let mut t = Test::listening();
        t.talk(1000);
        let out = t.partly(0, "Good");
        assert!(out.contains("?text-context 0 app:f"), "{out}");
        assert!(!out.contains(".compose"), "{out}");
        // Only the newest one counts.
        let out = t.partly(0, "Good day");
        assert!(
            !out.contains(".compose") && !out.contains("?text-context"),
            "{out}"
        );
        let out = t.send(".text-context 0 before=\"Hi!\"");
        assert!(
            out.contains(".compose app:f text=\" Good day\" seat=c:s"),
            "{out}"
        );
        let out = t.partly(0, "Good day to");
        assert!(
            out.contains(".compose app:f text=\" Good day to\""),
            "{out}"
        );
        assert!(
            !out.contains("?text-context") && !out.contains("Writing"),
            "{out}"
        );
        assert!(!t.partly(0, "Good day to").contains(".compose"));
        t.say(1, 100);
        assert_eq!(t.did(), ["recognize 0 en"]);
        t.0.hears(0, Said::Whole(Ok("Good day to you.".into())));
        // It stays until the text comes. The next one has to wait for that.
        t.talk(1000);
        let out = t.partly(1, "How");
        assert!(
            out.contains("?text-context 1") && !out.contains(".compose"),
            "{out}"
        );
        let out = t.send(".text-context 1 before=\"Hi!\"");
        assert!(
            out.contains(".text app:f text=\" Good day to you.\""),
            "{out}"
        );
        assert!(!out.contains(".compose"), "{out}");
        let out = t.send(".text-context 2 before=\"Hi! Good day to you.\"");
        assert!(out.contains(".compose app:f text=\" How\""), "{out}");
        // It was only noise.
        t.say(1, 100);
        t.0.hears(1, Said::Whole(Ok(String::new())));
        assert!(t.send("").contains(".compose app:f text=\"\" seat=c:s"));
        assert!(t.0.session.as_ref().unwrap().composed.is_none());
    }

    #[test]
    fn typing_and_leaving_meanwhile() {
        let mut t = Test::listening();
        t.talk(1000);
        t.partly(0, "Good");
        t.send(".text-context 0 before=\"\"");
        let out = t.send("!keydown 0 voice key=Shift target=app:f");
        assert!(!out.contains(".text "), "{out}");
        // What can be seen is text before the key gets to the app.
        let out = t.send("!keydown 1 voice key=a target=app:f");
        let (text, ack) = (
            out.find(".text app:f text=Good"),
            out.find("!ack keydown 1"),
        );
        assert!(text.is_some() && text < ack, "{out}");
        assert_eq!(t.did(), ["forget 0"]);
        assert!(!t.partly(0, "Good day").contains("app:f"));
        // What is said after that is another sentence.
        t.talk(1000);
        t.partly(1, "And");
        t.send(".text-context 1 before=Gooda");
        // The compositor makes text of it, so it must not come twice.
        let out = t.send("!blur 0 voice target=app:f !focus 0 voice target=app:g");
        assert!(
            !out.contains(".text ") && !out.contains(".compose"),
            "{out}"
        );
        assert_eq!(t.did(), ["forget 1"]);
        t.0.hears(1, Said::Whole(Ok("And so.".into())));
        assert!(!t.send("").contains("app:"));
        // It isn't lost if something goes wrong.
        t.talk(1000);
        t.partly(2, "Then");
        t.send(".text-context 2 before=\"\"");
        t.0.hears(2, Said::Whole(Err("No more".into())));
        let out = t.send("");
        assert!(
            out.find(".text app:g text=Then") < out.find("-ime voice"),
            "{out}"
        );
        assert!(
            out.contains(".text app:g text=Then") && out.contains("No more"),
            "{out}"
        );
    }

    #[test]
    fn which_engine() {
        let mut t = Test::listening();
        t.did();
        assert_eq!(t.1.0.borrow().prepared, 1);
        t.send("!change 0 set-engine value=whisper !change 0 set-live-model value=fast");
        assert!(t.0.is_listening());
        // Another one has to begin again.
        t.send("!change 1 set-engine value=live");
        assert_eq!(t.did(), ["deafen"]);
        assert_eq!(t.1.0.borrow().prepared, 0);
        let with = |t: &Test| match t.0.with() {
            Ok(With::Live {
                model, language, ..
            }) => (model.display().to_string(), language),
            other => panic!("{other:?}"),
        };
        assert_eq!(with(&t), ("fast-en".to_owned(), "en".to_owned()));
        // There is no small one for it, or none at all.
        t.send("!change 2 set-language value=fr");
        assert_eq!(with(&t), ("accurate".to_owned(), "fr".to_owned()));
        t.send("!change 3 set-language value=cy");
        assert_eq!(with(&t).1, "auto");
        for model in ["accurate", "fast-en", "fast-de", "fast-es"] {
            assert_eq!(needed_live(model).len(), 2, "{model}");
        }
    }

    #[test]
    fn nobody_hears_it_without_consent() {
        let mut t = Test::new();
        t.send(
            "!change 0 set-address value='https://api.openai.com' !change 0 set-allowed value=''",
        );
        t.send("!change 0 set-online-model value=gpt-transcribe");
        t.send("!change 0 set-engine value=online");
        assert_eq!(t.0.with(), Err(Missing::Consent));
        let out = t.send(".start dictation:main seat=c:s");
        assert!(
            out.contains("+app-window online") && !out.contains("+ime"),
            "{out}"
        );
        assert!(
            out.contains("Send what you say to api.openai.com?"),
            "{out}"
        );
        assert!(out.contains("only-people"), "{out}");
        assert!(t.did().is_empty());
        t.send("!press 0 online-no");
        assert!(t.0.session.is_none() && t.did().is_empty());

        t.send(".start dictation:main seat=c:s");
        t.send("!input 0 online-key value=sk-1");
        let out = t.send("!press 1 online-yes");
        assert_eq!(t.did(), ["key api.openai.com"]);
        assert!(
            out.contains(".set set-allowed") && out.contains("server:https://api.openai.com"),
            "{out}"
        );
        assert!(!out.contains("sk-1"), "{out}");
        // It goes on, and always says who hears it.
        assert!(
            out.contains("+ime voice") && out.contains("Sent to api.openai.com"),
            "{out}"
        );
        assert!(matches!(t.0.with(), Ok(With::Online { key, .. }) if key == "sk-1"));
        // That counts for nobody else, and ends at once.
        let out = t.send("!change 1 set-address value='https://asr.example.org'");
        assert!(out.contains("-ime voice"), "{out}");
        assert_eq!(t.0.with(), Err(Missing::Consent));

        t.send("!change 2 set-address value='https://api.openai.com'");
        t.send(".set-up dictation:main");
        t.send("!press 2 online-revoke");
        assert_eq!(t.did(), ["deafen", "key api.openai.com"]);
        assert!(t.0.who_hears().is_none() && t.1.0.borrow().key.is_empty());
        assert_eq!(t.0.setting("allowed"), "");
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

    #[test]
    fn another_field_while_the_last_words_are_written() {
        let mut t = Test::listening();
        t.talk(1000);
        t.send("!activate 0 start seat=c:s");
        assert!(!t.0.is_listening());
        t.send("!blur 0 voice target=app:f !focus 1 voice target=app:g");
        t.did();
        t.send("!activate 1 start seat=c:s");
        assert_eq!(t.did(), ["listen 2"]);
    }
}
