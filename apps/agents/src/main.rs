//! Shows what agents do that run as programs on this computer, and lets people talk to them.
//!
//! The agents themselves belong to `byo-assistant`, so they go on without this app. It also decides what they get.
//! Everything that they say is only data here. See `AGENTS-APP.md`.

mod draw;
mod settings;
mod stage;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_acp::news::{self, Head, Link, Login, News, Notice, State, Wish};
use byo_acp::tools::{Change, Grant};
use byo_acp::{agents, asks, compose, is_website, paths, pty, session, words};
use byo_kit::copied::Copied;
use byo_kit::diff;
use byo_kit::out::{SharedOut, base64, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::routes;
use byo_kit::settings::{Heard, Settings};
use byo_kit::{tr, tr_later, tr_now};

use agents::{Agent, Entry};
use asks::{Ask, Entered};
use compose::{Attachment, Message, Sign};
use pty::{Exit, Tail};
use session::{Setting, Talk};

const APP: &str = "org.byo.Agents";

const LIST: &str = "text/uri-list";

/// It isn't drawn more often than that, however fast an agent writes.
const FRAME: Duration = Duration::from_millis(50);

/// How long the list of files in a folder is used
const FRESH: Duration = Duration::from_secs(30);

/// How long to wait before asking again for news, if something went wrong
const LATER: Duration = Duration::from_secs(2);

/// Larger things aren't pasted.
const LARGEST_PASTE: u64 = 20 << 20;

const NO_SERVICE: &str = tr_later!("The service for agents isn’t running");

/// So many are offered while someone writes.
const MOST_OFFERS: usize = 8;

enum Input {
    Commands(Vec<Command>),
    #[cfg(test)]
    Happening(byo_acp::engine::Happening),
    Files(PathBuf, Vec<String>),
    Registry(Result<Vec<Entry>, String>),
    /// Nobody is there any more.
    End,
}

/// A session
struct Chat {
    /// Whether the service knows it, too, and what was written for it
    is_known: bool,
    has_kept: bool,
    agent: String,
    folder: PathBuf,
    /// Its name at the agent
    session: Option<String>,
    link: Option<u64>,
    state: State,
    /// Since when it does what it does
    since: Instant,
    talk: Talk,
    title: String,
    /// When something was last said, in seconds since 1970
    time: i64,
    is_unread: bool,
    is_stopping: bool,

    draft: String,
    with: Vec<Attachment>,
    caret: usize,
    /// The field gets another ID whenever we change what is in it, with this in it at first.
    round: u64,
    first: String,

    /// What is sent once the agent is done
    queue: Vec<String>,
    /// What it may do on this computer, has changed there, and whether it has drawn something
    grants: Vec<Grant>,
    changes: Vec<Change>,
    has_drawings: bool,
    /// How many items are shown
    shown: usize,
    /// Whether someone has opened the plan again after it was worked on
    shows_plan: bool,
}

impl Chat {
    fn new(agent: String, folder: PathBuf) -> Self {
        Self {
            is_known: false,
            has_kept: false,
            agent,
            folder,
            session: None,
            link: None,
            state: State::Asleep,
            since: Instant::now(),
            grants: Vec::new(),
            changes: Vec::new(),
            has_drawings: false,
            talk: Talk::default(),
            title: String::new(),
            time: now(),
            is_unread: false,
            is_stopping: false,
            draft: String::new(),
            with: Vec::new(),
            caret: 0,
            round: 0,
            first: String::new(),
            queue: Vec::new(),
            shown: stage::SHOWN,
            shows_plan: false,
        }
    }

    /// What the service says about it
    fn learn(&mut self, head: Head) {
        if self.state != head.state {
            let ago = u64::try_from(milliseconds() - head.since).unwrap_or(0);
            let since = Instant::now().checked_sub(Duration::from_millis(ago));
            self.since = since.unwrap_or_else(Instant::now);
            // It is folded again when something new begins.
            self.shows_plan &= head.state != State::Working;
        }
        self.has_kept = !head.draft.is_empty();
        if !self.is_known && self.draft.is_empty() && self.has_kept {
            self.draft = head.draft;
            self.renew_field();
        }
        self.is_known = true;
        self.agent = head.agent;
        self.folder = head.folder;
        self.session = head.session;
        self.link = head.link;
        self.state = head.state;
        self.title = head.title;
        self.time = head.time;
        self.is_unread = head.is_unread;
        self.is_stopping = head.is_stopping;
        self.queue = head.queue;
        self.talk.plans = head.plans;
        self.talk.offers = head.offers;
        self.talk.knobs = head.knobs;
        self.talk.usage = head.usage;
        self.grants = head.grants;
        self.changes = head.changes;
        self.has_drawings = head.has_drawings;
    }

    /// Whether there is anything in the sheet about what it may do on this computer
    fn has_tools(&self) -> bool {
        !self.grants.is_empty() || !self.changes.is_empty() || self.has_drawings
    }

    /// Have the field show what the draft is now.
    fn renew_field(&mut self) {
        self.round += 1;
        self.first.clone_from(&self.draft);
        self.caret = self.draft.chars().count();
    }

    fn name(&self) -> &str {
        match self.title.is_empty() {
            true => tr!("New Session"),
            false => &self.title,
        }
    }
}

/// What is offered while someone writes `/` or `@`
struct Offers {
    range: Range<usize>,
    /// What is inserted, how it is called, and more about it
    all: Vec<(String, String, String)>,
    at: usize,
}

enum Sheet {
    New {
        agent: String,
        folder: String,
        /// What the field gets, which isn't what someone has typed since then
        first: String,
        error: String,
        /// Whether it shows the command, too
        has_info: bool,
    },
    SignIn {
        link: u64,
        error: String,
        is_waiting: bool,
    },
    Terminal {
        command: String,
        has_app_cursor: bool,
    },
    Add {
        name: String,
        command: String,
        variables: String,
        error: String,
    },
    Registry {
        /// `None` until it is there
        found: Option<Result<Vec<Entry>, String>>,
        query: String,
        chosen: Option<String>,
    },
    Agents,
    /// What the agent of the session may do on this computer
    Access,
    /// Before a link is opened
    Address(String),
}

/// A command that runs for an agent, or that did, as far as it is known here
struct Terminal {
    command: String,
    exit: Option<Exit>,
    tail: Tail,
    /// What isn't shown yet
    pending: Vec<u8>,
}

impl Terminal {
    /// What is new for the one that shows it, or everything if nothing was there before
    fn take(&mut self, is_new: bool) -> Vec<u8> {
        let pending = std::mem::take(&mut self.pending);
        match is_new {
            true => self.tail.bytes(),
            false => pending,
        }
    }
}

/// Who runs the agents
enum Service {
    /// `byo-assistant`, once it is there: the ID of its object
    Daemon(Option<String>),
    /// Without anything in between, but in the same words
    #[cfg(test)]
    Here(Box<byo_acp::engine::Engine>),
}

/// What the list on the side shows
#[derive(Debug, Clone, PartialEq)]
enum Row {
    /// An agent and a folder
    Group(String, PathBuf),
    Session(u64),
}

enum Asked {
    /// Files that were dropped, with their `drag`
    Dropped(String),
    /// A picture, or files
    Pasted(String),
    /// Which link was clicked
    Link,
    /// What is new about the sessions
    News,
    Wish,
    Nothing,
}

struct App {
    out: SharedOut,
    client: String,
    sender: Sender<Input>,
    service: Service,
    /// The number of the last news, and when to ask again if that failed
    known: u64,
    retries: Option<Instant>,
    /// Drafts from before a crash, until it is known which sessions there are
    drafts: Option<Vec<(String, Vec<Prop>)>>,
    /// Which session the service thinks that someone looks at
    looks: Option<(Option<u64>, bool)>,
    agents: Vec<Agent>,
    links: BTreeMap<u64, Link>,
    chats: BTreeMap<u64, Chat>,
    asks: Vec<Ask>,
    /// What someone shares, text and files, until there is a session
    shared: Vec<(String, Vec<PathBuf>)>,
    /// A message that an app has written for a new session in a folder, for as long as its sheet is there
    handed: Option<(String, Vec<PathBuf>)>,
    terminals: BTreeMap<u64, Terminal>,
    /// What the terminal for signing in should show
    login_data: Vec<u8>,
    current: Option<u64>,
    /// What is wrong with a form
    form_error: Option<(u64, String)>,

    asked: HashMap<u64, Asked>,
    seq: u64,
    opener: Option<String>,
    /// What can be pasted, by the seat, with its types
    clips: HashMap<String, (String, String)>,
    copied: Copied,

    is_open: bool,
    is_active: bool,
    is_minimized: bool,
    width: f64,
    query: String,
    /// Which rows the list wants
    range: (usize, usize),
    settings: Settings,
    offers: Option<Offers>,
    /// Someone doesn't want any for what begins there.
    refused: Option<usize>,
    files: HashMap<PathBuf, (Instant, Arc<Vec<String>>)>,
    sheet: Option<Sheet>,
    is_sheet_new: bool,
    /// The file dialog is for the folder of a new session.
    picks_folder: bool,
    view: draw::View,
    is_dirty: bool,
    is_ending: bool,
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn milliseconds() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

fn has_files(props: &[Prop]) -> bool {
    let types = get(props, "types").unwrap_or_default().split(',');
    types.map(str::trim).any(|t| byo::mime::is_same(t, LIST))
}

/// The text of an answer to `?paste`, or the bytes
fn pasted(props: &[Prop]) -> Vec<u8> {
    match (get(props, "text"), get(props, "path")) {
        (Some(text), _) => text.as_bytes().to_vec(),
        (_, Some(path)) => byo::memory::read(path, LARGEST_PASTE).unwrap_or_default(),
        _ => Vec::new(),
    }
}

impl App {
    fn new(out: SharedOut, client: String, sender: Sender<Input>, service: Service) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["opener", "clipboard", news::TYPE])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Agents"),
            &settings::CARDS,
        );
        settings.start(&out);
        let mut app = Self {
            out,
            client,
            sender,
            service,
            known: 0,
            retries: None,
            drafts: Some(Vec::new()),
            looks: None,
            agents: Vec::new(),
            links: BTreeMap::new(),
            chats: BTreeMap::new(),
            asks: Vec::new(),
            shared: Vec::new(),
            handed: None,
            terminals: BTreeMap::new(),
            login_data: Vec::new(),
            current: None,
            form_error: None,
            asked: HashMap::new(),
            seq: 0,
            opener: None,
            clips: HashMap::new(),
            copied: Copied::default(),
            is_open: false,
            is_active: false,
            is_minimized: false,
            width: 0.0,
            query: String::new(),
            range: (0, 0),
            settings,
            offers: None,
            refused: None,
            files: HashMap::new(),
            sheet: None,
            is_sheet_new: false,
            picks_folder: false,
            view: draw::View::default(),
            is_dirty: true,
            is_ending: false,
        };
        app.ask_news();
        app
    }

    // The service

    /// Have it do something. This has to be the last thing that a function does with sessions, as there can be
    /// news at once.
    fn wish(&mut self, wish: Wish) {
        match &mut self.service {
            Service::Daemon(Some(place)) => {
                let place = place.clone();
                match serde_json::to_string(&wish) {
                    Ok(data) => self.ask("act", &place, &[val("data", data)], Asked::Wish),
                    Err(e) => tracing::error!("can't say what is wanted: {e}"),
                }
            }
            Service::Daemon(None) => self.tell(tr_now!(NO_SERVICE), ""),
            #[cfg(test)]
            Service::Here(engine) => {
                engine.wish(wish);
                self.ask_news();
            }
        }
    }

    /// Ask for what is new. The answer comes when there is something.
    fn ask_news(&mut self) {
        self.retries = None;
        match &mut self.service {
            Service::Daemon(Some(place)) => {
                let place = place.clone();
                let known = [val("known", self.known.to_string())];
                self.ask("news", &place, &known, Asked::News);
            }
            Service::Daemon(None) => {}
            #[cfg(test)]
            Service::Here(engine) => {
                engine.tick();
                let news = serde_json::to_string(&engine.news(self.known)).unwrap();
                self.learn(serde_json::from_str(&news).unwrap());
            }
        }
    }

    /// The service is there, or gone. It ends all agents with it.
    fn set_service(&mut self, place: Option<String>) {
        match &mut self.service {
            Service::Daemon(old) if *old == place => return,
            Service::Daemon(old) => *old = place,
            #[cfg(test)]
            Service::Here(_) => return,
        }
        self.known = 0;
        self.looks = None;
        self.is_dirty = true;
        self.asks.clear();
        self.links.clear();
        for chat in self.chats.values_mut() {
            chat.link = None;
            if matches!(chat.state, State::Working | State::Starting | State::Ready) {
                chat.state = State::Asleep;
            }
        }
        self.ask_news();
    }

    fn learn(&mut self, news: News) {
        self.known = news.number;
        self.is_dirty = true;
        if news.is_all {
            let is_there = |key: &u64| news.chats.iter().any(|c| c.key == *key);
            // Those that weren't told to the service yet are only here.
            self.chats
                .retain(|key, chat| !chat.is_known || is_there(key));
            self.terminals.clear();
        }
        for key in &news.gone {
            self.chats.remove(key);
        }
        for new in news.chats {
            let Some(chat) = self.chats.get_mut(&new.key) else {
                let Some(head) = new.head else {
                    continue;
                };
                let mut chat = Chat::new(head.agent.clone(), head.folder.clone());
                chat.learn(head);
                chat.talk.learn(new.items, true);
                self.chats.insert(new.key, chat);
                continue;
            };
            if let Some(head) = new.head {
                chat.learn(head);
            }
            chat.talk.learn(new.items, new.is_all);
        }
        for new in news.terminals {
            let is_new = new.is_all || !self.terminals.contains_key(&new.number);
            if is_new {
                self.view.written.remove(&new.number);
                let terminal = Terminal {
                    command: new.command,
                    exit: None,
                    tail: Tail::new(None),
                    pending: Vec::new(),
                };
                self.terminals.insert(new.number, terminal);
            }
            if let Some(terminal) = self.terminals.get_mut(&new.number) {
                terminal.exit = new.exit;
                terminal.tail.push(&new.data);
                terminal.pending.extend(new.data);
                // Nobody could read all of that, anyway.
                if let Some(more @ 1..) = terminal.pending.len().checked_sub(pty::MOST_KEPT) {
                    terminal.pending.drain(..more);
                }
            }
        }
        for number in &news.gone_terminals {
            self.terminals.remove(number);
        }
        if let Some(links) = news.links {
            self.links = links;
        }
        if let Some(asks) = news.asks {
            // What was entered in those that are here already is only known here.
            let old = std::mem::take(&mut self.asks);
            let known = |new: Ask| old.iter().find(|a| a.id == new.id).cloned().unwrap_or(new);
            self.asks = asks.into_iter().map(known).collect();
        }
        if let Some(agents) = news.agents {
            self.agents = agents;
            self.offer_agents();
        }
        if news.has_login {
            self.show_login(news.login);
        }
        self.login_data.extend(news.login_data);
        // From here on, there can be other news in between.
        if self
            .current
            .is_some_and(|key| !self.chats.contains_key(&key))
        {
            self.choose(None);
        }
        if let Some(drafts) = self.drafts.take() {
            self.begin_with(drafts);
        }
        for notice in news.notices {
            self.heed(notice);
        }
        self.look();
    }

    /// Now it is known which sessions and agents there are.
    fn begin_with(&mut self, drafts: Vec<(String, Vec<Prop>)>) {
        for (id, props) in drafts {
            self.restore_draft(&id, &props);
        }
        let folder = match &self.sheet {
            Some(Sheet::New { folder, .. }) => Some(paths::from_text(folder)),
            _ => None,
        };
        let folder = folder.filter(|f| !f.as_os_str().is_empty());
        if self.is_open && (folder.is_some() || (self.chats.is_empty() && self.sheet.is_none())) {
            self.new_session(folder);
        }
    }

    /// The sheet for signing in, unless there is another one
    fn show_login(&mut self, login: Option<Login>) {
        let is_ours = matches!(
            self.sheet,
            Some(Sheet::SignIn { .. } | Sheet::Terminal { .. })
        );
        let Some(login) = login else {
            if is_ours {
                self.sheet = None;
                self.focus("");
            }
            return;
        };
        if self.sheet.is_some() && !is_ours {
            return;
        }
        // Another one is drawn from the beginning.
        self.is_sheet_new |= match &self.sheet {
            Some(Sheet::SignIn { link, .. }) => login.command.is_some() || *link != login.link,
            _ => true,
        };
        self.login_data.clear();
        let Login { link, error, .. } = login;
        self.sheet = Some(match login.command {
            Some(command) => Sheet::Terminal {
                command,
                has_app_cursor: false,
            },
            None => Sheet::SignIn {
                link,
                error,
                is_waiting: login.is_waiting,
            },
        });
    }

    fn heed(&mut self, notice: Notice) {
        match notice {
            Notice::Tell(title, body) => self.tell(&title, &body),
            Notice::Returned(key, messages) => {
                let Some(chat) = self.chats.get_mut(&key) else {
                    return;
                };
                for message in messages {
                    let texts = [message.text.trim(), chat.draft.trim()];
                    let texts: Vec<_> = texts.into_iter().filter(|t| !t.is_empty()).collect();
                    chat.draft = texts.join("\n\n");
                    chat.with.extend(message.with);
                }
                chat.renew_field();
                self.keep_draft(key);
            }
            Notice::Show(key) => {
                self.open();
                if self.chats.contains_key(&key) {
                    if matches!(self.sheet, Some(Sheet::New { .. })) {
                        self.close_sheet();
                    }
                    self.choose(Some(key));
                }
            }
        }
    }

    /// Tell the service about a session that was made here.
    fn make(&mut self, key: u64) {
        let has_service = !matches!(self.service, Service::Daemon(None));
        let chat = self.chats.get_mut(&key);
        let Some(chat) = chat.filter(|c| has_service && !c.is_known) else {
            return;
        };
        chat.is_known = true;
        let wish = Wish::Make {
            key,
            agent: chat.agent.clone(),
            folder: chat.folder.clone(),
            session: chat.session.clone(),
        };
        self.wish(wish);
    }

    fn begin(&mut self, key: u64) {
        self.make(key);
        self.wish(Wish::Begin(key));
    }

    /// Say which session someone looks at, if that has changed.
    fn look(&mut self) {
        let is_open = self.is_open && !self.is_minimized;
        let looks = (self.current.filter(|_| is_open), is_open && self.is_active);
        if self.looks != Some(looks) && !matches!(self.service, Service::Daemon(None)) {
            self.looks = Some(looks);
            self.wish(Wish::Look(looks.0, looks.1));
        }
    }

    /// Those that new sessions can always be with
    fn offer_agents(&mut self) {
        let agents = self.agents.iter().map(|a| (&*a.id, &*a.name));
        self.settings.offer("agent", agents, &self.out);
    }

    /// The first session is asked for before anyone could say how new ones should be.
    fn set_first(&mut self) {
        if let Some(Sheet::New { folder, first, .. }) = &self.sheet
            && folder == first
            && self.chats.is_empty()
        {
            self.new_session(None);
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop], what: Asked) {
        self.seq += 1;
        let seq = self.seq;
        self.asked.insert(seq, what);
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    fn agent(&self, id: &str) -> Option<&Agent> {
        self.agents.iter().find(|a| a.id == id)
    }

    fn agent_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.agent(id).map_or(id, |a| &a.name)
    }

    fn chat(&self) -> Option<&Chat> {
        self.chats.get(&self.current?)
    }

    fn chat_mut(&mut self) -> Option<&mut Chat> {
        self.chats.get_mut(&self.current?)
    }

    fn is_busy(&self) -> bool {
        let is_it = |c: &Chat| matches!(c.state, State::Working | State::Starting);
        self.chats.values().any(is_it)
    }

    /// A message of ours that isn't about a session
    fn tell(&self, title: &str, body: &str) {
        let note = [
            val("app", tr!("Agents")),
            val("app-id", APP),
            val("summary", title),
            val("body", words::line(&words::reveal(body), 300)),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "note", &note));
    }

    // Windows

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.is_active = true;
        self.page(draw::window);
        // Before the service has said which sessions there are, nobody knows whether there is one.
        if self.chats.is_empty() && self.drafts.is_none() {
            self.new_session(None);
        }
        if let Some(chat) = self.chat_mut() {
            chat.renew_field();
        }
        self.is_dirty = true;
        self.look();
    }

    fn close(&mut self) {
        self.settings.close(&self.out);
        self.close_sheet();
        self.is_open = false;
        self.offers = None;
        self.view.reset();
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        // Agents go on with what they do without us.
        let chats = self.chats.iter();
        let drafts = chats.filter(|(_, c)| c.has_kept || !c.draft.is_empty());
        let drafts: Vec<_> = drafts.map(|(key, c)| (*key, c.draft.clone())).collect();
        for (key, draft) in drafts {
            self.make(key);
            self.wish(Wish::Draft(key, draft));
        }
        self.is_ending = true;
    }

    fn draw(&mut self) {
        self.is_dirty = false;
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
        self.show_terminals();
        if matches!(self.sheet, Some(Sheet::Terminal { .. })) {
            let data = std::mem::take(&mut self.login_data);
            self.show_output("login", &data);
        }
    }

    /// Give a terminal what it should show. It goes only there, as nothing in it is a command for us.
    fn show_output(&mut self, name: &str, data: &[u8]) {
        if !data.is_empty() {
            let data = [val("data", base64(data))];
            self.ask("write", &format!("tty-{name}"), &data, Asked::Nothing);
        }
    }

    fn show_terminals(&mut self) {
        let shown = self.view.terminals.clone();
        let mut data = Vec::new();
        for (number, terminal) in &mut self.terminals {
            let is_shown = shown.contains(number);
            let is_new = is_shown && !self.view.written.contains(number);
            let new = terminal.take(is_new);
            if is_shown {
                data.push((*number, new));
            }
        }
        self.view.written = shown;
        for (number, data) in data {
            self.show_output(&number.to_string(), &data);
        }
    }

    fn close_sheet(&mut self) {
        self.handed = None;
        match self.sheet.take() {
            Some(Sheet::SignIn { .. } | Sheet::Terminal { .. }) => self.wish(Wish::NoSignIn),
            Some(_) => {}
            None => return,
        }
        self.is_dirty = true;
        self.focus("");
    }

    fn open_sheet(&mut self, sheet: Sheet) {
        self.close_sheet();
        self.sheet = Some(sheet);
        self.is_sheet_new = true;
        self.is_dirty = true;
    }

    /// To where one writes
    fn focus(&mut self, seat: &str) {
        if !self.is_open || self.sheet.is_some() {
            return;
        }
        // It may not be there yet.
        self.draw();
        let place = match (self.current, self.chat()) {
            (Some(key), Some(chat)) => format!("say-{key}-{}", chat.round),
            _ => "body".to_owned(),
        };
        self.page(|page| page.focus(&place, seat));
    }

    // Sessions

    fn route(&self) -> String {
        let key = self.current.map(|key| key.to_string());
        let parts = key.iter().flat_map(|key| ["sessions", key]);
        routes::of(parts)
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let key = match parts.as_slice() {
            [] => None,
            ["sessions", key] => match key.parse::<u64>() {
                Ok(key) if self.chats.contains_key(&key) => Some(key),
                _ => return false,
            },
            _ => return false,
        };
        self.choose(key);
        true
    }

    fn choose(&mut self, key: Option<u64>) {
        if self.current != key {
            self.offers = None;
            self.refused = None;
            self.current = key;
            self.view.leave();
            if let Some(chat) = self.chat_mut() {
                chat.renew_field();
                chat.shown = stage::SHOWN;
            }
        }
        if let Some(chat) = self.chat_mut() {
            chat.is_unread = false;
        }
        self.is_dirty = true;
        self.look();
    }

    /// Ask with which agent, and where.
    fn new_session(&mut self, folder: Option<PathBuf>) {
        let last = self.chat().or(self.chats.values().max_by_key(|c| c.time));
        let agent = last.map(|c| c.agent.clone());
        let is_there = |a: &&Agent| a.launch(None).is_some();
        let first = self.agents.iter().find(is_there).or(self.agents.first());
        let agent = agent.or(first.map(|a| a.id.clone()));
        let usual = self.agent(self.settings.get("agent")).map(|a| a.id.clone());
        let agent = usual.or(agent);
        let folder = folder.or_else(|| self.settings.folder("folder"));
        let folder = folder.or(last.map(|c| c.folder.clone()));
        let folder = folder.map_or(String::new(), |f| paths::show(&f));
        self.open_sheet(Sheet::New {
            agent: agent.unwrap_or_default(),
            first: folder.clone(),
            folder,
            error: String::new(),
            has_info: false,
        });
    }

    /// A number that no other session has, also not one that the service has and we don't know yet
    fn new_key(&self) -> u64 {
        let last = self.chats.keys().last().map_or(1, |key| key + 1);
        last.max(u64::try_from(milliseconds()).unwrap_or(1))
    }

    fn start(&mut self, agent: String, folder: PathBuf) {
        let key = self.new_key();
        self.chats.insert(key, Chat::new(agent, folder));
        self.choose(Some(key));
        self.add_shared();
        self.begin(key);
        self.focus("");
    }

    fn start_from_sheet(&mut self) {
        let Some(Sheet::New {
            agent,
            folder,
            error,
            ..
        }) = &mut self.sheet
        else {
            return;
        };
        let path = paths::from_text(folder);
        *error = match (path.is_absolute(), path.is_dir()) {
            _ if folder.trim().is_empty() => tr!("Choose a folder").to_owned(),
            (true, true) => {
                let (agent, path) = (agent.clone(), path);
                self.shared.extend(self.handed.take());
                self.close_sheet();
                return self.start(agent, path);
            }
            _ => tr!("This folder doesn’t exist").to_owned(),
        };
    }

    fn send(&mut self) {
        // What someone has written isn't lost.
        if matches!(self.service, Service::Daemon(None)) {
            return self.tell(tr_now!(NO_SERVICE), "");
        }
        let Some(key) = self.current else {
            return;
        };
        let Some(chat) = self.chats.get_mut(&key) else {
            return;
        };
        let message = Message {
            text: std::mem::take(&mut chat.draft),
            with: std::mem::take(&mut chat.with),
        };
        if message.is_empty() {
            chat.draft = message.text;
            return;
        }
        chat.renew_field();
        self.offers = None;
        self.view.follow();
        self.keep_draft(key);
        self.make(key);
        self.wish(Wish::Send(key, message));
        self.focus("");
    }

    fn attach(&mut self, paths: Vec<PathBuf>) {
        if let Some(chat) = self.chat_mut() {
            for path in paths {
                let file = Attachment::File(path);
                if !chat.with.contains(&file) {
                    chat.with.push(file);
                }
            }
        }
        self.is_dirty = true;
    }

    /// Folders are for new sessions, files for the one that is there.
    fn open_paths(&mut self, paths: Vec<PathBuf>) {
        let (folders, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| p.is_dir());
        if let Some(folder) = folders.into_iter().next() {
            self.new_session(Some(folder));
        }
        if !files.is_empty() {
            self.attach(files);
        }
    }

    /// Someone shares something with us. It goes into what they write, and nothing is sent before they do that.
    fn receive(&mut self, props: &[Prop]) -> bool {
        let of = |name| get(props, name).unwrap_or_default().trim();
        let parts = [of("text"), of("url")];
        let parts = parts.into_iter().filter(|p| !p.is_empty());
        let text = parts.collect::<Vec<_>>().join("\n");
        let paths = of("paths").lines().map(PathBuf::from);
        let (folders, paths): (Vec<_>, Vec<_>) = paths.partition(|p| p.is_dir());
        if text.is_empty() && paths.is_empty() {
            return false;
        }
        // With a folder, it is about that, and not for the session that is open. People start it, and send the message.
        if let Some(folder) = folders.into_iter().next().filter(|_| !text.is_empty()) {
            self.open();
            self.new_session(Some(folder));
            self.handed = Some((text, paths));
            return true;
        }
        self.shared.push((text, paths));
        self.open();
        if self.chat().is_none() && self.sheet.is_none() {
            self.new_session(None);
        }
        self.add_shared();
        true
    }

    /// Without a session, it waits for the next one.
    fn add_shared(&mut self) {
        let Some(key) = self.current.filter(|key| self.chats.contains_key(key)) else {
            return;
        };
        for (text, paths) in std::mem::take(&mut self.shared) {
            self.attach(paths);
            let Some(chat) = self.chats.get_mut(&key).filter(|_| !text.is_empty()) else {
                continue;
            };
            if !chat.draft.trim().is_empty() {
                chat.draft += "\n\n";
            }
            chat.draft += &text;
            chat.renew_field();
            self.keep_draft(key);
        }
    }

    /// What is written but not sent survives a crash of ours.
    fn keep_draft(&self, key: u64) {
        let id = format!("draft-{key}");
        let Some(chat) = self.chats.get(&key).filter(|c| !c.draft.is_empty()) else {
            return self.page(|page| page.remove("state", &id));
        };
        let mut props = vec![
            val("agent", &*chat.agent),
            val("folder", chat.folder.to_string_lossy()),
            val("text", &*chat.draft),
        ];
        props.extend(chat.session.as_ref().map(|s| val("session", &**s)));
        self.page(|page| page.put("state", &id, &props));
    }

    fn restore_draft(&mut self, id: &str, props: &[Prop]) {
        if let Some(drafts) = &mut self.drafts {
            return drafts.push((id.to_owned(), props.to_vec()));
        }
        self.page(|page| page.remove("state", id));
        let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
        let (agent, session, draft) = (text("agent"), get(props, "session"), text("text"));
        let old: Option<u64> = id.rsplit('-').next().and_then(|key| key.parse().ok());
        let is_it = |(key, c): &(&u64, &Chat)| {
            let is_same = session.is_some() && c.session.as_deref() == session;
            c.agent == agent && (is_same || (c.is_known && Some(**key) == old))
        };
        let found = self.chats.iter().find(is_it).map(|(key, _)| *key);
        let key = found.unwrap_or_else(|| {
            let key = self.new_key();
            let mut chat = Chat::new(agent.clone(), text("folder").into());
            chat.session = session.map(str::to_owned);
            self.chats.insert(key, chat);
            key
        });
        if let Some(chat) = self.chats.get_mut(&key) {
            chat.draft = draft;
            chat.renew_field();
        }
        if matches!(self.sheet, Some(Sheet::New { .. })) {
            self.close_sheet();
        }
        self.choose(Some(key));
        self.keep_draft(key);
    }

    /// In groups by folder and agent. What was used last comes first.
    fn rows(&self) -> Vec<Row> {
        let query = byo_kit::find::simplify(self.query.trim());
        let is_shown = |c: &Chat| {
            let folder = paths::show(&c.folder);
            let texts = [c.name(), folder.as_str(), self.agent_name(&c.agent)];
            query.is_empty()
                || byo_kit::find::rank(&texts, &query).is_some()
                || c.talk.contains(&query)
        };
        let mut groups: BTreeMap<(&Path, &str), Vec<(i64, u64)>> = BTreeMap::new();
        for (key, chat) in self.chats.iter().filter(|(_, c)| is_shown(c)) {
            let group = groups
                .entry((chat.folder.as_path(), chat.agent.as_str()))
                .or_default();
            group.push((chat.time, *key));
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        for (_, chats) in &mut groups {
            chats.sort_unstable_by(|a, b| b.cmp(a));
        }
        groups.sort_by_key(|(_, chats)| std::cmp::Reverse(chats[0]));
        let rows = groups.into_iter().flat_map(|((folder, agent), chats)| {
            let head = Row::Group(agent.to_owned(), folder.to_owned());
            let chats = chats.into_iter().map(|(_, key)| Row::Session(key));
            std::iter::once(head).chain(chats)
        });
        rows.collect()
    }

    fn step(&mut self, by: isize) {
        let rows = self.rows();
        let sessions = rows.iter().filter_map(|r| match r {
            Row::Session(key) => Some(*key),
            Row::Group(..) => None,
        });
        let all: Vec<u64> = sessions.collect();
        let at = all.iter().position(|k| Some(*k) == self.current);
        let to = at.map_or(Some(0), |at| at.checked_add_signed(by));
        if let Some(key) = to.and_then(|to| all.get(to)) {
            self.choose(Some(*key));
            self.focus("");
        }
    }

    // Writing

    /// Look whether something can be offered for what is before the caret.
    fn offer(&mut self) {
        let old = self.offers.take().map_or(0, |o| o.at);
        let Some(chat) = self.chat() else {
            return;
        };
        let Some((sign, range, query)) = compose::token(&chat.draft, chat.caret) else {
            self.refused = None;
            return;
        };
        if self.refused == Some(range.start) {
            return;
        }
        let all: Vec<_> = match sign {
            Sign::Command => {
                let find = |o: &&session::Offer| {
                    query.is_empty() || byo_kit::find::rank(&[o.name.as_str()], &query).is_some()
                };
                let show = |o: &session::Offer| {
                    let about = match o.hint.is_empty() {
                        true => o.about.clone(),
                        false => format!("{} ({})", o.about, o.hint),
                    };
                    let name = format!("/{}", o.name);
                    (format!("{name} "), name, words::line(&about, 160))
                };
                let offers = chat.talk.offers.iter().filter(find);
                offers.take(MOST_OFFERS).map(show).collect()
            }
            Sign::File => {
                let folder = chat.folder.clone();
                let files = self.files_of(&folder);
                let show = |path: &str| {
                    let path = Path::new(path);
                    let name = path.file_name().unwrap_or(path.as_os_str());
                    let name = words::reveal(&name.to_string_lossy());
                    let parent = path.parent().unwrap_or(Path::new(""));
                    let place = words::reveal(&parent.to_string_lossy());
                    (compose::mention(&path.to_string_lossy()), name, place)
                };
                let best = compose::best(&files, &query, MOST_OFFERS);
                best.into_iter().map(show).collect()
            }
        };
        if !all.is_empty() {
            let at = old.min(all.len() - 1);
            self.offers = Some(Offers { range, all, at });
        }
    }

    /// The files of a folder as far as they are known. They are looked for again if that was long ago.
    fn files_of(&mut self, folder: &Path) -> Arc<Vec<String>> {
        let known = self.files.get(folder);
        let is_fresh = known.is_some_and(|(time, _)| time.elapsed() < FRESH);
        let files = known.map(|(_, files)| files.clone()).unwrap_or_default();
        if !is_fresh {
            let new = (Instant::now(), files.clone());
            self.files.insert(folder.to_owned(), new);
            let (sender, folder) = (self.sender.clone(), folder.to_owned());
            std::thread::spawn(move || {
                let files = compose::files(&folder);
                let _ = sender.send(Input::Files(folder, files));
            });
        }
        files
    }

    fn insert(&mut self, at: usize, seat: &str) {
        let (Some(offers), Some(key)) = (self.offers.take(), self.current) else {
            return;
        };
        let Some((text, ..)) = offers.all.get(at) else {
            return;
        };
        let Some(chat) = self.chats.get(&key) else {
            return;
        };
        let mut props = vec![
            val("text", &**text),
            val(
                "ranges",
                format!("{}-{}", offers.range.start, offers.range.end),
            ),
        ];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let field = format!("say-{key}-{}", chat.round);
        self.page(|page| page.message("replace", &field, &props));
        self.is_dirty = true;
    }

    /// Keys while someone writes, before the field gets them
    fn composer_key(&mut self, props: &[Prop], seat: &str) -> bool {
        let has_mod = ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m));
        let key = get(props, "key").unwrap_or_default();
        if has_mod || has(props, "mod-shift") {
            return false;
        }
        if let Some(offers) = &mut self.offers {
            let count = offers.all.len();
            match key {
                "ArrowDown" => offers.at = (offers.at + 1) % count,
                "ArrowUp" => offers.at = (offers.at + count - 1) % count,
                "Enter" | "Tab" => {
                    let at = offers.at;
                    self.insert(at, seat);
                }
                "Escape" => {
                    self.refused = Some(offers.range.start);
                    self.offers = None;
                }
                _ => return false,
            }
            return true;
        }
        if key == "Enter" {
            self.send();
            return true;
        }
        false
    }

    // The clipboard and links

    fn copy(&mut self, text: String, seat: &str) {
        if text.is_empty() {
            return;
        }
        self.clips.remove(seat);
        let mut page = Page::new(());
        self.copied.put(&mut page, text, seat);
        page.send(&self.out);
    }

    /// A picture or files that were copied elsewhere
    fn paste(&mut self, seat: &str) {
        let Some((clip, types)) = self.clips.get(seat).cloned() else {
            return;
        };
        let has = |wanted: &str| {
            types
                .split(',')
                .any(|t| byo::mime::is_same(t.trim(), wanted))
        };
        let known = [LIST, "image/png", "image/jpeg", "image/webp", "image/gif"];
        if let Some(kind) = known.into_iter().find(|k| has(k)) {
            let asked = Asked::Pasted(kind.to_owned());
            self.ask("paste", &clip, &[val("type", kind)], asked);
        }
    }

    fn open_website(&mut self, address: &str) {
        let Some(opener) = self.opener.clone().filter(|_| is_website(address)) else {
            return;
        };
        self.ask("open", &opener, &[val("url", address)], Asked::Nothing);
    }

    fn responded(&mut self, seq: u64, props: &[Prop]) {
        match self.asked.remove(&seq) {
            Some(Asked::Dropped(drag)) => {
                let list = String::from_utf8_lossy(&pasted(props)).into_owned();
                let paths = byo_kit::uri::to_paths(&list);
                let action = (!paths.is_empty()).then(|| val("action", "copy"));
                self.page(|page| page.message("dropped", &drag, action.as_slice()));
                self.open_paths(paths);
            }
            Some(Asked::Pasted(kind)) if kind == LIST => {
                let list = String::from_utf8_lossy(&pasted(props)).into_owned();
                self.attach(byo_kit::uri::to_paths(&list));
            }
            Some(Asked::Pasted(_)) => {
                let data = pasted(props);
                // What it really is counts.
                if let (Some(kind), Some(chat)) = (compose::picture_type(&data), self.chat_mut()) {
                    chat.with.push(Attachment::Picture(kind.to_owned(), data));
                }
            }
            Some(Asked::Link) => {
                let target = get(props, "target").unwrap_or_default();
                let target = target.rsplit(':').next().unwrap_or_default();
                let index = number(props, "index").unwrap_or(-1.0);
                let links = self.view.links.get(target).into_iter().flatten();
                let is_in = |r: &Range<usize>| index >= r.start as f64 && index <= r.end as f64;
                let found = links.into_iter().find(|(range, _)| is_in(range));
                if let Some((_, address)) = found.cloned() {
                    self.open_sheet(Sheet::Address(address));
                }
            }
            Some(Asked::News) => {
                let news = get(props, "data").map(serde_json::from_str::<News>);
                match news {
                    Some(Ok(news)) => {
                        self.learn(news);
                        self.ask_news();
                    }
                    // Another version of the service, or none at all
                    other => {
                        if let Some(Err(e)) = other {
                            tracing::error!("can't read the news: {e}");
                        }
                        self.known = 0;
                        self.retries = Some(Instant::now() + LATER);
                    }
                }
            }
            Some(Asked::Wish) => {
                if let Some(e) = get(props, "error") {
                    tracing::warn!("the service didn't do something: {e}");
                    self.tell(
                        tr!("That couldn’t be done"),
                        tr!("The service for agents didn’t answer."),
                    );
                }
            }
            Some(Asked::Nothing) | None => {}
        }
        self.is_dirty = true;
    }

    // Commands and events

    /// Something from the menu or the toolbar. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        match name {
            "new" | "new-bar" | "new-too" | "new-here" => self.new_session(None),
            "here" => {
                let Some(chat) = self.chat() else {
                    return false;
                };
                let (agent, folder) = (chat.agent.clone(), chat.folder.clone());
                self.start(agent, folder);
            }
            "earlier" => {
                let Some(chat) = self.chat() else {
                    return false;
                };
                let (agent, folder) = (chat.agent.clone(), chat.folder.clone());
                self.wish(Wish::Earlier(agent, folder));
            }
            "attach" => {
                if self.current.is_none() {
                    return false;
                }
                self.picks_folder = false;
                self.pick("open", "w");
            }
            "paste-files" => self.paste(seat),
            "forget" => {
                let Some(key) = self.current else {
                    return false;
                };
                self.page(|page| page.remove("state", &format!("draft-{key}")));
                self.choose(None);
                self.chats.remove(&key);
                self.wish(Wish::Forget(key));
            }
            "close" => self.close(),
            "copy-answer" => {
                let text = self.chat().and_then(|c| c.talk.last_answer());
                let Some(text) = text.map(str::to_owned) else {
                    return false;
                };
                self.copy(text, seat);
            }
            "copy-all" => {
                let text = self.chat().map(|c| c.talk.to_text());
                self.copy(text.unwrap_or_default(), seat);
            }
            "find" => {
                if self.is_narrow() {
                    self.choose(None);
                    self.draw();
                }
                self.page(|page| page.focus("find", seat));
            }
            "send" => self.send(),
            "stop" => {
                let Some(key) = self.current else {
                    return false;
                };
                self.wish(Wish::Stop(key));
            }
            "go-on" => {
                let Some(key) = self.current else {
                    return false;
                };
                self.begin(key);
                self.focus(seat);
            }
            "waiting" => {
                let mut waiting = self.asks.iter().filter_map(|a| a.session);
                let next = waiting.find(|key| Some(*key) != self.current);
                let Some(key) = next else {
                    return false;
                };
                self.choose(Some(key));
            }
            "next" => self.step(1),
            "previous" => self.step(-1),
            "end" => self.view.follow(),
            "more" => {
                if let Some(chat) = self.chat_mut() {
                    chat.shown += stage::SHOWN;
                }
            }
            "sign-in" => {
                let Some(link) = self.chat().and_then(|c| c.link) else {
                    return false;
                };
                self.sheet = None;
                self.wish(Wish::SignIn(link));
            }
            "sign-out" => {
                let Some(link) = self.chat().and_then(|c| c.link) else {
                    return false;
                };
                self.wish(Wish::SignOut(link));
            }
            "add" => self.open_sheet(Sheet::Add {
                name: String::new(),
                command: String::new(),
                variables: String::new(),
                error: String::new(),
            }),
            "registry" => {
                self.open_sheet(Sheet::Registry {
                    found: None,
                    query: String::new(),
                    chosen: None,
                });
                let sender = self.sender.clone();
                std::thread::spawn(move || {
                    let _ = sender.send(Input::Registry(agents::fetch_registry()));
                });
            }
            "agents" => self.open_sheet(Sheet::Agents),
            "access" => {
                if self.current.is_none() {
                    return false;
                }
                self.open_sheet(Sheet::Access);
            }
            "thoughts" => {
                let is_on = !self.settings.is("thoughts");
                self.settings.set("thoughts", &is_on.to_string(), &self.out);
            }
            "settings" => self.settings.show(seat, &self.out),
            "toolbar" => {
                let props = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &props));
            }
            "back" => self.choose(None),
            _ => return false,
        }
        self.is_dirty = true;
        true
    }

    /// Show a file dialog.
    fn pick(&mut self, mode: &str, parent: &str) {
        let mut props = vec![val("mode", mode), val("parent", parent)];
        match mode {
            "folder" => props.push(val("title", tr!("Choose a Folder for the Agent"))),
            _ => props.extend([flag("multiple"), val("title", tr!("Attach Files"))]),
        }
        if let Some(chat) = self.chat() {
            props.push(val("folder", chat.folder.to_string_lossy()));
        }
        self.page(|page| page.put("file-dialog", "ask", &props));
    }

    /// A button of a sheet
    fn sheet_act(&mut self, name: &str, seat: &str) {
        self.is_dirty = true;
        match (name, &mut self.sheet) {
            ("folder", Some(Sheet::New { .. })) => {
                self.picks_folder = true;
                self.pick("folder", "sheet");
            }
            ("info", Some(Sheet::New { has_info, .. })) => *has_info = !*has_info,
            ("yes", Some(Sheet::New { .. })) => self.start_from_sheet(),
            (
                "yes",
                Some(Sheet::Add {
                    name,
                    command,
                    variables,
                    error,
                }),
            ) => {
                let id = agents::new_id(&self.agents, name);
                match agents::from_form(&id, name, command, variables) {
                    Ok(agent) => self.add_agent(agent),
                    Err(e) => *error = e,
                }
            }
            (
                "yes",
                Some(Sheet::Registry {
                    found: Some(Ok(all)),
                    chosen,
                    ..
                }),
            ) => {
                let entry = all.iter().find(|e| Some(&e.agent.id) == chosen.as_ref());
                if let Some(agent) = entry.map(|e| e.agent.clone()) {
                    self.add_agent(agent);
                }
            }
            ("yes", Some(Sheet::Address(address))) => {
                let address = address.clone();
                self.close_sheet();
                self.open_website(&address);
            }
            ("copy", Some(Sheet::Address(address))) => {
                let address = address.clone();
                self.close_sheet();
                self.copy(address, seat);
            }
            ("clear", Some(Sheet::Access)) => {
                if let Some(key) = self.current {
                    self.wish(Wish::ClearDrawings(key));
                }
            }
            ("add" | "registry", _) => {
                self.act(name, seat);
            }
            ("no" | "cancel", _) => self.close_sheet(),
            _ => {}
        }
    }

    fn add_agent(&mut self, agent: Agent) {
        let id = agent.id.clone();
        self.agents.retain(|a| a.id != id);
        self.agents.push(agent);
        self.save_agents();
        self.new_session(None);
        if let Some(Sheet::New { agent, .. }) = &mut self.sheet {
            *agent = id;
        }
    }

    fn save_agents(&mut self) {
        self.offer_agents();
        let own = self.agents.iter().filter(|a| a.is_own).cloned();
        self.wish(Wish::Agents(own.collect()));
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        self.is_dirty = true;
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { is_first, .. } => {
                if is_first {
                    self.set_first();
                }
                return true;
            }
        }
        match (id, kind) {
            ("main", "open") => {
                self.open();
                let paths = get(props, "paths").unwrap_or_default().lines();
                self.open_paths(paths.map(PathBuf::from).collect());
            }
            ("main", "share") => return self.receive(props),
            ("main", "activate") => self.open(),
            ("main", "action") => {
                self.open();
                return self.act(get(props, "name").unwrap_or_default(), seat);
            }
            // Agents go on with what they do. Whoever wants to stop them can do that, also in the list of tasks.
            ("main", "quit") => self.close(),
            ("note", "close" | "activate") => {
                self.page(|page| page.remove("notification", "note"));
            }
            ("w", "close") => self.close(),
            ("w", "configure") => {
                // Rows have another height there.
                if byo_kit::device::configured("w", props) {
                    self.draw();
                }
                self.is_active = has(props, "active");
                self.is_minimized = has(props, "minimized");
                self.look();
                self.page(|page| page.resize("w", props));
            }
            // On a phone, that would bring up the keyboard, although someone may only want to read.
            ("w", "activate") if byo_kit::device::is_phone("w") => {
                self.page(|page| page.focus("body", seat));
            }
            ("w", "activate") => self.focus(seat),
            ("sheet", "close") => self.close_sheet(),
            ("sheet", "configure") => {
                self.page(|page| page.resize("sheet", props));
            }
            ("sheet-body", "keydown") => return self.sheet_key(props, seat),
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("split", "back") => return self.act("back", seat),
            ("body", "resize") => self.width = number(props, "width").unwrap_or(0.0),
            ("body", "dragover") => return has_files(props),
            ("body", "drop") => {
                let drag = get(props, "drag").unwrap_or_default().to_owned();
                self.ask(
                    "paste",
                    &drag.clone(),
                    &[val("type", LIST)],
                    Asked::Dropped(drag),
                );
            }
            ("composer", "keydown") => return self.composer_key(props, seat),
            ("talk", "scroll") => self.view.scrolled(props),
            ("talk", "resize") => self.view.resized(props),
            ("ask", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "ask"));
                let paths = get(props, "paths").unwrap_or_default().lines();
                let paths: Vec<_> = paths.map(PathBuf::from).collect();
                match &mut self.sheet {
                    Some(Sheet::New {
                        folder,
                        first,
                        error,
                        ..
                    }) if self.picks_folder => {
                        if let Some(path) = paths.first() {
                            *folder = paths::show(path);
                            first.clone_from(folder);
                            error.clear();
                        }
                    }
                    _ => self.attach(paths),
                }
            }
            ("find", "input") => value.clone_into(&mut self.query),
            ("list", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = (at("first"), at("last") + 1);
            }
            ("list", "select" | "open") => {
                let at = get(props, "selected").and_then(|s| s.parse::<usize>().ok());
                let row = at.and_then(|i| self.rows().get(i).cloned());
                match row {
                    Some(Row::Session(key)) => self.choose(Some(key)),
                    // Only those with something in them can be chosen.
                    _ => self.view.reselect(),
                }
                if kind == "open" {
                    self.act("go-on", seat);
                }
            }
            ("offers", "select" | "open") => {
                let at = get(props, "selected").and_then(|s| s.parse().ok());
                if let Some(at) = at {
                    self.insert(at, seat);
                }
            }
            _ => return self.part_event(kind, id, props, seat),
        }
        true
    }

    /// The same for those with more in their IDs
    fn part_event(&mut self, kind: &str, id: &str, props: &[Prop], seat: &str) -> bool {
        let value = get(props, "value").unwrap_or_default();
        let Some((start, rest)) = id.split_once('-') else {
            return false;
        };
        let numbers: Vec<Option<u64>> = rest.split('-').map(|n| n.parse().ok()).collect();
        let at = |i: usize| numbers.get(i).copied().flatten();
        let place = |i: usize| at(i).map_or(usize::MAX, |n| n as usize);
        match (start, kind) {
            ("do" | "menu", "press" | "activate") => return self.act(rest, seat),
            ("sheet", "press") => self.sheet_act(rest, seat),
            ("say", "input") => {
                let (Some(key), Some(round)) = (at(0), at(1)) else {
                    return false;
                };
                let chat = self.chats.get_mut(&key).filter(|c| c.round == round);
                let Some(chat) = chat else {
                    return false;
                };
                value.clone_into(&mut chat.draft);
                self.keep_draft(key);
                self.offer();
            }
            ("say", "selection") => {
                let round = at(1);
                let chat = at(0).and_then(|key| self.chats.get_mut(&key));
                if let Some(chat) = chat.filter(|c| Some(c.round) == round) {
                    chat.caret = number(props, "caret").unwrap_or(0.0) as usize;
                    self.offer();
                }
            }
            ("revoke", "press") => {
                let (Some(key), i) = (self.current, place(0)) else {
                    return false;
                };
                let access = self
                    .chat()
                    .and_then(|c| c.grants.get(i))
                    .map(|g| g.access.clone());
                if let Some(access) = access {
                    self.wish(Wish::Revoke(key, access));
                }
            }
            ("undo", "press") => {
                if let (Some(key), Some(change)) = (self.current, at(0)) {
                    self.wish(Wish::Undo(key, change));
                }
            }
            ("without", "press") => {
                let i = place(0);
                if let Some(chat) = self.chat_mut().filter(|c| i < c.with.len()) {
                    chat.with.remove(i);
                }
            }
            ("knob", "change") => {
                let (Some(key), i) = (self.current, place(0)) else {
                    return false;
                };
                let knob = self.chat().and_then(|c| c.talk.knobs.get(i));
                let name = knob.and_then(|k| k.id.clone());
                let new = match knob.map(|k| &k.setting) {
                    Some(Setting::One { choices, .. }) => {
                        let chosen = value.parse().ok().and_then(|i: usize| choices.get(i));
                        chosen.map(|(value, ..)| Setting::One {
                            value: value.clone(),
                            choices: Vec::new(),
                        })
                    }
                    Some(Setting::Flag(_)) => Some(Setting::Flag(is_on(props))),
                    None => None,
                };
                if let Some(new) = new {
                    self.wish(Wish::Set(key, name, new));
                }
            }
            ("plans", "pointerdown") => {
                if let Some(chat) = self.chat_mut() {
                    chat.shows_plan = !chat.shows_plan;
                }
            }
            ("fold", "pointerdown") => {
                let shows_thoughts = self.settings.is("thoughts");
                if let (Some(item), Some(chat)) = (at(0), self.chat_mut()) {
                    chat.talk.change(item, |item| {
                        let is_open = stage::is_open(item, shows_thoughts);
                        item.is_open = Some(!is_open);
                    });
                }
            }
            ("copy", "press") => {
                let Some(text) = self.view.codes.get(id).cloned() else {
                    return false;
                };
                self.copy(text, seat);
            }
            ("prose", "click") => {
                let point = ["client-x", "client-y"];
                let point = point.map(|n| val(n, get(props, n).unwrap_or("0")));
                self.ask("text-hit", id, &point, Asked::Link);
            }
            ("ans", "press") => {
                self.answer(at(0).unwrap_or(0), place(1));
                self.focus(seat);
            }
            ("fin", "input") => {
                let entered = Entered::Text(value.to_owned());
                self.entered(at(0).unwrap_or(0), place(1), entered);
            }
            ("fsw", "change") => {
                let entered = Entered::Flag(is_on(props));
                self.entered(at(0).unwrap_or(0), place(1), entered);
            }
            ("fse", "change") => {
                let chosen = value.parse().ok().into_iter().collect();
                self.entered(at(0).unwrap_or(0), place(1), Entered::Chosen(chosen));
            }
            ("fch", "change") => self.check(at(0).unwrap_or(0), place(1), place(2), is_on(props)),
            ("way", "press") => {
                if let Some(Sheet::SignIn { link, .. }) = self.sheet {
                    self.wish(Wish::SignInWith(link, place(0)));
                }
            }
            ("unadd", "press") => {
                let i = place(0);
                if self.agents.get(i).is_some_and(|a| a.is_own) {
                    self.agents.remove(i);
                    self.save_agents();
                }
            }
            ("new" | "add" | "reg", "input" | "change" | "select" | "open") => {
                return self.sheet_event(kind, id, props, seat);
            }
            ("tty", "grid") => {
                let size = |name| number(props, name).unwrap_or(0.0).clamp(1.0, 1000.0) as u16;
                let (cols, rows) = (size("cols"), size("rows"));
                if rest == "login" || at(0).is_some() {
                    self.wish(Wish::Resize(at(0), cols, rows));
                }
            }
            ("tty", "mode") if rest == "login" => {
                if let Some(Sheet::Terminal { has_app_cursor, .. }) = &mut self.sheet {
                    *has_app_cursor = has(props, "app-cursor");
                }
            }
            ("term", "keydown") => {
                let Some(Sheet::Terminal { has_app_cursor, .. }) = &self.sheet else {
                    return false;
                };
                let Some(data) = pty::key(props, *has_app_cursor) else {
                    return false;
                };
                self.wish(Wish::Type(data));
            }
            ("term", "textinput") => {
                if matches!(self.sheet, Some(Sheet::Terminal { .. })) {
                    let text = get(props, "text").unwrap_or_default();
                    self.wish(Wish::Type(text.replace('\n', "\r").into_bytes()));
                }
            }
            _ => return false,
        }
        true
    }

    /// Someone has filled in something.
    fn entered(&mut self, id: u64, at: usize, entered: Entered) {
        let ask = self.asks.iter_mut().find(|a| a.id == id);
        if let Some(asks::About::Form { fields, .. }) = ask.map(|a| &mut a.about)
            && let Some(field) = fields.get_mut(at)
        {
            field.entered = entered;
        }
    }

    /// Someone has pressed one of the buttons of what an agent asks. The service does what is allowed.
    fn answer(&mut self, id: u64, choice: usize) {
        let Some(ask) = self.asks.iter().find(|a| a.id == id) else {
            return;
        };
        let mut entered = Vec::new();
        match &ask.about {
            asks::About::Form { fields, .. } if choice == 0 => {
                if let Err(e) = asks::content(fields) {
                    self.form_error = Some((id, e));
                    return;
                }
                entered = fields.iter().map(|f| f.entered.clone()).collect();
            }
            asks::About::Website { address, .. } if choice == 0 => {
                let address = address.clone();
                self.open_website(&address);
            }
            _ => {}
        }
        self.wish(Wish::Answer(id, choice, entered));
    }

    /// One of several in a form
    fn check(&mut self, ask: u64, field: usize, option: usize, is_on: bool) {
        let about = self.asks.iter().find(|a| a.id == ask).map(|a| &a.about);
        let Some(asks::About::Form { fields, .. }) = about else {
            return;
        };
        if let Some(Entered::Chosen(chosen)) = fields.get(field).map(|f| &f.entered) {
            let mut chosen = chosen.clone();
            match is_on {
                true => chosen.insert(option),
                false => chosen.remove(&option),
            };
            self.entered(ask, field, Entered::Chosen(chosen));
        }
    }

    /// Fields of sheets
    fn sheet_event(&mut self, kind: &str, id: &str, props: &[Prop], seat: &str) -> bool {
        let value = get(props, "value").unwrap_or_default();
        let is_entered = has(props, "entered");
        match (id, &mut self.sheet) {
            ("new-agent", Some(Sheet::New { agent, error, .. })) => {
                let chosen = value.parse().ok().and_then(|i: usize| self.agents.get(i));
                if let Some(chosen) = chosen {
                    agent.clone_from(&chosen.id);
                    error.clear();
                }
            }
            ("new-folder", Some(Sheet::New { folder, error, .. })) => {
                // What was wrong with the old one doesn't matter any more.
                if folder != value {
                    error.clear();
                }
                value.clone_into(folder);
                if is_entered {
                    self.start_from_sheet();
                }
            }
            ("add-name", Some(Sheet::Add { name, .. })) => value.clone_into(name),
            ("add-command", Some(Sheet::Add { command, .. })) => value.clone_into(command),
            ("add-variables", Some(Sheet::Add { variables, .. })) => value.clone_into(variables),
            ("reg-find", Some(Sheet::Registry { query, .. })) => value.clone_into(query),
            (
                "reg-list",
                Some(Sheet::Registry {
                    found: Some(Ok(all)),
                    query,
                    chosen,
                }),
            ) => {
                let shown = draw::found_in(all, query);
                let at = get(props, "selected").and_then(|s| s.parse::<usize>().ok());
                *chosen = at.and_then(|i| Some(shown.get(i)?.agent.id.clone()));
                if kind == "open" {
                    self.sheet_act("yes", seat);
                }
            }
            _ => return false,
        }
        true
    }

    fn sheet_key(&mut self, props: &[Prop], seat: &str) -> bool {
        match (get(props, "key").unwrap_or_default(), &self.sheet) {
            // It can mean something to the program there.
            ("Escape", Some(Sheet::Terminal { .. })) => return false,
            ("Escape", _) => self.close_sheet(),
            ("Enter", Some(Sheet::New { .. })) => self.sheet_act("yes", seat),
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        match get(props, "key").unwrap_or_default() {
            "Escape" if self.is_narrow() && self.current.is_some() => self.choose(None),
            _ => return false,
        }
        true
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Response { seq, props, .. } => self.responded(seq, &props),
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
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                if is_handled && kind.as_str() == "dragover" {
                    answer.push(val("action", "copy"));
                }
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Upsert { kind, id, props } => match &*kind {
                "opener" => self.opener = Some(id.to_string()),
                news::TYPE => self.set_service(Some(id.to_string())),
                "clipboard" => self.clipboard(&id, &props),
                "state" => self.restore_draft(&id, &props),
                _ => {}
            },
            Command::Destroy { kind, id } if kind == "clipboard" => {
                self.clips.retain(|_, (clip, _)| *clip != *id);
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Destroy { kind, .. } if kind == news::TYPE => self.set_service(None),
            _ => {}
        }
    }

    /// Someone has copied something.
    fn clipboard(&mut self, id: &str, props: &[Prop]) {
        let is_own = id.split_once(':').is_none_or(|(c, _)| c == self.client);
        if is_own || has(props, "primary") {
            return;
        }
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let types = get(props, "types").unwrap_or_default().to_owned();
        self.clips.insert(seat, (id.to_owned(), types));
        // There is only one at a time.
        let mut page = Page::new(());
        self.copied.drop(&mut page);
        page.send(&self.out);
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                // What is there in another language is drawn again.
                if byo_kit::formats::is_new(&commands) {
                    self.view.reset();
                    self.is_dirty = true;
                }
                return commands.into_iter().for_each(|c| self.command(c));
            }
            #[cfg(test)]
            Input::Happening(what) => {
                if let Service::Here(engine) = &mut self.service {
                    engine.hear(what);
                }
                self.ask_news();
            }
            Input::Files(folder, files) => {
                self.files.insert(folder, (Instant::now(), Arc::new(files)));
                self.offer();
            }
            Input::Registry(result) => {
                if let Some(Sheet::Registry { found, .. }) = &mut self.sheet {
                    *found = Some(result);
                }
            }
            Input::End => self.is_ending = true,
        }
        self.is_dirty = true;
    }

    /// How long nothing has to be done
    fn wait(&self, drawn: Instant) -> Duration {
        if self.is_dirty {
            FRAME.saturating_sub(drawn.elapsed())
        } else if self.is_busy() || self.retries.is_some() {
            Duration::from_secs(1)
        } else {
            Duration::from_secs(3600)
        }
    }

    fn tick(&mut self) {
        // How long it works is shown.
        self.is_dirty |= self.is_busy();
        if self.retries.is_some_and(|time| time <= Instant::now()) {
            self.ask_news();
        }
    }
}

fn is_on(props: &[Prop]) -> bool {
    match get(props, "checked") {
        Some(value) => value != "false",
        None => has(props, "checked"),
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "agents".into());
    let out = SharedOut::new(io::stdout());
    let mut app = App::new(out, client, sender.clone(), Service::Daemon(None));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    let wants_settings = std::env::args_os().any(|a| a == "--settings");
    let args = std::env::args_os().skip(1).filter(|a| a != "--settings");
    let paths: Vec<_> = args.filter_map(|a| std::path::absolute(a).ok()).collect();
    app.open();
    app.open_paths(paths);
    if wants_settings {
        app.act("settings", "");
    }
    let mut drawn = Instant::now();
    while !app.is_ending {
        match inputs.recv_timeout(app.wait(drawn)) {
            Ok(input) => {
                app.input(input);
                // Everything that has come by now, so that it is drawn only once
                for input in inputs.try_iter().take(500) {
                    app.input(input);
                }
            }
            Err(RecvTimeoutError::Timeout) => app.tick(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if app.is_dirty && drawn.elapsed() >= FRAME {
            app.draw();
            drawn = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests;
