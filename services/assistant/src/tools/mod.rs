//! What agents can do on this computer: see and use apps, draw on the screen, arrange windows, change settings, and have
//! small windows of their own. Each kind is an MCP server, which agents get with their sessions. See “Tools for agents” in
//! `ASSISTANT.md`.
//!
//! Each call has a thread of its own, which can simply wait for answers and people. All that it has to know or change is in
//! the main one, where [`Work::with`] does something. So what someone has allowed is always looked at right before it counts.

mod change;
mod desk;
mod draw;
mod hands;
pub mod host;
pub mod list;
mod see;
#[cfg(test)]
mod tests;
mod ui;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_acp::engine::Engine;
use byo_acp::mcp::Outcome;
use byo_acp::tools::{Access, Asked, Deed, Level, NOT_NOW, Order, Scope};
use byo_kit::out::SharedOut;
use byo_kit::page::{Page, Parts};
use byo_kit::props::get;
use serde_json::Value;

use desk::Desk;
pub use desk::is_never;
use draw::Drawings;
use hands::Hands;
pub use see::read as read_picture;
use see::{Frame, Refs};
use ui::Uis;

/// Something that a call does in the main thread
pub type Doing = Box<dyn FnOnce(&mut Engine, &mut Tools) + Send>;
pub type ToMain = Arc<dyn Fn(Doing) -> bool + Send + Sync>;

/// How long others can take to answer
const ANSWER: Duration = Duration::from_secs(10);

/// The sequence numbers of requests from here begin with this, as others in this program have their own.
const FIRST: u64 = 1 << 40;

const GONE: &str = "The user has stopped this.";

/// What a call waits for
#[derive(Debug)]
enum Signal {
    Answer(u64, Vec<Prop>),
    Decided(u64, bool),
    Cancelled,
}

/// A call, while it is at work
struct Call {
    key: u64,
    tell: Sender<Signal>,
}

/// What a session has here
#[derive(Default)]
struct Stage {
    hands: Option<Hands>,
    /// Where what was last seen is on the screens
    frame: Option<Frame>,
    refs: Refs,
    drawings: Drawings,
    uis: Uis,
    /// How its changes are undone, by their numbers
    undo: BTreeMap<u64, change::Undo>,
}

pub struct Tools {
    out: SharedOut,
    main: ToMain,
    desk: Desk,
    stages: BTreeMap<u64, Stage>,
    calls: BTreeMap<u64, Call>,
    /// Who waits for an answer, by its sequence number
    requests: HashMap<u64, u64>,
    /// Which questions calls wait for
    asks: HashMap<u64, u64>,
    last: u64,
    /// The small signs that say what agents do
    signs: Parts,
    /// Apps that agents may never see, by their IDs, as someone has said in the settings
    blocked: Vec<String>,
}

/// A call, in its own thread
pub struct Work {
    key: u64,
    call: u64,
    main: ToMain,
    signals: Receiver<Signal>,
    /// It is the agent who wants it, so only while that is at work.
    is_agent: bool,
}

fn ended<E>(_: E) -> String {
    "This isn't available any more.".to_owned()
}

impl Work {
    /// Do something in the main thread.
    fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Engine, &mut Tools) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let (tell, hear) = mpsc::channel();
        let (key, call, is_agent) = (self.key, self.call, self.is_agent);
        let doing = Box::new(move |engine: &mut Engine, tools: &mut Tools| {
            let result = match tools.calls.contains_key(&call) {
                false => Err(GONE.to_owned()),
                true if is_agent && !engine.is_at_work(key) => Err(NOT_NOW.to_owned()),
                true => f(engine, tools),
            };
            let _ = tell.send(result);
        });
        if !(self.main)(doing) {
            return Err(ended(()));
        }
        hear.recv().map_err(ended)?
    }

    /// The same for something that it may only do with this access
    fn with_access<T: Send + 'static>(
        &self,
        access: &Access,
        f: impl FnOnce(&mut Engine, &mut Tools) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let (key, access) = (self.key, access.clone());
        self.with(move |engine, tools| match engine.has_access(key, &access) {
            true => f(engine, tools),
            false => Err("The user hasn't allowed this. Call request_access first.".to_owned()),
        })
    }

    fn stage<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Stage) -> T + Send + 'static,
    ) -> Result<T, String> {
        let key = self.key;
        self.with(move |_, tools| Ok(f(tools.stages.entry(key).or_default())))
    }

    /// Wait for so long, or until it is cancelled.
    fn pause(&self, time: Duration) -> Result<(), String> {
        let end = Instant::now() + time;
        loop {
            match self
                .signals
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            {
                Ok(Signal::Cancelled) => return Err(GONE.to_owned()),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return Ok(()),
                Err(RecvTimeoutError::Disconnected) => return Err(GONE.to_owned()),
            }
        }
    }

    /// Ask someone else on the bus. An `error` in the answer is one.
    fn ask(&self, kind: &str, target: &str, props: Vec<Prop>) -> Result<Vec<Prop>, String> {
        let call = self.call;
        let (kind, target) = (kind.to_owned(), target.to_owned());
        let seq = self.with(move |_, tools| {
            tools.last += 1;
            let seq = tools.last;
            tools.requests.insert(seq, call);
            tools
                .out
                .batch(|em| em.request(&kind, seq, &target, &props));
            Ok(seq)
        })?;
        let end = Instant::now() + ANSWER;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.signals.recv_timeout(left) {
                Ok(Signal::Answer(of, props)) if of == seq => {
                    return match get(&props, "error") {
                        Some(error) => Err(error.to_owned()),
                        None => Ok(props),
                    };
                }
                Ok(Signal::Cancelled) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(GONE.to_owned());
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return Err("no answer".to_owned()),
            }
        }
    }

    /// Have all of some types, as they are now.
    fn observe(&self, types: &'static [&'static str]) -> Result<(), String> {
        let is_new = self.with(move |_, tools| Ok(tools.desk.observe(types, &tools.out)))?;
        if is_new {
            // Nobody knows this, but the answer comes after what there was to tell.
            let _ = self.ask("settled", "assistant-nothing", Vec::new());
        }
        Ok(())
    }

    fn decided(&self, asked: Asked, no: &str) -> Result<(), String> {
        let Asked::Waits(ask) = asked else {
            return Ok(());
        };
        loop {
            match self.signals.recv() {
                Ok(Signal::Decided(of, true)) if of == ask => return Ok(()),
                Ok(Signal::Decided(of, false)) if of == ask => return Err(no.to_owned()),
                Ok(Signal::Cancelled) | Err(_) => return Err(GONE.to_owned()),
                Ok(_) => {}
            }
        }
    }

    /// Have someone allow something, unless they have already.
    fn need(&self, access: Access, why: &str) -> Result<(), String> {
        let (key, call, why) = (self.key, self.call, why.to_owned());
        let asked = self.with(move |engine, tools| {
            let asked = engine.ask_access(key, access, &why)?;
            tools.wait_for(asked, call);
            Ok(asked)
        })?;
        self.decided(
            asked,
            "The user said no. Don't ask again unless they bring it up.",
        )
    }

    /// Have someone allow a change.
    fn agree(&self, deed: Deed, why: &str) -> Result<(), String> {
        let (key, call, why) = (self.key, self.call, why.to_owned());
        let asked = self.with(move |engine, tools| {
            let asked = engine.ask_change(key, deed, &why)?;
            tools.wait_for(asked, call);
            Ok(asked)
        })?;
        self.decided(asked, "The user said no, so nothing was changed.")
    }
}

/// What it is called with
struct Input(Value);

impl Input {
    fn text(&self, name: &str) -> Option<&str> {
        self.0[name]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
    }

    fn must(&self, name: &str) -> Result<&str, String> {
        self.text(name)
            .ok_or_else(|| format!("'{name}' is missing"))
    }

    fn why(&self) -> &str {
        self.text("reason").unwrap_or_default()
    }

    fn number(&self, name: &str) -> Option<f64> {
        self.0[name].as_f64().filter(|n| n.is_finite())
    }

    fn is(&self, name: &str) -> bool {
        self.0[name] == Value::Bool(true)
    }
}

fn run(work: &Work, tool: &str, input: &Input) -> Outcome {
    match tool {
        "list_apps" => see::list_apps(work),
        "request_access" => see::request_access(work, input),
        "screenshot" => see::screenshot(work, input),
        "read_ui" => see::read_ui(work, input),
        "click" => hands::click(work, input),
        "move_pointer" => hands::move_pointer(work, input),
        "drag" => hands::drag(work, input),
        "scroll" => hands::scroll(work, input),
        "type_text" => hands::type_text(work, input),
        "press_keys" => hands::press_keys(work, input),
        "wait" => hands::wait(work, input),
        "draw" => draw::draw(work, input),
        "clear" => draw::clear(work, input),
        "list_windows" => change::list_windows(work),
        "arrange_window" => change::arrange_window(work, input),
        "open_app" => change::open_app(work, input),
        "read_settings" => change::read_settings(work, input),
        "change_setting" => change::change_setting(work, input),
        "list_changes" => change::list_changes(work),
        "undo" => change::undo_last(work, input),
        "show_ui" => ui::show(work, input),
        "update_ui" => ui::update(work, input),
        "close_ui" => ui::close(work, input),
        _ => Err("There is no such tool".to_owned()),
    }
}

impl Tools {
    pub fn new(out: SharedOut, main: ToMain) -> Self {
        Self {
            out,
            main,
            desk: Desk::default(),
            stages: BTreeMap::new(),
            calls: BTreeMap::new(),
            requests: HashMap::new(),
            asks: HashMap::new(),
            last: FIRST,
            signs: Parts::default(),
            blocked: Vec::new(),
        }
    }

    pub fn set_blocked(&mut self, blocked: &str) {
        let names = blocked.split([' ', ',', '\n']).filter(|n| !n.is_empty());
        self.blocked = names.map(str::to_owned).collect();
    }

    fn start(&mut self, key: u64, is_agent: bool, f: impl FnOnce(&Work) + Send + 'static) -> u64 {
        self.last += 1;
        let call = self.last;
        let (tell, signals) = mpsc::channel();
        self.calls.insert(call, Call { key, tell });
        let work = Work {
            key,
            call,
            main: self.main.clone(),
            signals,
            is_agent,
        };
        std::thread::spawn(move || {
            f(&work);
            let over = Box::new(move |_: &mut Engine, tools: &mut Tools| tools.end_call(call));
            (work.main)(over);
        });
        call
    }

    /// An agent uses a tool. Returns the number of the call.
    pub fn call(
        &mut self,
        key: u64,
        tool: String,
        input: Value,
        answer: impl FnOnce(Outcome) + Send + 'static,
    ) -> u64 {
        self.start(key, true, move |work| {
            answer(run(work, &tool, &Input(input)));
        })
    }

    pub fn cancel(&mut self, call: u64, engine: &mut Engine) {
        // Nobody has to answer what it has asked.
        for (ask, _) in self.asks.iter().filter(|(_, c)| **c == call) {
            engine.take_back(*ask);
        }
        if let Some(call) = self.calls.remove(&call) {
            let _ = call.tell.send(Signal::Cancelled);
        }
    }

    fn end_call(&mut self, call: u64) {
        self.calls.remove(&call);
        self.requests.retain(|_, c| *c != call);
        self.asks.retain(|_, c| *c != call);
    }

    fn wait_for(&mut self, asked: Asked, call: u64) {
        if let Asked::Waits(ask) = asked {
            self.asks.insert(ask, call);
        }
    }

    fn tell(&self, call: u64, signal: Signal) {
        if let Some(call) = self.calls.get(&call) {
            let _ = call.tell.send(signal);
        }
    }

    /// Whether it was an answer to something from here
    pub fn answered(&mut self, seq: u64, props: &[Prop]) -> bool {
        let call = self.requests.remove(&seq);
        if let Some(call) = call {
            self.tell(call, Signal::Answer(seq, props.to_vec()));
        }
        call.is_some() || seq > FIRST
    }

    /// What there is on the screen has changed.
    pub fn observed(&mut self, commands: &[Command]) {
        self.desk.apply(commands);
    }

    /// `None` if it isn't about something of this
    pub fn event(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        engine: &mut Engine,
    ) -> Option<bool> {
        let (key, name) = id.strip_prefix(OWN)?.split_once('-')?;
        let key = key.parse().ok()?;
        if let Some(sign) = name.strip_prefix("sign-") {
            self.press_sign(kind, sign, key, engine);
            return Some(true);
        }
        let wish = { self.stages.get_mut(&key)? }
            .uis
            .event(key, kind, name, props, &self.out);
        if let Some(wish) = wish {
            engine.wish(wish);
        }
        Some(true)
    }

    /// To be called after something has happened
    pub fn tick(&mut self, engine: &mut Engine) {
        for order in engine.take_orders() {
            match order {
                Order::Decided(ask, is_yes) => {
                    if let Some(call) = self.asks.remove(&ask) {
                        self.tell(call, Signal::Decided(ask, is_yes));
                    }
                }
                Order::Clear(key) => self.clear_drawings(key),
                Order::Undo(key, id) => {
                    self.start(key, false, move |work| {
                        if let Err(why) = change::undo(work, id) {
                            let _ = work.with(move |engine, _| {
                                engine.not_undone(&why);
                                Ok(())
                            });
                        }
                    });
                }
            }
        }
        let gone: Vec<u64> = { self.stages.keys().copied() }
            .filter(|key| !engine.is_alive(*key))
            .collect();
        for key in gone {
            self.let_go(key);
        }
        let waits = engine.has_asks() || self.desk.asks_people();
        for (key, stage) in &mut self.stages {
            let limits = hands::limits(&self.desk, &self.blocked, engine, *key);
            if let Some(hands) = &mut stage.hands {
                match limits.filter(|_| engine.is_at_work(*key)) {
                    Some(limits) => hands.limit(&limits, &self.out),
                    None => {
                        hands.stop(&self.out);
                        stage.hands = None;
                    }
                }
            }
            // Nothing that an agent has drawn may cover what someone is asked.
            stage.drawings.hide(waits, &self.out);
            engine.set_drawings(*key, !stage.drawings.is_empty());
        }
        // Nobody has to know what is on the screen any more.
        if !engine.has_grants() && self.calls.is_empty() {
            // Only whether something is asked, which drawings may not cover
            match self.stages.values().any(|s| !s.drawings.is_empty()) {
                true => self.desk.only(desk::WINDOWS, &self.out),
                false => self.desk.forget(&self.out),
            }
        }
        self.draw_signs(engine);
    }

    fn clear_drawings(&mut self, key: u64) {
        if let Some(stage) = self.stages.get_mut(&key) {
            stage.drawings.clear(&self.out);
        }
    }

    /// A session is gone, with all that it had here.
    fn let_go(&mut self, key: u64) {
        if let Some(mut stage) = self.stages.remove(&key) {
            if let Some(mut hands) = stage.hands.take() {
                hands.stop(&self.out);
            }
            stage.drawings.clear(&self.out);
            stage.uis.close_all(key, &self.out);
        }
        for call in self.calls.values().filter(|c| c.key == key) {
            let _ = call.tell.send(Signal::Cancelled);
        }
    }

    /// The signs at the bottom of the screen: who uses what, or has drawn something, and how to end that
    fn draw_signs(&mut self, engine: &Engine) {
        let mut parts = Vec::new();
        for (key, stage) in &self.stages {
            let Some((agent, _)) = engine.names_of(*key) else {
                continue;
            };
            let uses = stage.hands.is_some();
            if uses || !stage.drawings.is_empty() {
                parts.push(draw::sign(*key, &agent, uses, !stage.drawings.is_empty()));
            }
        }
        let all = match parts.is_empty() {
            true => Vec::new(),
            false => vec![draw::signs(parts)],
        };
        let mut page = Page::new(());
        self.signs.update_top(all, &mut page);
        page.send(&self.out);
    }

    fn press_sign(&mut self, kind: &str, sign: &str, key: u64, engine: &mut Engine) {
        if kind != "press" {
            return;
        }
        match sign {
            "stop" => engine.wish(byo_acp::news::Wish::Stop(key)),
            _ => self.clear_drawings(key),
        }
    }

    /// Nothing of ours may stay.
    pub fn end(&mut self) {
        let all: Vec<u64> = self.stages.keys().copied().collect();
        all.into_iter().for_each(|key| self.let_go(key));
    }
}

/// What the IDs of objects of a session begin with, before its number
const OWN: &str = "t";

fn own(key: u64, name: &str) -> String {
    format!("{OWN}{key}-{name}")
}

fn app_access(id: &str, name: &str, level: Level) -> Access {
    let (id, name) = (id.to_owned(), name.to_owned());
    Access::new(Scope::App { id, name }, level)
}
