//! Talking to agents that run: starting them, what they answer, and what they want from us.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::agents::{self, Agent};
use crate::asks::{self, About, Ask, Entered};
use crate::compose::Message;
use crate::engine::{Chat, Engine, Happening, seconds};
use crate::news::{self, Abilities, Method, Notice, State};
use crate::paths::{self, Place};
use crate::pty::{self, Exit, Output, Pty, Tail};
use crate::rpc::{self, Connection, Event, Failure, Launch};
use crate::session::{Setting, Tool};
use crate::store::Known;
use crate::tools::{Grant, Order, TOOLS};
use crate::words;
use byo_kit::{tr, trc};

/// The version of the protocol. Agents answer with the one that they speak.
const VERSION: u64 = 1;

/// So many earlier sessions are asked for at most.
const MOST_EARLIER: usize = 200;

/// Updates about sessions that we don't know yet
const MOST_EARLY: usize = 100;

/// What a request was for
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Wanted {
    Begin,
    New(u64),
    Load(u64),
    Resume(u64),
    Prompt(u64),
    Mode(u64, String),
    Knob(u64),
    /// Options are chosen as they were before, one after the other. These are done.
    Choice(u64, BTreeSet<String>),
    Earlier(PathBuf, usize),
    SignIn,
    SignOut,
}

/// An agent that runs, for all sessions with it
pub(crate) struct Link {
    pub agent: String,
    connection: Connection,
    pub is_ready: bool,
    pub can: Abilities,
    pub methods: Vec<Method>,
    waiting: HashMap<u64, Wanted>,
    early: Vec<(String, Value)>,
    /// How it was started
    launch: Launch,
}

impl Link {
    /// What others see of it
    pub fn show(&self) -> news::Link {
        news::Link {
            agent: self.agent.clone(),
            can: self.can,
            methods: self.methods.clone(),
        }
    }
}

/// A command that runs for an agent, or that did
pub(crate) struct Terminal {
    pub link: u64,
    pub chat: u64,
    pub command: String,
    pty: Option<Pty>,
    pub tail: Tail,
    /// How many bytes it has written so far
    pub total: u64,
    pub exit: Option<Exit>,
    /// Requests that want to know when it ends
    waiting: Vec<Value>,
    /// How much of it still holds up the program
    held: usize,
    is_released: bool,
}

impl Terminal {
    /// The program can go on. This isn't said at once, or one that writes all the time would keep us busy.
    pub fn breathe(&mut self) {
        let held = std::mem::take(&mut self.held);
        if let Some(pty) = &self.pty {
            pty.arrived(held);
        }
    }

    pub fn is_held(&self) -> bool {
        self.held > 0
    }

    pub fn is_over(&self) -> bool {
        self.exit.is_some()
    }

    fn exit_status(&self) -> Value {
        let exit = self.exit.unwrap_or_default();
        json!({"exitCode": exit.code, "signal": exit.signal.map(|s| s.to_string())})
    }
}

/// Someone is signing in to an agent.
pub(crate) struct SignIn {
    pub link: u64,
    pub error: String,
    pub is_waiting: bool,
    pub terminal: Option<LoginTerminal>,
}

/// The agent asks there.
pub(crate) struct LoginTerminal {
    pub command: String,
    pty: Pty,
    tail: Tail,
    /// What wasn't told yet
    pending: Vec<u8>,
    held: usize,
}

impl SignIn {
    pub fn breathe(&mut self) {
        if let Some(terminal) = &mut self.terminal {
            terminal.pty.arrived(std::mem::take(&mut terminal.held));
        }
    }
}

impl LoginTerminal {
    /// What is new, or everything
    pub fn take(&mut self, is_all: bool) -> Vec<u8> {
        let pending = std::mem::take(&mut self.pending);
        match is_all {
            true => self.tail.bytes(),
            false => pending,
        }
    }
}

fn read_methods(value: &Value) -> Vec<Method> {
    let method = |v: &Value| {
        let id = v["id"].as_str()?.to_owned();
        let terminal = (v["type"] == "terminal").then(|| {
            let words = v["args"].as_array().into_iter().flatten();
            let words = words.filter_map(|w| Some(w.as_str()?.to_owned()));
            let variables = v["env"].as_object().into_iter().flatten();
            let variables =
                variables.filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())));
            (words.collect(), variables.collect::<Vec<_>>())
        });
        let is_dangerous = |(_, variables): &(Vec<String>, Vec<(String, String)>)| {
            variables.iter().any(|(name, _)| agents::is_dangerous(name))
        };
        if terminal.as_ref().is_some_and(is_dangerous) {
            return None;
        }
        Some(Method {
            name: words::line(v["name"].as_str().unwrap_or(&id), 80),
            about: words::line(v["description"].as_str().unwrap_or_default(), 300),
            id,
            terminal,
        })
    };
    let all = value.as_array().into_iter().flatten();
    all.filter_map(method).collect()
}

fn read_abilities(value: &Value) -> Abilities {
    let sessions = &value["sessionCapabilities"];
    Abilities {
        loads: value["loadSession"] == true,
        resumes: sessions["resume"].is_object(),
        lists: sessions["list"].is_object(),
        closes: sessions["close"].is_object(),
        pictures: value["promptCapabilities"]["image"] == true,
        signs_out: value["auth"]["logout"].is_object(),
    }
}

fn hello() -> Value {
    json!({
        "protocolVersion": VERSION,
        "clientCapabilities": {
            "fs": {"readTextFile": true, "writeTextFile": true},
            "terminal": true,
            "auth": {"terminal": true},
            "elicitation": {"form": {}, "url": {}},
            "plan": {},
            "session": {"configOptions": {"boolean": {}}},
        },
        "clientInfo": {
            "name": "byo-agents",
            "title": "Agents",
            "version": env!("CARGO_PKG_VERSION"),
        },
    })
}

/// Why a file can't be read or written, for the agent
fn trouble(e: &std::io::Error) -> Failure {
    let code = match e.kind() {
        std::io::ErrorKind::NotFound => rpc::NO_SUCH_THING,
        _ => rpc::FAILED,
    };
    Failure::new(code, e.to_string())
}

/// For the agent, as well
fn wrong(what: &str) -> Failure {
    Failure::new(rpc::WRONG, what)
}

impl Engine {
    // Starting

    /// Have the agent run. Returns the number of its link.
    fn connect(&mut self, id: &str) -> Result<u64, String> {
        if let Some((link, _)) = self.links.iter().find(|(_, l)| l.agent == id) {
            return Ok(*link);
        }
        let agent = self
            .agent(id)
            .ok_or(tr!("This agent is no longer in the list."))?;
        let home = byo_kit::folders::home();
        let Some((launch, _)) = agent.launch(Some(home)) else {
            let Agent { name, website, .. } = agent;
            return Err(match website.is_empty() {
                true => tr!("{name} isn’t installed.", name),
                false => tr!(
                    "{name} isn’t installed. To get it, visit {website}",
                    name,
                    website
                ),
            });
        };
        let link = self.number();
        let tell = self.tell.clone();
        let tell = move |event| tell(Happening::Agent(link, event));
        let connection = Connection::start(&launch, tell).map_err(|e| e.to_string())?;
        let new = Link {
            agent: id.to_owned(),
            connection,
            is_ready: false,
            can: Abilities::default(),
            methods: Vec::new(),
            waiting: HashMap::new(),
            early: Vec::new(),
            launch,
        };
        self.links.insert(link, new);
        self.request(link, "initialize", hello(), Wanted::Begin);
        Ok(link)
    }

    fn request(&mut self, link: u64, method: &str, params: Value, wanted: Wanted) {
        if let Some(link) = self.links.get_mut(&link) {
            let id = link.connection.request(method, params);
            link.waiting.insert(id, wanted);
        }
    }

    fn reply(&self, link: u64, id: &Value, result: Result<Value, Failure>) {
        if let Some(link) = self.links.get(&link) {
            link.connection.answer(id, result);
        }
    }

    /// Start a session, or go on with it.
    pub fn begin(&mut self, key: u64) {
        let Some(chat) = self.chats.get_mut(&key) else {
            return;
        };
        if matches!(chat.state, State::Starting | State::Ready | State::Working) {
            return;
        }
        if !chat.folder.is_dir() {
            let folder = paths::show(&chat.folder);
            chat.state = State::Broken(tr!("The folder “{folder}” doesn’t exist.", folder));
            return;
        }
        chat.enter(State::Starting);
        let agent = chat.agent.clone();
        let link = self.connect(&agent);
        let Some(chat) = self.chats.get_mut(&key) else {
            return;
        };
        match link {
            Ok(link) => {
                chat.link = Some(link);
                if self.links.get(&link).is_some_and(|l| l.is_ready) {
                    self.open_session(key);
                }
            }
            Err(e) => chat.state = State::Broken(e),
        }
    }

    /// The agent is ready, so it can be asked for the session.
    fn open_session(&mut self, key: u64) {
        let Some(chat) = self.chats.get_mut(&key) else {
            return;
        };
        let Some((number, link)) = chat.link.and_then(|l| Some((l, self.links.get(&l)?))) else {
            return;
        };
        if chat.live == Some(number) {
            chat.state = State::Ready;
            return self.pump(key);
        }
        let folder = chat.folder.to_string_lossy().into_owned();
        let can = link.can;
        let servers = self.servers_for(key);
        let Some(chat) = self.chats.get_mut(&key) else {
            return;
        };
        let Some(session) = chat.session.clone() else {
            let params = json!({"cwd": folder, "mcpServers": servers});
            return self.request(number, "session/new", params, Wanted::New(key));
        };
        let params = json!({"sessionId": session, "cwd": folder, "mcpServers": servers});
        // If all of it is here, it only has to go on.
        if can.resumes && (!chat.talk.items.is_empty() || !can.loads) {
            if chat.talk.items.is_empty() {
                chat.talk
                    .note(tr!("Earlier messages can’t be shown"), false);
            }
            self.request(number, "session/resume", params, Wanted::Resume(key));
        } else if can.loads {
            chat.talk.clear();
            chat.talk.is_loading = true;
            self.request(number, "session/load", params, Wanted::Load(key));
        } else {
            let why = tr!("This agent can’t continue earlier sessions.");
            chat.state = State::Broken(why.to_owned());
        }
    }

    /// Send the next message, if it can be.
    pub fn pump(&mut self, key: u64) {
        let Some(chat) = self.chats.get_mut(&key) else {
            return;
        };
        if chat.queue.is_empty() {
            return;
        }
        match chat.state {
            State::Ready => {}
            State::Working | State::Starting => return,
            _ => return self.begin(key),
        }
        let (Some(link), Some(session)) = (chat.link, chat.session.clone()) else {
            return;
        };
        let message = chat.queue.remove(0);
        let pictures = self.links.get(&link).is_some_and(|l| l.can.pictures);
        let blocks = message.blocks(&chat.folder, pictures);
        if blocks.is_empty() {
            chat.talk
                .note(tr!("This agent doesn’t support images."), true);
            return;
        }
        if chat.title.is_empty() {
            chat.title = words::line(&message.text, 80);
        }
        if chat.title.is_empty()
            && let Some(one) = message.with.first()
        {
            chat.title = words::line(&one.name(), 80);
        }
        let with = message.with.iter().map(|a| a.name()).collect();
        chat.talk.ask(message.text.trim().to_owned(), with);
        chat.sent = Some(message);
        chat.enter(State::Working);
        chat.is_stopping = false;
        chat.time = seconds();
        let params = json!({"sessionId": session, "prompt": blocks});
        self.request(link, "session/prompt", params, Wanted::Prompt(key));
    }

    /// Have it stop what it does. What waits to be sent goes back to where it was written.
    pub fn stop(&mut self, key: u64) {
        let Some(chat) = self.chats.get_mut(&key) else {
            return;
        };
        let waiting: Vec<Message> = std::mem::take(&mut chat.queue);
        let link = chat.link;
        match chat.state {
            State::Working => {
                chat.is_stopping = true;
                let session = chat.session.clone();
                if let Some(link) = link.and_then(|l| self.links.get(&l)) {
                    let params = json!({"sessionId": session});
                    link.connection.notify("session/cancel", params);
                }
                self.cancel_asks(|ask| ask.session == Some(key));
            }
            State::Starting => {
                chat.state = State::Asleep;
                chat.link = None;
                if chat.talk.is_loading {
                    // Only a part of it is there, so it is loaded again the next time.
                    chat.talk.clear();
                }
                self.tidy_links();
            }
            _ => {}
        }
        if !waiting.is_empty() {
            self.notice(Notice::Returned(key, waiting));
        }
    }

    /// End agents that nobody needs any more.
    pub fn tidy_links(&mut self) {
        let is_used = |number: &u64| self.chats.values().any(|c| c.link == Some(*number));
        let is_signing_in = |n: &u64| self.login.as_ref().is_some_and(|l| l.link == *n);
        let is_asked = |l: &Link| {
            let is_next = self
                .wants_earlier
                .as_ref()
                .is_some_and(|(a, _)| *a == l.agent);
            is_next || l.waiting.values().any(|w| matches!(w, Wanted::Earlier(..)))
        };
        let gone = self
            .links
            .iter()
            .filter(|(number, link)| !is_used(number) && !is_signing_in(number) && !is_asked(link));
        for number in gone.map(|(n, _)| *n).collect::<Vec<_>>() {
            self.links.remove(&number);
            self.asks.retain(|a| a.connection != number);
        }
    }

    /// Forget a session here. The agent still has it.
    pub fn let_go(&mut self, key: u64) {
        self.cancel_asks(|ask| ask.session == Some(key));
        self.terminals.retain(|_, t| t.chat != key);
        let Some(chat) = self.chats.remove(&key) else {
            return;
        };
        if let Some(link) = chat.link.and_then(|l| self.links.get_mut(&l))
            && let Some(session) = chat.session
        {
            let params = json!({"sessionId": session});
            if chat.state == State::Working {
                link.connection.notify("session/cancel", params.clone());
            }
            if link.can.closes {
                // Nobody waits for the answer.
                link.connection.request("session/close", params);
            }
        }
        self.tidy_links();
    }

    // What they say

    pub fn agent_event(&mut self, link: u64, event: Event) {
        match event {
            Event::Message(rpc::Message::Answer { id, result }) => {
                let wanted = self.links.get_mut(&link);
                let wanted = wanted.and_then(|l| l.waiting.remove(&id.as_u64()?));
                if let Some(wanted) = wanted {
                    self.answered(link, wanted, result);
                }
            }
            Event::Message(rpc::Message::Notice { method, params }) => {
                if method == "session/update" {
                    self.update(link, &params);
                }
            }
            Event::Message(rpc::Message::Request { id, method, params }) => {
                self.asked_by(link, id, &method, &params);
            }
            Event::Ended(why) => self.ended(link, &why),
        }
    }

    fn ended(&mut self, link: u64, why: &str) {
        let Some(old) = self.links.remove(&link) else {
            return;
        };
        if self
            .wants_earlier
            .take_if(|(a, _)| *a == old.agent)
            .is_some()
        {
            self.say(tr!("Earlier sessions can’t be listed"), why);
        }
        self.asks.retain(|a| a.connection != link);
        let chats = self.chats.iter().filter(|(_, c)| c.link == Some(link));
        let its: Vec<u64> = chats.map(|(key, _)| *key).collect();
        self.cancel_asks(|a| a.session.is_some_and(|key| its.contains(&key)));
        self.terminals
            .retain(|_, t| t.link != link || t.exit.is_some());
        let why = words::reveal(why);
        let mut failed = Vec::new();
        for (key, chat) in &mut self.chats {
            if chat.link == Some(link) {
                failed.extend((chat.state != State::Ready).then_some(*key));
                chat.link = None;
                chat.talk.end();
                chat.sent = None;
                chat.state = State::Broken(why.clone());
                chat.is_unread = true;
            }
        }
        for key in failed {
            self.announce(
                "done",
                key,
                |agent| tr!("{agent} stopped working", agent),
                &words::line(&why, 200),
            );
        }
        if self.login.as_ref().is_some_and(|l| l.link == link) {
            self.login_failed(why);
        }
    }

    fn chat_of(&self, link: u64, session: &Value) -> Option<u64> {
        let session = session.as_str()?;
        let is_it = |c: &Chat| c.link == Some(link) && c.session.as_deref() == Some(session);
        self.chats
            .iter()
            .find(|(_, c)| is_it(c))
            .map(|(key, _)| *key)
    }

    fn update(&mut self, link: u64, params: &Value) {
        let session = &params["sessionId"];
        let Some(key) = self.chat_of(link, session) else {
            // It can be about one that we only get to know in a moment.
            if let (Some(link), Some(session)) = (self.links.get_mut(&link), session.as_str())
                && link.early.len() < MOST_EARLY
            {
                link.early
                    .push((session.to_owned(), params["update"].clone()));
            }
            return;
        };
        if let Some(chat) = self.chats.get_mut(&key) {
            chat.talk.update(&params["update"]);
            if !chat.talk.title.is_empty() {
                chat.title = words::line(&chat.talk.title, 80);
            }
        }
    }

    fn begun(&mut self, link: u64, key: u64, result: &Value) {
        let Some(chat) = self.chats.get_mut(&key) else {
            return;
        };
        if let Some(session) = result["sessionId"].as_str() {
            chat.session = Some(session.to_owned());
        }
        chat.talk.begin(result);
        chat.live = Some(link);
        chat.state = State::Ready;
        let early = self
            .links
            .get_mut(&link)
            .map(|l| std::mem::take(&mut l.early));
        for (session, update) in early.unwrap_or_default() {
            self.update(link, &json!({"sessionId": session, "update": update}));
        }
        self.choose_again(key, BTreeSet::new());
    }

    /// Have a session use what was chosen for the last one with this agent, such as the model. Then it can begin.
    fn choose_again(&mut self, key: u64, mut done: BTreeSet<String>) {
        let Some((id, value)) = self.next_choice(key, &done) else {
            return self.pump(key);
        };
        done.insert(id.clone());
        self.set_option(key, &id, &value, Wanted::Choice(key, done));
    }

    fn answered(&mut self, link: u64, wanted: Wanted, result: Result<Value, Failure>) {
        if let Wanted::New(key) | Wanted::Load(key) | Wanted::Resume(key) = &wanted {
            let is_waiting = |c: &Chat| c.link == Some(link) && c.state == State::Starting;
            if !self.chats.get(key).is_some_and(is_waiting) {
                // It was stopped in the meantime.
                return;
            }
        }
        if let Err(e) = &result
            && e.code == rpc::NEEDS_LOGIN
            && self.needs_login(link, &wanted)
        {
            return;
        }
        match (wanted, result) {
            (Wanted::Begin, Ok(result)) => self.introduced(link, &result),
            (Wanted::Begin, Err(e)) => {
                self.ended(
                    link,
                    &tr!("The agent can’t be started: {error}", error = e.message),
                );
            }
            (Wanted::New(key) | Wanted::Load(key) | Wanted::Resume(key), Ok(result)) => {
                self.begun(link, key, &result);
            }
            (Wanted::New(key) | Wanted::Load(key) | Wanted::Resume(key), Err(e)) => {
                if let Some(chat) = self.chats.get_mut(&key) {
                    chat.talk.end();
                    chat.link = None;
                    chat.state = State::Broken(words::reveal(&e.message));
                }
                self.tidy_links();
            }
            (Wanted::Prompt(key), result) => self.finished(key, result),
            (Wanted::Mode(key, mode), Ok(_)) => {
                if let Some(chat) = self.chats.get_mut(&key) {
                    chat.talk.set_mode(&mode);
                }
            }
            (Wanted::Knob(key), Ok(result)) => {
                if let Some(chat) = self.chats.get_mut(&key) {
                    chat.talk.set_knobs(&result["configOptions"]);
                }
            }
            (Wanted::Choice(key, done), result) => {
                // If it can't be chosen any more, it stays as it is.
                if let (Ok(result), Some(chat)) = (result, self.chats.get_mut(&key)) {
                    chat.talk.set_knobs(&result["configOptions"]);
                }
                self.choose_again(key, done);
            }
            (Wanted::Mode(key, _) | Wanted::Knob(key), Err(e)) => {
                if let Some(chat) = self.chats.get_mut(&key) {
                    chat.talk.note(words::plain(&e.message), true);
                }
            }
            (Wanted::Earlier(folder, count), Ok(result)) => {
                self.earlier(link, folder, count, &result);
            }
            (Wanted::Earlier(..), Err(e)) => {
                self.say(tr!("Earlier sessions can’t be listed"), &e.message);
                self.tidy_links();
            }
            (Wanted::SignIn, Ok(_)) => self.signed_in(),
            (Wanted::SignIn, Err(e)) => {
                self.login_failed(words::reveal(&e.message));
            }
            (Wanted::SignOut, Ok(_)) => self.say(tr!("Signed out"), ""),
            (Wanted::SignOut, Err(e)) => self.say(tr!("Couldn’t sign out"), &e.message),
        }
    }

    /// Someone has to sign in first. Returns whether that is what is wrong for a session.
    fn needs_login(&mut self, link: u64, wanted: &Wanted) -> bool {
        let (Wanted::New(key) | Wanted::Load(key) | Wanted::Resume(key) | Wanted::Prompt(key)) =
            wanted
        else {
            return false;
        };
        let Some(chat) = self.chats.get_mut(key) else {
            return true;
        };
        if let Some(sent) = chat.sent.take() {
            // It is sent again afterwards.
            chat.queue.insert(0, sent);
            chat.talk.take_back();
        }
        chat.talk.end();
        chat.state = State::SignedOut;
        if self.is_shown(*key) && self.login.is_none() {
            self.sign_in(link);
        }
        self.announce(
            "done",
            *key,
            |agent| tr!("{agent} needs you to sign in", agent),
            "",
        );
        true
    }

    fn introduced(&mut self, link: u64, result: &Value) {
        let version = result["protocolVersion"].as_u64();
        if version != Some(VERSION) {
            let why = match version {
                Some(version) => tr!(
                    "The agent uses version {version} of the protocol, but this app only supports version {supported}.",
                    version,
                    supported = VERSION
                ),
                None => tr!(
                    "The agent uses an unknown version of the protocol, but this app only supports version {supported}.",
                    supported = VERSION
                ),
            };
            return self.ended(link, &why);
        }
        if let Some(link) = self.links.get_mut(&link) {
            link.is_ready = true;
            link.can = read_abilities(&result["agentCapabilities"]);
            link.methods = read_methods(&result["authMethods"]);
        }
        let is_waiting = |c: &Chat| c.link == Some(link) && c.state == State::Starting;
        let waiting = self.chats.iter().filter(|(_, c)| is_waiting(c));
        for key in waiting.map(|(k, _)| *k).collect::<Vec<_>>() {
            self.open_session(key);
        }
        let agent = self.links.get(&link).map(|l| l.agent.clone());
        let wanted = self
            .wants_earlier
            .take_if(|(a, _)| Some(&*a) == agent.as_ref());
        if let Some((agent, folder)) = wanted {
            self.list_earlier(&agent, folder);
        }
    }

    pub(crate) fn finished(&mut self, key: u64, result: Result<Value, Failure>) {
        self.cancel_asks(|ask| ask.session == Some(key));
        let is_seen = self.is_seen(key);
        let Some(chat) = self.chats.get_mut(&key) else {
            return;
        };
        chat.talk.end();
        chat.sent = None;
        chat.approved = None;
        chat.state = State::Ready;
        chat.time = seconds();
        chat.is_unread = !is_seen;
        let was_stopped = chat.is_stopping;
        let error = match &result {
            Err(e) if !was_stopped => Some(words::line(&words::reveal(&e.message), 200)),
            _ => None,
        };
        match result {
            Ok(result) => {
                let note = match result["stopReason"].as_str().unwrap_or_default() {
                    "max_tokens" => tr!("The agent reached its output limit"),
                    "max_turn_requests" => tr!("The agent reached its request limit"),
                    "refusal" => tr!("The agent declined to continue"),
                    // Translators: Someone has stopped the agent
                    "cancelled" => trc!("canceled", "Stopped"),
                    _ => "",
                };
                if !note.is_empty() {
                    chat.talk.note(note, false);
                }
            }
            // Translators: Someone has stopped the agent
            Err(_) if chat.is_stopping => chat.talk.note(trc!("canceled", "Stopped"), false),
            Err(e) => chat.talk.note(words::reveal(&e.message), true),
        }
        chat.is_stopping = false;
        let answer = chat.talk.last_answer().unwrap_or_default();
        let answer = words::line(&words::reveal(answer), 200);
        let is_over = chat.queue.is_empty();
        self.pump(key);
        match error {
            Some(why) => self.announce(
                "done",
                key,
                |agent| tr!("{agent} couldn’t finish", agent),
                &why,
            ),
            None if is_over && !was_stopped => {
                self.announce("done", key, |agent| tr!("{agent} is done", agent), &answer)
            }
            None => {}
        }
    }

    // Earlier sessions

    pub fn list_earlier(&mut self, agent: &str, folder: PathBuf) {
        let link = match self.connect(agent) {
            Ok(link) => link,
            Err(e) => return self.say(tr!("Earlier sessions can’t be listed"), &e),
        };
        let Some(found) = self.links.get(&link) else {
            return;
        };
        if !found.is_ready {
            self.wants_earlier = Some((agent.to_owned(), folder));
            return;
        }
        if !found.can.lists {
            self.say(
                tr!("Earlier sessions can’t be listed"),
                tr!("This agent doesn’t support it."),
            );
            return self.tidy_links();
        }
        let params = json!({"cwd": folder.to_string_lossy()});
        self.request(link, "session/list", params, Wanted::Earlier(folder, 0));
    }

    fn earlier(&mut self, link: u64, folder: PathBuf, count: usize, result: &Value) {
        let Some(agent) = self.links.get(&link).map(|l| l.agent.clone()) else {
            return;
        };
        let sessions = result["sessions"].as_array().into_iter().flatten();
        let mut count = count;
        for session in sessions {
            count += 1;
            let (Some(id), Some(cwd)) = (session["sessionId"].as_str(), session["cwd"].as_str())
            else {
                continue;
            };
            let time = session["updatedAt"].as_str().unwrap_or_default();
            let time = time.parse::<jiff::Timestamp>().map_or(0, |t| t.as_second());
            self.remember(Known {
                agent: agent.clone(),
                id: id.to_owned(),
                folder: cwd.into(),
                title: words::line(session["title"].as_str().unwrap_or_default(), 80),
                time,
                ..Known::default()
            });
        }
        match result["nextCursor"].as_str() {
            Some(cursor) if count < MOST_EARLIER => {
                let params = json!({"cursor": cursor, "cwd": folder.to_string_lossy()});
                self.request(link, "session/list", params, Wanted::Earlier(folder, count));
            }
            _ => {
                if count == 0 {
                    self.say(tr!("No earlier sessions"), "");
                }
                self.tidy_links();
            }
        }
    }

    // Signing in

    fn login_changed(&mut self) {
        self.logins += 1;
    }

    /// Show the ways to do that.
    pub fn sign_in(&mut self, link: u64) {
        if !self.links.contains_key(&link) {
            return;
        }
        self.login = Some(SignIn {
            link,
            error: String::new(),
            is_waiting: false,
            terminal: None,
        });
        self.login_changed();
    }

    /// It didn't work. The ways are shown again, with why.
    fn login_failed(&mut self, why: String) {
        if let Some(login) = &mut self.login {
            login.error = why;
            login.is_waiting = false;
            login.terminal = None;
            self.login_changed();
        }
    }

    pub fn sign_in_with(&mut self, number: u64, at: usize) {
        let (Some(link), Some(login)) = (self.links.get(&number), &mut self.login) else {
            return;
        };
        let Some(method) = link.methods.get(at).filter(|_| login.link == number) else {
            return;
        };
        let Some((words, variables)) = method.terminal.clone() else {
            login.error.clear();
            login.is_waiting = true;
            let params = json!({"methodId": method.id});
            self.request(number, "authenticate", params, Wanted::SignIn);
            return self.login_changed();
        };
        let mut launch = link.launch.clone();
        launch.words.extend(words);
        launch.variables.extend(variables);
        let tell = self.tell.clone();
        let tell = move |output| tell(Happening::SignIn(number, output));
        match Pty::start(&launch, pty::SIZE, tell) {
            Ok(pty) => {
                login.terminal = Some(LoginTerminal {
                    command: asks::command_of(&launch),
                    pty,
                    tail: Tail::new(None),
                    pending: Vec::new(),
                    held: 0,
                });
                self.login_changed();
            }
            Err(e) => self.login_failed(e.to_string()),
        }
    }

    /// Someone doesn't want to, or is done.
    pub fn no_sign_in(&mut self) {
        let Some(login) = self.login.take() else {
            return;
        };
        self.login_changed();
        let number = login.link;
        self.cancel_asks(|ask| ask.connection == number && ask.session.is_none());
        if let Some(link) = self.links.get_mut(&number) {
            let waiting = link.waiting.iter().find(|(_, w)| **w == Wanted::SignIn);
            if let Some(id) = waiting.map(|(id, _)| *id) {
                link.waiting.remove(&id);
                let params = json!({"requestId": id});
                link.connection.notify("$/cancel_request", params);
            }
        }
        self.tidy_links();
    }

    pub fn type_for_login(&mut self, data: Vec<u8>) {
        if let Some(terminal) = self.login.as_ref().and_then(|l| l.terminal.as_ref()) {
            terminal.pty.write(data);
        }
    }

    pub fn resize(&mut self, number: Option<u64>, cols: u16, rows: u16) {
        let pty = match number {
            Some(number) => self.terminals.get(&number).and_then(|t| t.pty.as_ref()),
            None => {
                let terminal = self.login.as_ref().and_then(|l| l.terminal.as_ref());
                terminal.map(|t| &t.pty)
            }
        };
        if let Some(pty) = pty {
            pty.resize(cols.clamp(1, 1000), rows.clamp(1, 1000));
        }
    }

    /// What the terminal for it shows, and its end
    pub fn sign_in_output(&mut self, number: u64, output: Output) {
        let login = self.login.as_mut().filter(|l| l.link == number);
        let Some(terminal) = login.and_then(|l| l.terminal.as_mut()) else {
            return;
        };
        match output {
            Output::Data(data) => {
                terminal.held += data.len();
                terminal.tail.push(&data);
                terminal.pending.extend(data);
                if let Some(more @ 1..) = terminal.pending.len().checked_sub(pty::MOST_KEPT) {
                    terminal.pending.drain(..more);
                }
            }
            Output::Ended(exit) if exit.code == Some(0) => {
                // It only looks at who is signed in when it starts.
                let sessions = self.chats.values_mut().filter(|c| c.link == Some(number));
                for chat in sessions {
                    chat.link = None;
                    if chat.state == State::Working {
                        chat.talk.end();
                        chat.talk.note(tr!("The agent was restarted"), false);
                    }
                    if chat.state != State::SignedOut {
                        chat.state = State::Asleep;
                    }
                }
                self.links.remove(&number);
                self.asks.retain(|a| a.connection != number);
                self.signed_in();
            }
            Output::Ended(_) => {
                self.login_failed(tr!("Signing in failed or was canceled").to_owned())
            }
        }
    }

    fn signed_in(&mut self) {
        if self.login.take().is_some() {
            self.login_changed();
        }
        self.retry();
    }

    /// Those that waited for someone to sign in can go on.
    fn retry(&mut self) {
        let waiting = self
            .chats
            .iter()
            .filter(|(_, c)| c.state == State::SignedOut);
        for key in waiting.map(|(k, _)| *k).collect::<Vec<_>>() {
            self.begin(key);
        }
    }

    pub fn sign_out(&mut self, link: u64) {
        self.request(link, "logout", json!({}), Wanted::SignOut);
    }

    // Options

    /// Choose an option, or the mode if there is no ID.
    pub fn set_knob(&mut self, key: u64, id: Option<&str>, value: &Setting) {
        if let Some(id) = id {
            self.keep_choice(key, id, value);
            return self.set_option(key, id, value, Wanted::Knob(key));
        }
        let Some(chat) = self.chats.get(&key) else {
            return;
        };
        if let (Some(link), Setting::One { value, .. }) = (chat.link, value) {
            let params = json!({"sessionId": chat.session, "modeId": value});
            let wanted = Wanted::Mode(key, value.clone());
            self.request(link, "session/set_mode", params, wanted);
        }
    }

    fn set_option(&mut self, key: u64, id: &str, value: &Setting, wanted: Wanted) {
        let Some(chat) = self.chats.get(&key) else {
            return;
        };
        let Some(link) = chat.link else {
            return;
        };
        let mut params = json!({"sessionId": chat.session, "configId": id});
        match value {
            Setting::One { value, .. } => params["value"] = json!(value),
            Setting::Flag(on) => {
                params["type"] = json!("boolean");
                params["value"] = json!(on);
            }
        }
        self.request(link, "session/set_config_option", params, wanted);
    }

    // What they want

    fn asked_by(&mut self, link: u64, id: Value, method: &str, params: &Value) {
        let session = self.chat_of(link, &params["sessionId"]);
        let result = match (method, session) {
            ("elicitation/create", _) => self.elicit(link, session, &id, params),
            ("session/request_permission", Some(key)) => self.may_it(link, key, &id, params),
            ("fs/read_text_file", Some(key)) => self.read_for(link, key, &id, params),
            ("fs/write_text_file", Some(key)) => self.write_for(link, key, &id, params),
            ("terminal/create", Some(key)) => self.run_for(link, key, &id, params),
            (method, Some(key)) if method.starts_with("terminal/") => {
                self.terminal_for(key, &id, &method["terminal/".len()..], params)
            }
            (method, None) if method.starts_with("session/") || method.starts_with("fs/") => {
                Err(Failure::new(rpc::NO_SUCH_THING, "There is no such session"))
            }
            _ => Err(Failure::new(rpc::NOT_FOUND, "Method not found")),
        };
        match result {
            // Someone has to answer first.
            Ok(None) => {}
            Ok(Some(result)) => self.reply(link, &id, Ok(result)),
            Err(e) => self.reply(link, &id, Err(e)),
        }
    }

    /// Returns its number.
    pub(crate) fn put_ask(
        &mut self,
        connection: u64,
        session: Option<u64>,
        request: &Value,
        about: About,
    ) -> u64 {
        let id = self.number();
        let ask = Ask {
            id,
            connection,
            session,
            request: request.clone(),
            about,
        };
        let summary = ask.summary();
        self.asks.push(ask);
        match session {
            Some(key) => self.announce(
                "asks",
                key,
                |agent| tr!("{agent} is waiting for your answer", agent),
                &summary,
            ),
            None if self.login.is_none() => self.sign_in(connection),
            None => {}
        }
        id
    }

    fn may_it(&mut self, link: u64, key: u64, id: &Value, params: &Value) -> Answer {
        let choices = asks::choices(&params["options"]);
        if choices.is_empty() {
            return Err(wrong("There is nothing to choose from"));
        }
        let Some(chat) = self.chats.get_mut(&key) else {
            return Err(wrong("There is no such session"));
        };
        if chat.is_stopping {
            return Ok(Some(json!({"outcome": {"outcome": "cancelled"}})));
        }
        let call = &params["toolCall"];
        let mut update = call.clone();
        if let Some(update) = update.as_object_mut() {
            update.insert("sessionUpdate".to_owned(), json!("tool_call_update"));
        }
        chat.talk.update(&update);
        // What was said about it before belongs to it, too.
        let known = call["toolCallId"]
            .as_str()
            .and_then(|id| chat.talk.tool(id));
        let tool = known.cloned().unwrap_or_else(|| Tool::read(call));
        // It asks by itself before it does something, so nobody has to answer twice.
        let once = choices.iter().find(|c| c.kind == asks::Kind::Allow);
        if let Some(once) = once.filter(|_| self.is_own_tool(key, &tool.name)) {
            let outcome = json!({"outcome": "selected", "optionId": once.id});
            return Ok(Some(json!({ "outcome": outcome })));
        }
        let about = About::Tool {
            tool: Box::new(tool),
            choices,
        };
        self.put_ask(link, Some(key), id, about);
        Ok(None)
    }

    /// Whether someone has said "always" for something like that
    pub(crate) fn is_allowed(&self, key: u64, about: &About) -> bool {
        match about {
            About::Access { access, .. } => return self.has_access(key, access),
            About::Change { deed, .. } => {
                return deed.access().is_some_and(|a| self.has_access(key, &a));
            }
            _ => {}
        }
        let rule = asks::rule(about);
        let chat = self.chats.get(&key);
        chat.zip(rule)
            .is_some_and(|(chat, rule)| chat.rules.contains(&rule))
    }

    fn place(&self, key: u64, params: &Value) -> Result<Place, Failure> {
        let path = params["path"]
            .as_str()
            .ok_or_else(|| wrong("There is no path"))?;
        let chat = self
            .chats
            .get(&key)
            .ok_or_else(|| wrong("There is no such session"))?;
        paths::place(&chat.folder, Path::new(path)).map_err(|e| trouble(&e))
    }

    fn read_for(&mut self, link: u64, key: u64, id: &Value, params: &Value) -> Answer {
        let place = self.place(key, params)?;
        let is_outside = matches!(place, Place::Outside(_));
        let about = About::Read {
            path: place.path().to_owned(),
            line: params["line"].as_u64(),
            limit: params["limit"].as_u64(),
        };
        if is_outside && !self.is_allowed(key, &about) {
            self.put_ask(link, Some(key), id, about);
            return Ok(None);
        }
        self.perform(link, key, &about).map(Some)
    }

    fn write_for(&mut self, link: u64, key: u64, id: &Value, params: &Value) -> Answer {
        let place = self.place(key, params)?;
        let text = params["content"]
            .as_str()
            .ok_or_else(|| wrong("There is no content"))?;
        let path = place.path().to_owned();
        let is_inside = matches!(place, Place::Inside(_));
        let about = About::Write {
            old: (!is_inside)
                .then(|| paths::read(&path, None, None).ok())
                .flatten(),
            path,
            text: text.to_owned(),
            is_rule: matches!(place, Place::Rule(_)),
        };
        if !is_inside && !self.is_allowed(key, &about) {
            self.put_ask(link, Some(key), id, about);
            return Ok(None);
        }
        self.perform(link, key, &about).map(Some)
    }

    fn run_for(&mut self, link: u64, key: u64, id: &Value, params: &Value) -> Answer {
        let command = params["command"].as_str().filter(|c| !c.trim().is_empty());
        let command = command.ok_or_else(|| wrong("There is no command"))?;
        let args = params["args"].as_array().into_iter().flatten();
        let args: Vec<String> = args.filter_map(|a| Some(a.as_str()?.to_owned())).collect();
        let said = match args.is_empty() {
            true => command.to_owned(),
            false => words::command(command, &args),
        };
        // Some say all of it in one line, as in a shell.
        let is_line = args.is_empty() && command.contains(char::is_whitespace);
        let (program, args) = match is_line {
            true => ("/bin/sh", vec!["-c".to_owned(), command.to_owned()]),
            false => (command, args),
        };
        let variables = params["env"].as_array().into_iter().flatten();
        let variable = |v: &Value| {
            Some((
                v["name"].as_str()?.to_owned(),
                v["value"].as_str()?.to_owned(),
            ))
        };
        let variables: Vec<_> = variables.filter_map(variable).collect();
        let chat = self
            .chats
            .get_mut(&key)
            .ok_or_else(|| wrong("There is no such session"))?;
        let folder = params["cwd"]
            .as_str()
            .map_or(chat.folder.clone(), PathBuf::from);
        let folder = paths::resolve(&folder).map_err(|e| trouble(&e))?;
        let is_inside = paths::resolve(&chat.folder).is_ok_and(|own| folder.starts_with(own));
        // Someone has just allowed exactly this, which then counts once.
        let was_approved = is_inside
            && variables.is_empty()
            && chat.approved.take_if(|a| a.trim() == said.trim()).is_some();
        let about = About::Run {
            launch: Box::new(Launch {
                program: program.into(),
                words: args,
                variables,
                folder: Some(folder),
            }),
            limit: params["outputByteLimit"].as_u64(),
        };
        if !was_approved && !self.is_allowed(key, &about) {
            self.put_ask(link, Some(key), id, about);
            return Ok(None);
        }
        self.perform(link, key, &about).map(Some)
    }

    /// Do what is allowed, and return the answer for the agent.
    fn perform(&mut self, link: u64, key: u64, about: &About) -> Result<Value, Failure> {
        // While someone was thinking, it may have become a link to something else.
        let check = |path: &Path| match paths::resolve(path) {
            Ok(now) if now == path => Ok(()),
            Ok(_) => Err(Failure::new(rpc::FAILED, "The file has changed its place")),
            Err(e) => Err(trouble(&e)),
        };
        match about {
            About::Read { path, line, limit } => {
                check(path)?;
                let text = paths::read(path, *line, *limit).map_err(|e| trouble(&e))?;
                Ok(json!({ "content": text }))
            }
            About::Write { path, text, .. } => {
                check(path)?;
                paths::write(path, text).map_err(|e| trouble(&e))?;
                Ok(json!({}))
            }
            About::Run { launch, limit } => {
                let number = self.number();
                let tell = self.tell.clone();
                let tell = move |output| tell(Happening::Output(number, output));
                let pty = Pty::start(launch, pty::SIZE, tell).map_err(|e| trouble(&e))?;
                let terminal = Terminal {
                    link,
                    chat: key,
                    command: asks::command_of(launch),
                    pty: Some(pty),
                    tail: Tail::new(*limit),
                    total: 0,
                    exit: None,
                    waiting: Vec::new(),
                    held: 0,
                    is_released: false,
                };
                self.terminals.insert(number, terminal);
                Ok(json!({"terminalId": format!("t{number}")}))
            }
            _ => Err(wrong("That can’t be done")),
        }
    }

    fn terminal_for(&mut self, key: u64, id: &Value, what: &str, params: &Value) -> Answer {
        let number = params["terminalId"].as_str().and_then(terminal_number);
        let terminal = number.and_then(|n| self.terminals.get_mut(&n));
        let Some(terminal) = terminal.filter(|t| t.chat == key) else {
            return Err(Failure::new(
                rpc::NO_SUCH_THING,
                "There is no such terminal",
            ));
        };
        match what {
            "output" => {
                let (text, is_cut) = terminal.tail.text();
                let mut answer = json!({"output": text, "truncated": is_cut});
                if terminal.exit.is_some() {
                    answer["exitStatus"] = terminal.exit_status();
                }
                Ok(Some(answer))
            }
            "wait_for_exit" => {
                if terminal.exit.is_some() {
                    return Ok(Some(terminal.exit_status()));
                }
                terminal.waiting.push(id.clone());
                Ok(None)
            }
            "kill" => {
                if let Some(pty) = &terminal.pty {
                    pty.kill();
                }
                Ok(Some(json!({})))
            }
            "release" => {
                // What it has written can still be seen.
                if let Some(pty) = &terminal.pty {
                    pty.kill();
                }
                terminal.is_released = true;
                if terminal.exit.is_some() {
                    terminal.pty = None;
                }
                Ok(Some(json!({})))
            }
            _ => Err(Failure::new(rpc::NOT_FOUND, "Method not found")),
        }
    }

    /// What a command of an agent has written, and its end
    pub fn output(&mut self, number: u64, output: Output) {
        let Some(terminal) = self.terminals.get_mut(&number) else {
            return;
        };
        match output {
            Output::Data(data) => {
                terminal.held += data.len();
                terminal.total += data.len() as u64;
                terminal.tail.push(&data);
            }
            Output::Ended(exit) => {
                terminal.exit = Some(exit);
                if terminal.is_released {
                    terminal.pty = None;
                }
                let status = terminal.exit_status();
                let waiting = std::mem::take(&mut terminal.waiting);
                let (link, chat) = (terminal.link, terminal.chat);
                for id in waiting {
                    self.reply(link, &id, Ok(status.clone()));
                }
                if let Some(chat) = self.chats.get_mut(&chat) {
                    chat.talk.touch(&format!("t{number}"));
                }
            }
        }
    }

    fn elicit(&mut self, link: u64, session: Option<u64>, id: &Value, params: &Value) -> Answer {
        let message = words::plain(params["message"].as_str().unwrap_or_default());
        let about = match params["mode"].as_str() {
            Some("url") => {
                let address = params["url"].as_str().unwrap_or_default();
                if !is_website(address) {
                    return Err(wrong("This address can’t be opened"));
                }
                About::Website {
                    message,
                    address: address.to_owned(),
                }
            }
            Some("form") | None => {
                let fields = asks::fields(&params["requestedSchema"]);
                let fields = fields.ok_or_else(|| wrong("There are fields of unknown types"))?;
                About::Form { message, fields }
            }
            Some(_) => return Err(wrong("Unknown mode")),
        };
        self.put_ask(link, session, id, about);
        Ok(None)
    }

    // Answers of the person

    pub fn cancel_asks(&mut self, is_it: impl Fn(&Ask) -> bool) {
        let all = std::mem::take(&mut self.asks).into_iter();
        let (gone, left): (Vec<Ask>, Vec<Ask>) = all.partition(is_it);
        self.asks = left;
        for ask in gone {
            self.settle(&ask, ask.cancelled());
        }
    }

    /// Give an answer to whoever has asked.
    fn settle(&mut self, ask: &Ask, result: Result<Value, Failure>) {
        match ask.connection {
            TOOLS => self.orders.push(Order::Decided(ask.id, result.is_ok())),
            link => self.reply(link, &ask.request, result),
        }
    }

    /// Someone has pressed one of the buttons of what was asked, after they have entered something above them.
    pub fn answer(&mut self, id: u64, choice: usize, entered: Vec<Entered>) {
        let Some(at) = self.asks.iter().position(|a| a.id == id) else {
            return;
        };
        if let About::Form { fields, .. } = &mut self.asks[at].about {
            for (field, entered) in fields.iter_mut().zip(entered) {
                field.entered = entered;
            }
        }
        let refused = || Failure::new(rpc::FAILED, "The user doesn’t allow this");
        let ask = self.asks[at].clone();
        let chat = ask.session.and_then(|key| self.chats.get_mut(&key));
        let result = match (&ask.about, choice) {
            (About::Tool { tool, choices }, choice) => {
                let Some(choice) = choices.get(choice) else {
                    return;
                };
                if let Some(chat) = chat {
                    let is_yes = matches!(choice.kind, asks::Kind::Allow | asks::Kind::AllowAlways);
                    chat.approved = tool.command().filter(|_| is_yes);
                }
                Ok(json!({"outcome": {"outcome": "selected", "optionId": choice.id}}))
            }
            (About::Form { fields, .. }, 0) => match asks::content(fields) {
                Ok(content) => Ok(content),
                // Whoever shows it says so.
                Err(_) => return,
            },
            // Whoever shows it opens it.
            (About::Website { .. }, 0) => Ok(json!({"action": "accept"})),
            (About::Form { .. } | About::Website { .. }, _) => Ok(json!({"action": "decline"})),
            (About::Access { access, .. }, 0 | 1) => match (choice, access.wider()) {
                (1, None) => Err(refused()),
                (_, wider) => {
                    if let Some(chat) = chat {
                        let wider = wider.filter(|_| choice == 1);
                        let access = wider.unwrap_or_else(|| access.clone());
                        chat.grants.push(Grant { access });
                    }
                    Ok(Value::Null)
                }
            },
            (About::Change { deed, .. }, 0 | 1) => {
                let always = deed.access().filter(|_| choice == 1);
                match (choice, always) {
                    (1, None) => Err(refused()),
                    (_, always) => {
                        if let (Some(chat), Some(access)) = (chat, always) {
                            chat.grants.push(Grant { access });
                        }
                        Ok(Value::Null)
                    }
                }
            }
            (about, 0 | 1) => {
                if let (1, Some(chat), Some(rule)) = (choice, chat, ask.rule()) {
                    chat.rules.insert(rule);
                }
                match ask.session {
                    Some(key) => self.perform(ask.connection, key, about),
                    None => Err(refused()),
                }
            }
            _ => Err(refused()),
        };
        self.asks.remove(at);
        self.settle(&ask, result);
        self.allow_others();
    }

    /// Those that wait for the same are answered, too, if it is always allowed.
    fn allow_others(&mut self) {
        let is_fine = |a: &Ask| a.session.is_some_and(|key| self.is_allowed(key, &a.about));
        let fine: Vec<Ask> = self.asks.iter().filter(|a| is_fine(a)).cloned().collect();
        for ask in fine {
            self.asks.retain(|a| a.id != ask.id);
            let result = match (ask.connection, ask.session) {
                (TOOLS, _) => Ok(Value::Null),
                (link, Some(key)) => self.perform(link, key, &ask.about),
                (_, None) => continue,
            };
            self.settle(&ask, result);
        }
    }
}

/// The number of a terminal that an agent knows by this name
pub fn terminal_number(id: &str) -> Option<u64> {
    id.strip_prefix('t')?.parse().ok()
}

/// Whether it can be opened in the browser. Others could start programs.
pub fn is_website(address: &str) -> bool {
    let start = address.split_once("://").map(|(s, _)| s.to_lowercase());
    matches!(start.as_deref(), Some("http" | "https"))
}

/// The answer to a request, or `None` if it comes later
type Answer = Result<Option<Value>, Failure>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signing_in() {
        let methods = read_methods(&json!([
            {"id": "a", "name": "Account", "description": "In the browser"},
            {"id": "t", "name": "Terminal", "type": "terminal", "args": ["login"],
             "env": {"MODE": "x"}},
            {"id": "bad", "name": "Bad", "type": "terminal", "env": {"LD_PRELOAD": "/x"}},
            {"name": "without an ID"},
        ]));
        let ids: Vec<_> = methods.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["a", "t"]);
        let terminal = (vec!["login".into()], vec![("MODE".into(), "x".into())]);
        assert_eq!(methods[1].terminal, Some(terminal));
    }

    #[test]
    fn abilities() {
        let can = read_abilities(&json!({
            "loadSession": true,
            "promptCapabilities": {"image": false},
            "sessionCapabilities": {"list": {}, "resume": null},
        }));
        assert!(can.loads && can.lists && !can.resumes && !can.pictures && !can.closes);
    }
}
