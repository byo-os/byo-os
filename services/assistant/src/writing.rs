//! Writing tools: changing text that someone has selected, or saying what is in it. Nothing is sent before someone
//! has agreed to who gets it, and nothing comes back before they have accepted it. See `ASSISTANT.md`.

mod describe;
mod translate;

use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher};

use byo::{Prop, mime};
use byo_acp::agents::Agent;
use byo_kit::alert::{Alert, Answer};
use byo_kit::floating::Rect;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::tr;

use crate::engines::Engine;
use crate::local::Model;
use crate::panel::{Look, Panel, Shown};
use crate::prompts::{Action, LONGEST, Prompt, clean, fit};
use crate::provider::{Job, OLLAMA_CLOUD, Progress, Provider, Task, Who, ollama_cloud};
use crate::web::Stop;
use describe::Description;
use translate::Translation;

pub const TYPE: &str = "writing-tools";
pub const OBJECT: &str = "writing";
const DOMAIN: &str = "writing-tools";

const TEXT: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

/// The keys that this reads, and what they are by default. `ASSISTANT.md` says what they mean.
static SETTINGS: [(&str, &str); 6] = [
    ("provider", "off"),
    ("model", ""),
    ("effort", ""),
    ("address", ""),
    ("allowed", ""),
    (
        "languages",
        "English\nSpanish\nFrench\nGerman\nItalian\nPortuguese\nSimplified Chinese\nJapanese\nKorean",
    ),
];

/// Where it is with a request
#[derive(Debug, Clone, PartialEq)]
enum State {
    /// The compositor says where the text is.
    Placing,
    /// Someone says what should be different.
    Describing,
    /// Looking for a model on this computer that could do it instead
    Looking(Who),
    /// Someone was asked whether it may be sent.
    Asking(Who, Option<&'static Engine>),
    Working,
    Over,
}

struct Request {
    /// Where the answer goes
    seq: u64,
    seat: String,
    action: Action,
    text: String,
    language: String,
    wish: String,
    can_replace: bool,
    can_insert: bool,
    state: State,
    shown: Shown,
    panel: Panel,
    /// The last job for it, and how to end that
    job: u64,
    stop: Stop,
    mark: String,
    /// Who does it, and who gets the text for that
    who: String,
    /// Someone has agreed that a model of Ollama gets it that isn't here.
    may_leave: bool,
    /// Something is different that isn't drawn yet.
    is_dirty: bool,
}

/// Something for the settings, or for an app that shows them
enum Asked {
    Providers(u64),
    Models(u64),
}

pub struct Writing {
    out: SharedOut,
    client: String,
    /// Starts a thread for it
    start: Box<dyn Fn(Job)>,
    pub agents: Vec<Agent>,
    settings: BTreeMap<&'static str, String>,
    requests: BTreeMap<u64, Request>,
    /// Those that an app shows itself
    translations: BTreeMap<u64, Translation>,
    told_translations: u64,
    /// What someone wants to know about a picture
    description: Option<Description>,
    asked: BTreeMap<u64, (Asked, Stop)>,
    /// Questions from the settings: where the answers go, and what it is about
    questions: BTreeMap<u64, (u64, Who)>,
    /// What each seat has copied here: the object, and what is in it
    clips: BTreeMap<String, (String, String)>,
    last: u64,
    /// What others know about us
    told: Option<Vec<Prop>>,
}

/// Something that nobody who wrote the text could know
fn new_mark() -> String {
    let number = std::hash::RandomState::new().build_hasher().finish();
    format!("[[text {number:016x}]]")
}

fn lines<'a>(name: &str, all: impl Iterator<Item = &'a str>) -> Prop {
    let one = |t: &str| t.replace(['\n', '\r'], " ");
    val(name, all.map(one).collect::<Vec<_>>().join("\n"))
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

/// Who gets the text is always said while it is there.
fn who_does(provider: &Provider) -> String {
    let name = provider.name();
    match provider.who() {
        Some(who) if who.name != name => format!("{name} · {}", who.name),
        _ => name,
    }
}

impl Request {
    fn show(&mut self, shown: Shown) {
        self.is_dirty |= self.shown != shown;
        self.shown = shown;
    }
}

impl Writing {
    pub fn new(out: SharedOut, client: String, start: Box<dyn Fn(Job)>) -> Self {
        Self {
            out,
            client,
            start,
            agents: Vec::new(),
            settings: BTreeMap::from(SETTINGS.map(|(key, value)| (key, value.to_owned()))),
            requests: BTreeMap::new(),
            translations: BTreeMap::new(),
            told_translations: 0,
            description: None,
            asked: BTreeMap::new(),
            questions: BTreeMap::new(),
            clips: BTreeMap::new(),
            last: 0,
            told: None,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    pub fn begin(&mut self) {
        self.page(|page| {
            for (key, value) in SETTINGS {
                let mut props = vec![
                    val("domain", DOMAIN),
                    val("key", key),
                    val("default", value),
                ];
                if matches!(key, "allowed" | "languages") {
                    props.push(val("type", "list"));
                }
                page.put("setting", &format!("set-{key}"), &props);
            }
        });
        self.announce();
    }

    fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    // -- What was chosen ----------------------------------------------------------

    fn setting(&self, key: &str) -> &str {
        self.settings.get(key).map_or("", String::as_str)
    }

    fn read(&self, id: &str) -> Option<Provider> {
        Provider::read(id, self.setting("address"), &self.agents)
    }

    fn provider(&self) -> Option<Provider> {
        self.read(self.setting("provider"))
    }

    fn may_have(&self, who: &str) -> bool {
        self.setting("allowed").lines().any(|w| w == who)
    }

    fn set(&mut self, key: &'static str, value: String) {
        let kind = if key == "allowed" { "list" } else { "string" };
        let props = [val("value", &*value), val("type", kind)];
        self.settings.insert(key, value);
        let id = format!("set-{key}");
        self.page(|page| page.message("set", &id, &props));
        self.announce();
    }

    /// Someone has agreed. Only [`Writing::pressed`] may call this.
    fn allow(&mut self, who: &Who) {
        if !self.may_have(&who.id) {
            let mut all: Vec<_> = self.setting("allowed").lines().collect();
            all.push(&who.id);
            let all = all.join("\n");
            self.set("allowed", all);
        }
    }

    /// Say whether there are writing tools, and who does it, so that others know whether to show them.
    pub fn announce(&mut self) {
        let mut props = Vec::new();
        if let Some(provider) = self.provider() {
            props.push(byo_kit::out::flag("available"));
            props.push(val("provider", provider.name()));
            props.extend(provider.who().map(|who| val("who", who.name)));
            let languages = self.setting("languages").lines().map(str::trim);
            props.push(lines("languages", languages.filter(|l| !l.is_empty())));
        }
        if self.told.as_ref() != Some(&props) {
            self.page(|page| page.put(TYPE, OBJECT, &props));
            self.told = Some(props);
        }
    }

    // -- What others ask for --------------------------------------------------------

    fn respond(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    fn refuse(&self, kind: &str, seq: u64, error: &str) {
        self.respond(kind, seq, &[val("error", error)]);
    }

    pub fn request(&mut self, kind: &str, seq: u64, props: &[Prop]) {
        match kind {
            "write" => self.write(seq, props),
            "translate" => self.translate(seq, props),
            "describe" => self.describe(seq, props),
            "providers" => {
                let task = Task::Providers(self.agents.clone());
                self.ask_for(Asked::Providers(seq), task);
            }
            "models" => {
                let Some(provider) = self.read(get(props, "provider").unwrap_or_default()) else {
                    return self.refuse(kind, seq, "not-found");
                };
                // It has to be started for that, and could tell someone.
                if provider.who().is_some_and(|who| !self.may_have(&who.id)) {
                    return self.refuse(kind, seq, "not-allowed");
                }
                self.ask_for(Asked::Models(seq), Task::Models(provider));
            }
            "allow" => {
                let who = match has(props, "cloud") {
                    true => Some(ollama_cloud()),
                    false => {
                        let provider = get(props, "provider").unwrap_or_default();
                        self.read(provider).and_then(|p| p.who())
                    }
                };
                match who {
                    Some(who) if !self.may_have(&who.id) => {
                        let number = self.number();
                        let seat = get(props, "seat").unwrap_or_default();
                        self.ask(&format!("allow-{number}"), &who, None, seat);
                        self.questions.insert(number, (seq, who));
                    }
                    _ => self.respond(kind, seq, &[byo_kit::out::flag("allowed")]),
                }
            }
            _ => self.refuse(kind, seq, "unhandled"),
        }
    }

    fn ask_for(&mut self, asked: Asked, task: Task) {
        let number = self.number();
        let stop = Stop::default();
        self.asked.insert(number, (asked, stop.clone()));
        (self.start)(Job { number, stop, task });
    }

    fn write(&mut self, seq: u64, props: &[Prop]) {
        let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
        let action = Action::from_name(&text("action"));
        let error = match (action, self.provider()) {
            (None, _) => Some("no-such-action"),
            (_, None) => Some("off"),
            _ if text("text").trim().is_empty() => Some("empty"),
            _ if text("text").chars().count() > LONGEST => Some("too-long"),
            _ => None,
        };
        let (Some(action), None) = (action, error) else {
            return self.refuse("write", seq, error.unwrap_or("no-such-action"));
        };
        // Everybody has one at a time.
        self.stop(&text("seat"));
        let number = self.number();
        let request = Request {
            seq,
            seat: text("seat"),
            action,
            text: text("text"),
            language: text("language"),
            wish: text("instruction"),
            can_replace: has(props, "can-replace"),
            can_insert: has(props, "can-insert"),
            state: State::Placing,
            shown: Shown::Working(String::new()),
            panel: Panel::new(format!("w{number}"), text("seat"), None),
            job: 0,
            stop: Stop::default(),
            mark: new_mark(),
            who: String::new(),
            may_leave: false,
            is_dirty: false,
        };
        self.requests.insert(number, request);
        match get(props, "at").filter(|at| !at.is_empty()) {
            Some(at) => {
                let index = get(props, "index").map(|i| val("index", i));
                self.out
                    .batch(|em| em.request("measure", number, at, index.as_slice()));
            }
            None => self.placed(number, None),
        }
    }

    /// An answer to `?measure`
    pub fn measured(&mut self, number: u64, props: &[Prop]) {
        self.placed(number, Rect::measured(props));
    }

    fn placed(&mut self, number: u64, anchor: Option<Rect>) {
        let Some(request) = self.requests.get_mut(&number) else {
            return;
        };
        if request.state != State::Placing {
            return;
        }
        request.panel = Panel::new(format!("w{number}"), request.seat.clone(), anchor);
        match request.action == Action::Change && request.wish.trim().is_empty() {
            true => {
                request.state = State::Describing;
                request.shown = Shown::Wish(String::new());
                request.is_dirty = true;
            }
            false => self.go_on(number),
        }
    }

    /// Ask whether it may be sent, or have it done.
    fn go_on(&mut self, number: u64) {
        let provider = self.provider();
        let who = provider.as_ref().and_then(Provider::who);
        let may = who.as_ref().is_none_or(|who| self.may_have(&who.id));
        match (provider, who) {
            (None, _) => self.fail(number, tr!("Writing Tools are turned off.")),
            (_, Some(who)) if !may => self.look_here(number, who),
            (Some(provider), _) => self.run(number, provider),
        }
    }

    fn fail(&mut self, number: u64, why: &str) {
        if let Some(request) = self.requests.get_mut(&number) {
            request.state = State::Over;
            request.show(Shown::Failed(why.to_owned()));
        }
    }

    /// Before asking, look whether it could stay here.
    fn look_here(&mut self, number: u64, who: Who) {
        self.begin_job(number, State::Looking(who), Task::FindHere);
    }

    fn run(&mut self, number: u64, provider: Provider) {
        let (model, effort) = (
            self.setting("model").to_owned(),
            self.setting("effort").to_owned(),
        );
        let Some(request) = self.requests.get_mut(&number) else {
            return;
        };
        let may_leave = request.may_leave;
        let prompt = Prompt::new(
            request.action,
            &request.text,
            &request.language,
            &request.wish,
            &request.mark,
        );
        request.is_dirty = true;
        request.show(Shown::Working(String::new()));
        request.who = who_does(&provider);
        let may_leave = may_leave || self.may_have(OLLAMA_CLOUD);
        let task = Task::Write {
            provider,
            model,
            effort,
            may_leave,
            prompt,
        };
        self.begin_job(number, State::Working, task);
    }

    fn begin_job(&mut self, number: u64, state: State, task: Task) {
        let job = self.number();
        let Some(request) = self.requests.get_mut(&number) else {
            return;
        };
        // What it did before doesn't count any more.
        request.stop.stop();
        request.stop = Stop::default();
        request.job = job;
        request.state = state;
        let stop = request.stop.clone();
        (self.start)(Job {
            number: job,
            stop,
            task,
        });
    }

    // -- Consent ----------------------------------------------------------------------

    fn ask(&self, id: &str, who: &Who, here: Option<&Engine>, seat: &str) {
        let (what, when) = match id.starts_with("translate-") {
            true => (
                tr!("The text you translate is sent to {name}.", name = who.name),
                tr!("This also allows Writing Tools to send text when you choose one of them."),
            ),
            false => (
                tr!(
                    "Writing Tools will send the text you select, or all text in the field if nothing is selected, to {name}.",
                    name = who.name
                ),
                tr!("Text is only sent when you choose a writing tool or translate something."),
            ),
        };
        let mut text = format!("{what} {}\n{when}", who.how);
        if here.is_none() {
            text.push(' ');
            text += tr!(
                "To keep it on this computer, choose a model in an app such as Ollama or LM Studio."
            );
        }
        let mut alert = Alert::new(&tr!("Send text to {name}?", name = who.name))
            .text(&text)
            .button("send", tr!("Send Text"))
            .cancel()
            // Nobody else can agree.
            .with("only-people", "true")
            .with("icon", "sf:hand.raised fd:security-high");
        if let Some(here) = here {
            alert = alert.button(
                "here",
                &tr!("Use {name} on This Computer", name = here.name),
            );
        }
        if !seat.is_empty() {
            alert = alert.with("seat", seat);
        }
        self.page(|page| alert.put(id, page));
    }

    /// A button in one of the questions
    fn pressed(&mut self, id: &str, props: &[Prop]) -> bool {
        let Some((kind, number)) = id.split_once('-') else {
            return false;
        };
        let Ok(number) = number.parse::<u64>() else {
            return false;
        };
        let button = Answer::of(props).button.to_owned();
        if kind == "allow" {
            let Some((seq, who)) = self.questions.remove(&number) else {
                return false;
            };
            self.page(|page| page.remove("alert", id));
            match button.as_str() {
                "send" => {
                    self.allow(&who);
                    self.respond("allow", seq, &[byo_kit::out::flag("allowed")]);
                }
                _ => self.refuse("allow", seq, "cancelled"),
            }
            return true;
        }
        let state = self.requests.get(&number).map(|r| r.state.clone());
        let Some(State::Asking(who, here)) = state.filter(|_| kind == "consent") else {
            return false;
        };
        self.page(|page| page.remove("alert", id));
        match (button.as_str(), here) {
            ("send", _) => {
                self.allow(&who);
                if let Some(request) = self.requests.get_mut(&number) {
                    request.may_leave = who.id == OLLAMA_CLOUD;
                }
                self.go_on(number);
            }
            ("here", Some(engine)) => {
                self.use_here(engine);
                self.go_on(number);
            }
            _ => self.finish(number, &[val("error", "cancelled")]),
        }
        true
    }

    fn use_here(&mut self, engine: &Engine) {
        self.set("model", String::new());
        self.set("effort", String::new());
        self.set("provider", format!("engine:{}", engine.id));
    }

    // -- What comes back ----------------------------------------------------------------

    pub fn hear(&mut self, job: u64, progress: Progress) {
        if let Some((asked, _)) = self.asked.remove(&job) {
            return self.tell(&asked, progress);
        }
        let Some(progress) = self.hear_translation(job, progress) else {
            return;
        };
        let Some(progress) = self.hear_description(job, progress) else {
            return;
        };
        let found = self.requests.iter().find(|(_, r)| r.job == job);
        let Some(number) = found.map(|(number, _)| *number) else {
            return;
        };
        let Some(request) = self.requests.get_mut(&number) else {
            return;
        };
        match (progress, request.state.clone()) {
            (Progress::Sent { model, is_remote }, State::Working) => {
                request.who = match is_remote {
                    true => format!("{model} · Ollama Cloud"),
                    false => format!("{model} · {}", request.who),
                };
                request.is_dirty = true;
            }
            (Progress::Text(text), State::Working) => {
                let text = clean(&text, &request.mark);
                request.show(Shown::Working(text));
            }
            (Progress::Done(text), State::Working) => {
                let text = clean(&text, &request.mark);
                request.state = State::Over;
                match text.is_empty() {
                    true => request.show(Shown::Failed(tr!("The answer was empty.").to_owned())),
                    false => request.show(Shown::Done(text)),
                }
            }
            (Progress::Leaves, State::Working) => self.look_here(number, ollama_cloud()),
            (Progress::Here(here), State::Looking(who)) => {
                let seat = request.seat.clone();
                // It would be behind the panel.
                let mut page = Page::new(());
                request.panel.close(&mut page);
                request.is_dirty = false;
                request.state = State::Asking(who.clone(), here);
                page.send(&self.out);
                self.ask(&format!("consent-{number}"), &who, here, &seat);
            }
            (Progress::Failed(why), State::Working) => self.fail(number, &why),
            _ => {}
        }
    }

    fn tell(&self, asked: &Asked, progress: Progress) {
        let (kind, seq) = match asked {
            Asked::Providers(seq) => ("providers", *seq),
            Asked::Models(seq) => ("models", *seq),
        };
        let props = match progress {
            Progress::Providers(all) => vec![
                lines("ids", all.iter().map(|p| p[0].as_str())),
                lines("labels", all.iter().map(|p| p[1].as_str())),
                lines("notes", all.iter().map(|p| p[2].as_str())),
            ],
            Progress::Models(all) => {
                let efforts: Vec<_> = all.iter().map(|m| m.efforts.join(" ")).collect();
                let remote = |m: &Model| if m.is_remote { "true" } else { "false" };
                vec![
                    lines("ids", all.iter().map(|m| m.id.as_str())),
                    lines("labels", all.iter().map(|m| m.name.as_str())),
                    lines("efforts", efforts.iter().map(String::as_str)),
                    lines("remote", all.iter().map(remote)),
                ]
            }
            Progress::Failed(why) => vec![val("error", why)],
            _ => vec![val("error", "failed")],
        };
        self.respond(kind, seq, &props);
    }

    /// Answer whoever has asked for it, and close the panel.
    fn finish(&mut self, number: u64, props: &[Prop]) {
        let Some(mut request) = self.requests.remove(&number) else {
            return;
        };
        request.stop.stop();
        let mut page = Page::new(());
        request.panel.close(&mut page);
        if matches!(request.state, State::Asking(..)) {
            page.remove("alert", &format!("consent-{number}"));
        }
        page.send(&self.out);
        self.respond("write", request.seq, props);
    }

    /// Whoever wanted it doesn't any more, or wants something else.
    pub fn stop(&mut self, seat: &str) {
        let numbers = self.requests.iter().filter(|(_, r)| r.seat == seat);
        let numbers: Vec<_> = numbers.map(|(number, _)| *number).collect();
        for number in numbers {
            self.finish(number, &[val("error", "cancelled")]);
        }
    }

    // -- The panel ------------------------------------------------------------------------

    /// Draw what is different. To be called every now and then, not for each letter.
    pub fn draw(&mut self) {
        self.tell_translations();
        if !self.is_dirty() {
            return;
        }
        let mut page = Page::new(());
        for request in self.requests.values_mut().filter(|r| r.is_dirty) {
            request.is_dirty = false;
            if matches!(request.state, State::Placing | State::Asking(..)) {
                continue;
            }
            let look = Look {
                action: request.action,
                who: &request.who,
                text: &request.text,
                shown: &request.shown,
                can_replace: request.can_replace,
                can_insert: request.can_insert,
            };
            request.panel.draw(&look, &mut page);
        }
        page.send(&self.out);
    }

    pub fn is_dirty(&self) -> bool {
        self.requests.values().any(|r| r.is_dirty) || self.has_new_translations()
    }

    fn button(&mut self, number: u64, name: &str) {
        let Some(request) = self.requests.get_mut(&number) else {
            return;
        };
        let answer = match &request.shown {
            Shown::Done(answer) => Some(fit(answer, &request.text)),
            _ => None,
        };
        match (name, answer) {
            ("cancel", _) => self.finish(number, &[val("error", "cancelled")]),
            ("go", _) if request.state == State::Describing => {
                if let Shown::Wish(wish) = &request.shown
                    && !wish.trim().is_empty()
                {
                    request.wish = wish.clone();
                    self.go_on(number);
                    self.refocus(number);
                }
            }
            ("again", _) if request.state == State::Over => {
                self.go_on(number);
                self.refocus(number);
            }
            ("copy", Some(answer)) => {
                let seat = request.seat.clone();
                self.copy(answer.trim().to_owned(), &seat);
                self.finish(number, &[val("error", "cancelled")]);
            }
            ("replace", Some(answer)) if request.can_replace => {
                self.finish(number, &[val("how", "replace"), val("text", answer)]);
            }
            ("insert", Some(answer)) if request.can_insert => {
                self.finish(number, &[val("how", "insert"), val("text", answer.trim())]);
            }
            _ => {}
        }
    }

    /// What had the focus in the panel may be gone.
    fn refocus(&self, number: u64) {
        if let Some(request) = self.requests.get(&number).filter(|r| r.panel.is_open) {
            self.page(|page| request.panel.focus(&request.shown, page));
        }
    }

    fn key(&mut self, number: u64, props: &[Prop]) -> bool {
        let Some(request) = self.requests.get(&number) else {
            return false;
        };
        if ["mod-ctrl", "mod-alt", "mod-meta", "mod-shift"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        match get(props, "key").unwrap_or_default() {
            "Escape" => self.button(number, "cancel"),
            // Not if it is still held from before
            "Enter" if !has(props, "repeat") => {
                let look = Look {
                    action: request.action,
                    who: "",
                    text: &request.text,
                    shown: &request.shown,
                    can_replace: request.can_replace,
                    can_insert: request.can_insert,
                };
                if let Some(name) = look.default() {
                    self.button(number, name);
                }
            }
            _ => return false,
        }
        true
    }

    // -- Events -----------------------------------------------------------------------------

    /// `None` if it isn't about something of this
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Option<bool> {
        if let Some(key) = id.strip_prefix("set-") {
            let (key, _) = SETTINGS.iter().find(|(k, _)| *k == key)?;
            if kind == "change" {
                let value = get(props, "value").unwrap_or_default();
                self.settings.insert(*key, value.to_owned());
                self.announce();
            }
            return Some(true);
        }
        if id.starts_with("consent-") || id.starts_with("allow-") {
            return Some(kind == "press" && self.pressed(id, props));
        }
        if id.starts_with("translate-") {
            return Some(kind == "press" && self.answered_translation(id, props));
        }
        if id == "describe" {
            return Some(kind == "press" && self.answered_pictures(props));
        }
        let rest = id.strip_prefix('w')?;
        let (number, part) = rest.split_once('-').unwrap_or((rest, ""));
        let number: u64 = number.parse().ok()?;
        match (part, kind) {
            ("panel", "keydown") => return Some(self.key(number, props)),
            ("panel", "pointerdown") => {
                self.refocus(number);
                // Its background moves it.
                return Some(false);
            }
            ("", "close") => self.button(number, "cancel"),
            // It stays in any case.
            ("", "moved") => {}
            ("wish", "input") => {
                let text = get(props, "value").unwrap_or_default().to_owned();
                if let Some(request) = self.requests.get_mut(&number)
                    && let Shown::Wish(wish) = &mut request.shown
                {
                    // The field has it already, but has to hear it back.
                    wish.clone_from(&text);
                    let field = format!("w{number}-wish");
                    self.page(|page| page.patch("text-field", &field, &[val("value", text)]));
                }
            }
            (_, "press") => self.button(number, part.strip_prefix("do-")?),
            _ => return Some(false),
        }
        Some(true)
    }

    // -- The clipboard ------------------------------------------------------------------------

    fn copy(&mut self, text: String, seat: &str) {
        let id = format!("copy{}", self.number());
        let mut props = vec![val("types", TEXT.join(","))];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let old = self.clips.insert(seat.to_owned(), (id.clone(), text));
        self.page(|page| {
            page.put("clipboard", &id, &props);
            if let Some((old, _)) = old {
                page.remove("clipboard", &old);
            }
        });
    }

    /// Someone else has copied something. There is only one at a time.
    pub fn clipboard(&mut self, id: &str, props: &[Prop]) {
        let is_own = id.split_once(':').is_none_or(|(c, _)| c == self.client);
        if is_own || has(props, "primary") {
            return;
        }
        if let Some((old, _)) = self.clips.remove(get(props, "seat").unwrap_or_default()) {
            self.page(|page| page.remove("clipboard", &old));
        }
    }

    pub fn paste(&self, seq: u64, target: &str, wanted: &str) {
        let clip = self.clips.values().find(|(id, _)| id == local(target));
        let props = match (clip, mime::choose(&TEXT, wanted)) {
            (Some((_, text)), Some(kind)) => vec![val("type", kind), val("text", &**text)],
            (Some(_), None) => vec![val("error", "no-such-type")],
            _ => vec![val("error", "unhandled")],
        };
        self.respond("paste", seq, &props);
    }

    /// Everything ends.
    pub fn end(&mut self) {
        self.requests.values().for_each(|r| r.stop.stop());
        self.end_translations();
        self.end_description("cancelled");
        self.asked.values().for_each(|(_, stop)| stop.stop());
    }
}

#[cfg(test)]
#[path = "writing_tests.rs"]
mod tests;
