//! What goes on with agents, whether anyone looks or not: which run, what was said in each session, and what
//! waits for an answer. It also decides what they get, see “What is allowed” in `AGENTS-APP.md`: nothing is
//! allowed because nobody is there.
//!
//! `byo-assistant` has one of these. Those who show it say what they want in a [`Wish`], and ask for [`News`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::tr;
use serde_json::Value;

use crate::agents::{self, Agent};
use crate::asks::Ask;
use crate::compose::Message;
use crate::link::{Link, SignIn, Terminal};
use crate::news::{ChatNews, Head, Login, News, Notice, State, TerminalNews, Wish};
use crate::pty::Output;
use crate::rpc;
use crate::session::{Setting, Talk};
use crate::store::{Chosen, Known, Store};
use crate::tools::{Change, Grant, Order, Servers};
use crate::words;

const APP: &str = "org.byo.Agents";
/// The app that shows sessions, for `byo-apps`
const APPLICATION: &str = "apps:byo-agents";

/// What is over sooner isn't worth a `task`.
const MOMENT: Duration = Duration::from_secs(2);

/// How long it can take until something is saved
const SAVED: Duration = Duration::from_secs(3);

/// About how many bytes of a conversation are told at once
const PART: usize = 4 << 20;

/// So many commands that have ended can still be seen.
const MOST_TERMINALS: usize = 100;

const MOST_NOTICES: usize = 50;

/// Options that are chosen again for a new session. Never the mode: it can say that an agent may do everything.
const KEPT: [&str; 4] = ["model", "model_config", "speed", "thought_level"];

/// Something that comes from a thread
pub enum Happening {
    Agent(u64, rpc::Event),
    /// Of a command that runs for an agent
    Output(u64, Output),
    /// Of the terminal for signing in
    SignIn(u64, Output),
}

/// How threads say it. It returns whether anyone still listens.
pub type Tell = Arc<dyn Fn(Happening) -> bool + Send + Sync>;

/// A session
pub(crate) struct Chat {
    pub agent: String,
    pub folder: PathBuf,
    /// Its name at the agent
    pub session: Option<String>,
    pub link: Option<u64>,
    /// The link that it was opened with
    pub live: Option<u64>,
    pub state: State,
    /// Since when it does what it does, also in milliseconds since 1970
    pub since: Instant,
    pub since_time: i64,
    pub talk: Talk,
    pub title: String,
    /// When something was last said, in seconds since 1970
    pub time: i64,
    pub is_unread: bool,
    pub is_stopping: bool,
    pub draft: String,
    pub queue: Vec<Message>,
    pub sent: Option<Message>,
    /// What is always allowed in this session
    pub rules: BTreeSet<String>,
    /// A command that someone has just allowed
    pub approved: Option<String>,
    /// What our tools know it by, and may do for it, have changed and drawn
    pub token: String,
    /// The end of the names of our servers in it, see `Engine::servers_for`
    pub mark: String,
    pub grants: Vec<Grant>,
    pub changes: Vec<Change>,
    pub has_drawings: bool,
}

fn milliseconds() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

pub(crate) fn seconds() -> i64 {
    jiff::Timestamp::now().as_second()
}

impl Chat {
    pub(crate) fn new(agent: String, folder: PathBuf, session: Option<String>) -> Self {
        Self {
            agent,
            folder,
            session,
            link: None,
            live: None,
            state: State::Asleep,
            since: Instant::now(),
            since_time: milliseconds(),
            talk: Talk::default(),
            title: String::new(),
            time: seconds(),
            is_unread: false,
            is_stopping: false,
            draft: String::new(),
            queue: Vec::new(),
            sent: None,
            rules: BTreeSet::new(),
            approved: None,
            token: String::new(),
            mark: String::new(),
            grants: Vec::new(),
            changes: Vec::new(),
            has_drawings: false,
        }
    }

    /// It begins to do something.
    pub fn enter(&mut self, state: State) {
        self.state = state;
        self.since = Instant::now();
        self.since_time = milliseconds();
    }

    fn name(&self) -> &str {
        match self.title.is_empty() {
            true => tr!("New Session"),
            false => &self.title,
        }
    }

    fn head(&self) -> Head {
        Head {
            agent: self.agent.clone(),
            folder: self.folder.clone(),
            session: self.session.clone(),
            link: self.link,
            state: self.state.clone(),
            since: self.since_time,
            title: self.title.clone(),
            time: self.time,
            is_unread: self.is_unread,
            is_stopping: self.is_stopping,
            queue: self.queue.iter().map(|m| m.text.clone()).collect(),
            draft: self.draft.clone(),
            plans: self.talk.plans.clone(),
            offers: self.talk.offers.clone(),
            knobs: self.talk.knobs.clone(),
            usage: self.talk.usage.clone(),
            grants: self.grants.clone(),
            changes: self.changes.clone(),
            has_drawings: self.has_drawings,
        }
    }
}

/// What the one who asks for news knows already
#[derive(Default)]
struct Told {
    /// The number of the last news
    number: u64,
    chats: BTreeMap<u64, ToldChat>,
    links: Option<BTreeMap<u64, crate::news::Link>>,
    asks: Option<Vec<Ask>>,
    agents: Option<Vec<Agent>>,
    /// How often the way to sign in has changed
    login: Option<u64>,
    /// By their numbers: how much of what they wrote, and whether they have ended
    terminals: BTreeMap<u64, (u64, bool)>,
}

#[derive(Default)]
struct ToldChat {
    head: Option<Head>,
    version: u64,
    cuts: u64,
}

pub struct Engine {
    pub(crate) out: SharedOut,
    pub(crate) tell: Tell,
    store: Store,
    pub(crate) agents: Vec<Agent>,
    pub(crate) links: BTreeMap<u64, Link>,
    pub(crate) chats: BTreeMap<u64, Chat>,
    pub(crate) asks: Vec<Ask>,
    pub(crate) terminals: BTreeMap<u64, Terminal>,
    last: u64,
    pub(crate) login: Option<SignIn>,
    /// Another one after each change of that
    pub(crate) logins: u64,
    /// An agent has to start before it can be asked for its earlier sessions.
    pub(crate) wants_earlier: Option<(String, PathBuf)>,
    /// The session that is shown, and whether its window is the active one
    shown: Option<u64>,
    is_active: bool,
    /// Whether the app is there. Without it, agents with nothing to do end.
    is_watched: bool,
    /// Whether there are notifications
    notifies: bool,
    notices: Vec<Notice>,
    told: Told,
    /// What someone has chosen last for each agent
    chosen: Chosen,
    launches: u64,
    /// Sessions with a `task`, and with a notification
    tasks: BTreeMap<u64, Vec<Prop>>,
    notes: BTreeSet<(&'static str, u64)>,
    is_unsaved: bool,
    saved: Instant,
    /// What agents get to do something on this computer, and what people want of that
    pub(crate) servers: Option<Servers>,
    pub(crate) orders: Vec<Order>,
}

impl Engine {
    pub fn new(out: SharedOut, tell: Tell, folder: PathBuf, is_watched: bool) -> Self {
        let mut store = Store::new(folder);
        let known = store.sessions();
        let mut engine = Self {
            out,
            tell,
            agents: store.agents(),
            chosen: store.chosen(),
            store,
            links: BTreeMap::new(),
            chats: BTreeMap::new(),
            asks: Vec::new(),
            terminals: BTreeMap::new(),
            last: 0,
            login: None,
            logins: 0,
            wants_earlier: None,
            shown: None,
            is_active: false,
            is_watched,
            notifies: true,
            notices: Vec::new(),
            told: Told::default(),
            launches: 0,
            tasks: BTreeMap::new(),
            notes: BTreeSet::new(),
            is_unsaved: false,
            saved: Instant::now(),
            servers: None,
            orders: Vec::new(),
        };
        let mut stopped = Vec::new();
        for known in known {
            let was_working = known.is_working;
            let key = engine.remember(known);
            stopped.extend(key.filter(|_| was_working));
        }
        engine.were_stopped(&stopped);
        engine
    }

    /// The service has ended while they worked, and the agents with it. That isn't hidden.
    fn were_stopped(&mut self, keys: &[u64]) {
        for key in keys {
            if let Some(chat) = self.chats.get_mut(key) {
                let why = tr!("The agent was interrupted because the service it ran in ended.");
                chat.state = State::Broken(why.to_owned());
                chat.is_unread = true;
            }
            self.announce(
                "done",
                *key,
                |agent| tr!("{agent} was interrupted", agent),
                "",
            );
        }
        self.is_unsaved |= !keys.is_empty();
    }

    /// Never the same twice, also not after we have started again: what someone answers to something old must not
    /// count for something new.
    pub(crate) fn number(&mut self) -> u64 {
        let now = u64::try_from(milliseconds()).unwrap_or(0);
        self.last = now.max(self.last + 1);
        self.last
    }

    pub(crate) fn agent(&self, id: &str) -> Option<&Agent> {
        self.agents.iter().find(|a| a.id == id)
    }

    /// All that are known, with those that someone has added
    pub fn agents(&self) -> &[Agent] {
        &self.agents
    }

    fn agent_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.agent(id).map_or(id, |a| &a.name)
    }

    /// Whether someone looks at it
    pub(crate) fn is_seen(&self, key: u64) -> bool {
        self.is_active && self.shown == Some(key)
    }

    pub(crate) fn is_shown(&self, key: u64) -> bool {
        self.shown == Some(key)
    }

    pub fn is_busy(&self) -> bool {
        let is_it = |c: &Chat| matches!(c.state, State::Working | State::Starting);
        self.chats.values().any(is_it)
    }

    /// For how many something goes on
    pub fn working(&self) -> usize {
        let is_it = |c: &&Chat| c.state == State::Working;
        self.chats.values().filter(is_it).count()
    }

    pub fn set_notifies(&mut self, notifies: bool) {
        self.notifies = notifies;
    }

    /// Whether the app is there. What nobody looks at any more can end once it is done.
    pub fn set_watched(&mut self, is_watched: bool) {
        self.is_watched = is_watched;
        if !is_watched {
            self.shown = None;
            self.is_active = false;
            self.no_sign_in();
        }
    }

    pub(crate) fn notice(&mut self, notice: Notice) {
        if self.notices.len() < MOST_NOTICES {
            self.notices.push(notice);
        }
    }

    /// Something that isn't about a session
    pub(crate) fn say(&mut self, title: &str, body: &str) {
        let body = words::line(&words::reveal(body), 300);
        self.notice(Notice::Tell(title.to_owned(), body));
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    // -- Sessions ---------------------------------------------------------------

    /// One that there was, unless it is there already. Returns its number if it is new.
    pub(crate) fn remember(&mut self, known: Known) -> Option<u64> {
        let is_it = |c: &&mut Chat| c.agent == known.agent && c.session.as_ref() == Some(&known.id);
        if let Some(chat) = self.chats.values_mut().find(is_it) {
            if chat.title.is_empty() {
                chat.title = known.title;
            }
            return None;
        }
        let key = match known.key {
            0 => self.number(),
            key if self.chats.contains_key(&key) => self.number(),
            key => key,
        };
        let mut chat = Chat::new(known.agent, known.folder, Some(known.id));
        chat.title = known.title;
        chat.time = known.time;
        self.chats.insert(key, chat);
        Some(key)
    }

    pub fn wish(&mut self, wish: Wish) {
        self.is_unsaved = true;
        match wish {
            Wish::Make {
                key,
                agent,
                folder,
                session,
            } => {
                let new = || Chat::new(agent, folder, session);
                self.chats.entry(key).or_insert_with(new);
            }
            Wish::Begin(key) => self.begin(key),
            Wish::Send(key, message) => {
                if let Some(chat) = self.chats.get_mut(&key).filter(|_| !message.is_empty()) {
                    chat.queue.push(message);
                    chat.draft.clear();
                    self.pump(key);
                }
            }
            Wish::Stop(key) => self.stop(key),
            Wish::Forget(key) => self.let_go(key),
            Wish::Look(key, is_active) => {
                (self.shown, self.is_active) = (key, is_active);
                if let Some(chat) = key.and_then(|key| self.chats.get_mut(&key)) {
                    chat.is_unread = false;
                }
            }
            Wish::Draft(key, text) => {
                if let Some(chat) = self.chats.get_mut(&key) {
                    chat.draft = text;
                }
            }
            Wish::Answer(ask, choice, entered) => self.answer(ask, choice, entered),
            Wish::Set(key, id, value) => self.set_knob(key, id.as_deref(), &value),
            Wish::Earlier(agent, folder) => self.list_earlier(&agent, folder),
            Wish::SignIn(link) => self.sign_in(link),
            Wish::SignInWith(link, at) => self.sign_in_with(link, at),
            Wish::NoSignIn => self.no_sign_in(),
            Wish::Type(data) => self.type_for_login(data),
            Wish::Resize(number, cols, rows) => self.resize(number, cols, rows),
            Wish::SignOut(link) => self.sign_out(link),
            Wish::Agents(own) => self.set_agents(own),
            Wish::Revoke(key, access) => {
                if let Some(chat) = self.chats.get_mut(&key) {
                    chat.grants.retain(|g| g.access != access);
                }
            }
            Wish::Undo(key, change) => self.orders.push(Order::Undo(key, change)),
            Wish::ClearDrawings(key) => self.orders.push(Order::Clear(key)),
        }
        self.show();
    }

    pub fn hear(&mut self, what: Happening) {
        self.is_unsaved = true;
        match what {
            Happening::Agent(link, event) => self.agent_event(link, event),
            Happening::Output(number, output) => self.output(number, output),
            Happening::SignIn(link, output) => self.sign_in_output(link, output),
        }
    }

    fn set_agents(&mut self, own: Vec<Agent>) {
        let own = own.into_iter().map(|a| Agent { is_own: true, ..a });
        let own: Vec<_> = own.collect();
        let mut all = agents::known();
        all.retain(|a| !own.iter().any(|o| o.id == a.id));
        all.extend(own);
        self.agents = all;
        if let Err(e) = self.store.save_agents(&self.agents) {
            self.say(tr!("The list of agents can’t be saved"), &e.to_string());
        }
    }

    // -- Options that stay --------------------------------------------------------

    /// Someone has chosen this, so that new sessions with the agent have it, too.
    pub(crate) fn keep_choice(&mut self, key: u64, id: &str, value: &Setting) {
        let Some(chat) = self.chats.get(&key) else {
            return;
        };
        let mut knobs = chat.talk.knobs.iter();
        let knob = knobs.find(|k| k.id.as_deref() == Some(id));
        if knob.is_none_or(|k| !KEPT.contains(&k.category.as_str())) {
            return;
        }
        let value = match value {
            Setting::One { value, .. } => Value::from(value.as_str()),
            Setting::Flag(is_on) => Value::from(*is_on),
        };
        let agent = self.chosen.entry(chat.agent.clone()).or_default();
        if agent.insert(id.to_owned(), value.clone()) != Some(value) {
            self.store.save_chosen(&self.chosen);
        }
    }

    /// The first of what was chosen before that a new session doesn't have yet, if it can be chosen in it
    pub(crate) fn next_choice(
        &self,
        key: u64,
        done: &BTreeSet<String>,
    ) -> Option<(String, Setting)> {
        let chat = self.chats.get(&key)?;
        let chosen = self.chosen.get(&chat.agent)?;
        chat.talk.knobs.iter().find_map(|knob| {
            let id = knob.id.as_ref().filter(|id| !done.contains(*id))?;
            if !KEPT.contains(&knob.category.as_str()) {
                return None;
            }
            let wanted = chosen.get(id)?;
            let new = match &knob.setting {
                Setting::One { value, choices } => {
                    let wanted = wanted.as_str().filter(|w| w != value)?;
                    choices.iter().find(|(v, ..)| v == wanted)?;
                    Setting::One {
                        value: wanted.to_owned(),
                        choices: Vec::new(),
                    }
                }
                Setting::Flag(is_on) => Setting::Flag(wanted.as_bool().filter(|w| w != is_on)?),
            };
            Some((id.clone(), new))
        })
    }

    // -- What the desktop shows ---------------------------------------------------

    /// Say something about a session, if nobody looks at it. There are no buttons to allow anything: it only
    /// leads there.
    /// `title` gets the name of the agent.
    pub(crate) fn announce(
        &mut self,
        kind: &'static str,
        key: u64,
        title: fn(&str) -> String,
        more: &str,
    ) {
        if !self.notifies || self.is_seen(key) {
            return;
        }
        let Some(chat) = self.chats.get(&key) else {
            return;
        };
        let title = title(self.agent_name(&chat.agent));
        let body = [words::reveal(chat.name()), more.to_owned()];
        let body: Vec<_> = body.into_iter().filter(|l| !l.is_empty()).collect();
        let note = [
            val("app", tr!("Agents")),
            val("app-id", APP),
            val("summary", title),
            val("body", body.join("\n")),
            flag("default"),
        ];
        self.notes.insert((kind, key));
        self.page(|page| page.put("notification", &format!("{kind}-{key}"), &note));
    }

    /// The tasks and notifications as they should be now
    fn show(&mut self) {
        let works = |c: &Chat| c.state == State::Working && c.since.elapsed() >= MOMENT;
        let mut new = BTreeMap::new();
        for (key, chat) in self.chats.iter().filter(|(_, c)| works(c)) {
            let waits = self.asks.iter().find(|a| a.session == Some(*key));
            let status = match (waits, chat.talk.doing()) {
                (Some(ask), _) => ask.summary(),
                (None, Some(tool)) => words::line(&tool.title, 120),
                (None, None) => String::new(),
            };
            let state = match waits {
                Some(_) => "waiting",
                None => "running",
            };
            let title = format!("{}: {}", self.agent_name(&chat.agent), chat.name());
            let props = vec![
                val("title", title),
                val("status", status),
                val("state", state),
                val("app-id", APP),
                val("can", "cancel"),
                flag("default"),
            ];
            new.insert(*key, props);
        }
        let notes = std::mem::take(&mut self.notes);
        let is_right = |(kind, key): &(&'static str, u64)| match *kind {
            "asks" => self.asks.iter().any(|a| a.session == Some(*key)),
            _ => self.chats.contains_key(key) && !self.is_seen(*key),
        };
        let (notes, gone) = notes.into_iter().partition::<BTreeSet<_>, _>(is_right);
        let old = std::mem::take(&mut self.tasks);
        self.page(|page| {
            for key in old.keys().filter(|k| !new.contains_key(*k)) {
                page.remove("task", &format!("task-{key}"));
            }
            for (key, props) in new.iter().filter(|(k, p)| old.get(*k) != Some(*p)) {
                page.put("task", &format!("task-{key}"), props);
            }
            for (kind, key) in gone {
                page.remove("notification", &format!("{kind}-{key}"));
            }
        });
        (self.tasks, self.notes) = (new, notes);
    }

    /// Something that someone does with a task or a notification. `None` if it is about something else
    pub fn event(&mut self, kind: &str, id: &str) -> Option<bool> {
        let (start, key) = id.split_once('-')?;
        let start = *["task", "asks", "done"].iter().find(|s| **s == start)?;
        let key: u64 = key.parse().ok()?;
        match (start, kind) {
            ("task", "cancel") => self.stop(key),
            (_, "activate") => self.bring(key),
            ("asks" | "done", "close") => {}
            _ => return Some(false),
        }
        if start != "task" && self.notes.remove(&(start, key)) {
            self.page(|page| page.remove("notification", id));
        }
        self.show();
        Some(true)
    }

    /// Have the app show a session.
    fn bring(&mut self, key: u64) {
        self.notice(Notice::Show(key));
        self.launches += 1;
        let seq = self.launches;
        self.out
            .batch(|em| em.request("launch", seq, APPLICATION, &[] as &[Prop]));
    }

    // -- Time ---------------------------------------------------------------------

    /// To be called after something has happened, and at least once a second while something goes on
    pub fn tick(&mut self) {
        for terminal in self.terminals.values_mut() {
            terminal.breathe();
        }
        if let Some(login) = &mut self.login {
            login.breathe();
        }
        if !self.is_watched {
            self.rest();
        }
        self.tidy_tools();
        let ended = self.terminals.iter().filter(|(_, t)| t.is_over());
        let ended: Vec<u64> = ended.map(|(number, _)| *number).collect();
        for number in &ended[..ended.len().saturating_sub(MOST_TERMINALS)] {
            self.terminals.remove(number);
        }
        self.show();
        if self.is_unsaved && self.saved.elapsed() >= SAVED {
            self.save();
        }
    }

    /// How long nothing has to be done, if nothing happens
    pub fn wait(&self) -> Duration {
        match (self.is_busy(), self.is_unsaved) {
            _ if self.terminals.values().any(Terminal::is_held) => Duration::from_millis(50),
            (true, _) => Duration::from_secs(1),
            (_, true) => SAVED,
            _ => Duration::from_secs(3600),
        }
    }

    /// Without the app, agents that have nothing to do end. Sessions go on when someone wants that.
    fn rest(&mut self) {
        let is_idle =
            |c: &&mut Chat| c.link.is_some() && matches!(c.state, State::Ready | State::SignedOut);
        let mut has_any = false;
        for chat in self.chats.values_mut().filter(is_idle) {
            chat.state = State::Asleep;
            (chat.link, chat.live) = (None, None);
            has_any = true;
        }
        if has_any {
            self.tidy_links();
        }
    }

    pub fn save(&mut self) {
        let known = |(key, c): (&u64, &Chat)| {
            Some(Known {
                key: *key,
                agent: c.agent.clone(),
                id: c.session.clone()?,
                folder: c.folder.clone(),
                title: c.title.clone(),
                time: c.time,
                is_working: c.state == State::Working,
            })
        };
        // Those in which nothing was said yet aren't worth it.
        let is_used = |(_, c): &(&u64, &Chat)| !c.title.is_empty();
        let all: Vec<_> = self
            .chats
            .iter()
            .filter(is_used)
            .filter_map(known)
            .collect();
        self.store.save_sessions(&all);
        self.saved = Instant::now();
        self.is_unsaved = false;
    }

    // -- News ---------------------------------------------------------------------

    /// What is different since the news with that number, or everything if these weren't the last ones
    pub fn news(&mut self, since: u64) -> News {
        let is_all = since == 0 || since != self.told.number;
        if is_all {
            self.told = Told::default();
        }
        let mut news = News {
            is_all,
            notices: std::mem::take(&mut self.notices),
            ..News::default()
        };
        self.chat_news(&mut news);
        self.terminal_news(&mut news);
        self.login_news(&mut news);
        let links = self.links.iter().filter(|(_, l)| l.is_ready);
        let links: BTreeMap<_, _> = links.map(|(number, l)| (*number, l.show())).collect();
        news.links = changed(&mut self.told.links, &links);
        news.asks = changed(&mut self.told.asks, &self.asks);
        news.agents = changed(&mut self.told.agents, &self.agents);
        if !news.is_empty() {
            self.told.number = self.number();
        }
        news.number = self.told.number;
        news
    }

    fn chat_news(&mut self, news: &mut News) {
        let gone = self
            .told
            .chats
            .keys()
            .filter(|k| !self.chats.contains_key(k));
        news.gone = gone.copied().collect();
        self.told
            .chats
            .retain(|key, _| self.chats.contains_key(key));
        let mut left = PART;
        for (key, chat) in &self.chats {
            let told = self.told.chats.entry(*key).or_default();
            let head = chat.head();
            let is_all = told.head.is_none() || told.cuts != chat.talk.cuts();
            let mut new = ChatNews {
                key: *key,
                head: (told.head.as_ref() != Some(&head)).then(|| head.clone()),
                ..ChatNews::default()
            };
            if (is_all || told.version != chat.talk.version()) && left > 0 {
                let since = if is_all { 0 } else { told.version };
                (new.items, told.version) = chat.talk.changes(since, left);
                new.is_all = is_all;
                told.cuts = chat.talk.cuts();
                left = left.saturating_sub(new.items.iter().map(|i| i.size()).sum());
            } else if is_all {
                // It is told the next time, with everything in it.
                continue;
            }
            told.head = Some(head);
            if new.head.is_some() || new.is_all || !new.items.is_empty() {
                news.chats.push(new);
            }
        }
    }

    fn terminal_news(&mut self, news: &mut News) {
        let told = &mut self.told.terminals;
        let gone = told.keys().filter(|n| !self.terminals.contains_key(n));
        news.gone_terminals = gone.copied().collect();
        told.retain(|number, _| self.terminals.contains_key(number));
        for (number, terminal) in &self.terminals {
            let has_ended = terminal.exit.is_some();
            let old = told.insert(*number, (terminal.total, has_ended));
            if old == Some((terminal.total, has_ended)) {
                continue;
            }
            let more = old.map(|(count, _)| terminal.total - count);
            let more = more.and_then(|count| terminal.tail.last(count));
            news.terminals.push(TerminalNews {
                number: *number,
                command: terminal.command.clone(),
                exit: terminal.exit,
                is_all: more.is_none(),
                data: more.unwrap_or_else(|| terminal.tail.bytes()),
            });
        }
    }

    fn login_news(&mut self, news: &mut News) {
        news.has_login = self.told.login != Some(self.logins);
        let is_new = self.told.login.replace(self.logins).is_none();
        if news.has_login {
            news.login = self.login.as_ref().map(|l| Login {
                link: l.link,
                error: l.error.clone(),
                is_waiting: l.is_waiting,
                command: l.terminal.as_ref().map(|t| t.command.clone()),
            });
        }
        if let Some(terminal) = self.login.as_mut().and_then(|l| l.terminal.as_mut()) {
            news.login_data = terminal.take(is_new);
        }
    }
}

/// The new value if it is another one, which then is the old one
fn changed<T: Clone + PartialEq>(old: &mut Option<T>, new: &T) -> Option<T> {
    if old.as_ref() == Some(new) {
        return None;
    }
    *old = Some(new.clone());
    Some(new.clone())
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
