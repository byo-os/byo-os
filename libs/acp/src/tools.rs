//! What agents can do on this computer with the tools that we give them, see “Tools for the computer” in
//! `AGENTS-APP.md`. The tools are somebody else's business: here is who has them, and what someone has allowed.

use std::path::PathBuf;

use byo_kit::{tr, trc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::asks::{About, Ask};
use crate::engine::{Chat, Engine};
use crate::news::State;
use crate::words;

/// The `connection` of an [`Ask`] of a tool. No agent has this number.
pub const TOOLS: u64 = 0;

/// The variables that the program gets which an agent starts for a server
pub const SOCKET: &str = "BYO_TOOLS_SOCKET";
pub const TOKEN: &str = "BYO_TOOLS_TOKEN";

/// So many changes of a session are remembered.
const MOST_CHANGES: usize = 200;

/// What something is allowed for
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Scope {
    /// The windows of one app, by its ID
    App { id: String, name: String },
    /// Everything that is on the screen, but for what is never there for agents
    Desktop,
    /// Which windows there are, and where
    Windows,
    /// Opening apps
    Opening,
    /// What is in the settings
    Settings,
    /// One domain of them
    Domain(String),
    /// Drawing on top of everything
    Drawing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Level {
    See,
    /// It can do something there, too.
    Control,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Access {
    pub scope: Scope,
    pub level: Level,
}

/// Something that someone has allowed
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    pub access: Access,
}

/// What is done with a window
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Act {
    Activate,
    Maximize,
    Restore,
    Tile(String),
    FullScreen,
    Minimize,
    ToSpace(String),
    ToScreen(String),
    Close,
}

/// A change that an agent wants to make
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Deed {
    Window {
        /// Its title
        window: String,
        act: Act,
    },
    /// Open an app, with its name
    Open(String),
    /// The values are as in the file. `None` is what it is without anything there.
    Setting {
        domain: String,
        key: String,
        old: Option<String>,
        new: Option<String>,
    },
}

/// One that it has made
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub id: u64,
    pub deed: Deed,
    pub can_undo: bool,
    pub is_undone: bool,
}

impl Access {
    pub fn new(scope: Scope, level: Level) -> Self {
        Self { scope, level }
    }

    /// Whether whoever has this has the other, too
    pub fn covers(&self, other: &Self) -> bool {
        let is_in = match (&self.scope, &other.scope) {
            (Scope::App { id, .. }, Scope::App { id: other, .. }) => id == other,
            (Scope::Desktop, Scope::App { .. }) => true,
            // Who sees everything sees which windows there are, and who can click anywhere can also do these with the
            // mouse. Settings are another thing.
            (Scope::Desktop, Scope::Windows | Scope::Opening | Scope::Drawing) => true,
            (Scope::Domain(_), Scope::Settings) => false,
            (own, other) => own == other,
        };
        is_in && self.level >= other.level
    }

    /// What someone can allow instead, so that they aren't asked for each app
    pub fn wider(&self) -> Option<Self> {
        let is_app = matches!(self.scope, Scope::App { .. });
        is_app.then(|| Self::new(Scope::Desktop, self.level))
    }

    /// Such as “Use Notes”
    pub fn label(&self) -> String {
        let can_use = self.level == Level::Control;
        match &self.scope {
            Scope::App { name, .. } if can_use => tr!("See and use {app}", app = name),
            Scope::App { name, .. } => tr!("See {app}", app = name),
            Scope::Desktop if can_use => tr!("See and use the whole desktop").to_owned(),
            Scope::Desktop => tr!("See the whole desktop").to_owned(),
            Scope::Windows if can_use => tr!("Arrange windows").to_owned(),
            Scope::Windows => tr!("See which windows are open").to_owned(),
            Scope::Opening => tr!("Open apps").to_owned(),
            Scope::Settings => tr!("Read settings").to_owned(),
            Scope::Domain(name) => tr!("Change the settings in “{domain}”", domain = name),
            Scope::Drawing => tr!("Draw on the screen").to_owned(),
        }
    }
}

impl Act {
    fn label(&self, window: &str) -> String {
        match self {
            Self::Activate => tr!("Bring “{window}” to the front", window),
            Self::Maximize => tr!("Maximize “{window}”", window),
            Self::Restore => tr!("Restore the size of “{window}”", window),
            Self::Tile(place) => tr!(
                "Tile “{window}” ({place})",
                window,
                place = words::line(place, 30)
            ),
            Self::FullScreen => tr!("Make “{window}” full screen", window),
            Self::Minimize => tr!("Minimize “{window}”", window),
            Self::ToSpace(space) => tr!(
                "Move “{window}” to another desktop ({desktop})",
                window,
                desktop = words::line(space, 30)
            ),
            Self::ToScreen(screen) => tr!(
                "Move “{window}” to another screen ({screen})",
                window,
                screen = words::line(screen, 60)
            ),
            Self::Close => tr!("Close “{window}”", window),
        }
    }
}

impl Deed {
    /// What it does, for lists
    pub fn label(&self) -> String {
        match self {
            Self::Window { window, act } => act.label(&words::line(&words::reveal(window), 80)),
            Self::Open(app) => tr!("Open {app}", app = words::line(app, 60)),
            Self::Setting { domain, key, .. } => tr!(
                "Change the setting “{key}” in “{domain}”",
                key = words::reveal(key),
                domain = words::reveal(domain)
            ),
        }
    }

    /// What someone allows who doesn't want to be asked for each of these. `None` if that isn't possible.
    pub fn access(&self) -> Option<Access> {
        let scope = match self {
            // Something in it could be lost.
            Self::Window {
                act: Act::Close, ..
            } => return None,
            Self::Window { .. } => Scope::Windows,
            Self::Open(_) => Scope::Opening,
            Self::Setting { domain, .. } => Scope::Domain(domain.clone()),
        };
        Some(Access::new(scope, Level::Control))
    }
}

/// How a value of a setting is shown
pub fn value_of(value: Option<&str>) -> String {
    match value {
        Some(value) => words::reveal(value),
        // Translators: The value of a setting that nobody has changed
        None => trc!("setting", "Default").to_owned(),
    }
}

/// The program that agents start to get our tools. It only passes on what they say.
#[derive(Debug, Clone, PartialEq)]
pub struct Servers {
    pub program: PathBuf,
    /// Its arguments, before the name of a server
    pub words: Vec<String>,
    pub socket: PathBuf,
    pub names: Vec<&'static str>,
}

impl Servers {
    /// What an agent has to know about them. Their names end with `mark`.
    fn show(&self, token: &str, mark: &str) -> Value {
        let one = |name: &&str| {
            let mut words: Vec<&str> = self.words.iter().map(String::as_str).collect();
            words.push(name);
            json!({
                "name": format!("{name}-{mark}"),
                "command": self.program.to_string_lossy(),
                "args": words,
                "env": [
                    {"name": SOCKET, "value": self.socket.to_string_lossy()},
                    {"name": TOKEN, "value": token},
                ],
            })
        };
        self.names.iter().map(one).collect()
    }
}

/// What a tool gets when it wants something
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Allowed,
    /// Someone has to decide. It is known by this number in [`Order::Decided`].
    Waits(u64),
}

/// Something that people want of the tools
#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    Decided(u64, bool),
    /// Undo a change of a session.
    Undo(u64, u64),
    /// Clear what it has drawn.
    Clear(u64),
}

/// Why nothing can be done for an agent, which is the one who reads it
pub const NOT_NOW: &str = "This only works while the user is waiting for you. End your turn, and continue when they write again.";

impl Engine {
    /// What agents get with their sessions, from the next one on that is opened
    pub fn set_servers(&mut self, servers: Option<Servers>) {
        self.servers = servers.filter(|s| !s.names.is_empty());
    }

    /// For `mcpServers`, with a new secret that says which session it is, and names that nobody can guess. A project or
    /// the person could have a server with any name, such as `byo-ui`, whose tools must not be taken for ours. The names
    /// aren't made from the secret, as the model sees them.
    pub(crate) fn servers_for(&mut self, key: u64) -> Value {
        let Some(servers) = &self.servers else {
            return json!([]);
        };
        let token = byo_kit::random::id();
        let mark = byo_kit::random::hex(&byo_kit::random::bytes::<8>());
        let all = servers.show(&token, &mark);
        if let Some(chat) = self.chats.get_mut(&key) {
            chat.token = token;
            chat.mark = mark;
        }
        all
    }

    /// Whether a tool of an agent is one of ours, which ask people by themselves for all that matters. `name` has to be
    /// from the program of the agent, never from its model.
    pub(crate) fn is_own_tool(&self, key: u64, name: &str) -> bool {
        let chat = self.chats.get(&key).filter(|c| !c.mark.is_empty());
        let (Some(chat), Some(servers)) = (chat, &self.servers) else {
            return false;
        };
        let server = name.strip_prefix("mcp__").and_then(|n| n.split_once("__"));
        let name =
            server.and_then(|(server, _)| server.strip_suffix(&chat.mark)?.strip_suffix('-'));
        name.is_some_and(|name| servers.names.contains(&name))
    }

    /// The session that has a secret
    pub fn session_of(&self, token: &str) -> Option<u64> {
        let is_it = |c: &Chat| !token.is_empty() && c.token == token;
        let mut chats = self.chats.iter().filter(|(_, c)| is_it(c));
        chats.next().map(|(key, _)| *key)
    }

    /// Whether it still exists, and can go on. What its agent shows can stay until then, even if the agent has ended
    /// for now, as there is nothing to do.
    pub fn is_alive(&self, key: u64) -> bool {
        let chat = self.chats.get(&key);
        chat.is_some_and(|c| !matches!(c.state, State::Broken(_)))
    }

    /// Whether the agent does something in it that nobody has stopped
    pub fn is_at_work(&self, key: u64) -> bool {
        let chat = self.chats.get(&key);
        chat.is_some_and(|c| c.state == State::Working && !c.is_stopping)
    }

    /// The name of the agent of a session, and that of the session
    pub fn names_of(&self, key: u64) -> Option<(String, String)> {
        let chat = self.chats.get(&key)?;
        let name = self.agent(&chat.agent).map_or(&chat.agent, |a| &a.name);
        Some((name.clone(), chat.title.clone()))
    }

    pub fn has_access(&self, key: u64, access: &Access) -> bool {
        self.grants(key).any(|a| a.covers(access))
    }

    pub fn grants(&self, key: u64) -> impl Iterator<Item = &Access> {
        let all = self.chats.get(&key).map(|c| c.grants.iter());
        all.into_iter().flatten().map(|g| &g.access)
    }

    /// Whether someone has allowed anything to any of them
    pub fn has_grants(&self) -> bool {
        self.chats.values().any(|c| !c.grants.is_empty())
    }

    fn ask_for(&mut self, key: u64, about: About) -> Result<Asked, String> {
        if !self.is_at_work(key) {
            return Err(NOT_NOW.to_owned());
        }
        if self.is_allowed(key, &about) {
            return Ok(Asked::Allowed);
        }
        let id = self.put_ask(TOOLS, Some(key), &Value::Null, about);
        Ok(Asked::Waits(id))
    }

    /// A tool needs to see or use something.
    pub fn ask_access(&mut self, key: u64, access: Access, why: &str) -> Result<Asked, String> {
        let why = words::line(&words::plain(why), 300);
        self.ask_for(key, About::Access { access, why })
    }

    /// A tool is about to change something.
    pub fn ask_change(&mut self, key: u64, deed: Deed, why: &str) -> Result<Asked, String> {
        let why = words::line(&words::plain(why), 300);
        self.ask_for(key, About::Change { deed, why })
    }

    /// Whether someone has to answer something
    pub fn has_asks(&self) -> bool {
        !self.asks.is_empty()
    }

    /// The agent doesn't wait for it any more.
    pub fn take_back(&mut self, ask: u64) {
        self.asks.retain(|a| a.connection != TOOLS || a.id != ask);
    }

    /// What people have decided since the last time
    pub fn take_orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.orders)
    }

    /// Questions of tools that nobody waits for any more, as the agent does nothing
    pub(crate) fn tidy_tools(&mut self) {
        let is_over =
            |a: &Ask| a.connection == TOOLS && !a.session.is_some_and(|key| self.is_at_work(key));
        let over: Vec<u64> = self
            .asks
            .iter()
            .filter(|a| is_over(a))
            .map(|a| a.id)
            .collect();
        if !over.is_empty() {
            self.cancel_asks(|a| over.contains(&a.id));
        }
    }

    // What was changed

    /// Remember a change. Returns its number.
    pub fn add_change(&mut self, key: u64, deed: Deed, can_undo: bool) -> u64 {
        let id = self.number();
        if let Some(chat) = self.chats.get_mut(&key) {
            chat.changes.push(Change {
                id,
                deed,
                can_undo,
                is_undone: false,
            });
            let more = chat.changes.len().saturating_sub(MOST_CHANGES);
            chat.changes.drain(..more);
        }
        id
    }

    pub fn set_undone(&mut self, key: u64, change: u64) {
        let chat = self.chats.get_mut(&key);
        let change = chat.and_then(|c| c.changes.iter_mut().find(|c| c.id == change));
        if let Some(change) = change {
            change.is_undone = true;
        }
    }

    pub fn changes(&self, key: u64) -> &[Change] {
        self.chats.get(&key).map_or(&[], |c| &c.changes)
    }

    /// Something couldn't be undone, which someone has wanted in the app.
    pub fn not_undone(&mut self, why: &str) {
        self.say(tr!("Couldn’t undo the change"), why);
    }

    /// Whether something is drawn on the screen for it
    pub fn set_drawings(&mut self, key: u64, has_any: bool) {
        if let Some(chat) = self.chats.get_mut(&key) {
            chat.has_drawings = has_any;
        }
    }
}

/// For tests of the tools, which are in another crate
#[doc(hidden)]
impl Engine {
    /// Have a session whose agent is at work, without one. Returns its secret.
    pub fn work_for_tests(&mut self, key: u64) -> String {
        self.chats.insert(
            key,
            Chat {
                state: State::Working,
                ..Chat::new("x".into(), "/".into(), None)
            },
        );
        self.servers_for(key);
        self.chats[&key].token.clone()
    }

    pub fn asks_for_tests(&self) -> Vec<u64> {
        self.asks.iter().map(|a| a.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, level: Level) -> Access {
        let (id, name) = (id.to_owned(), id.to_uppercase());
        Access::new(Scope::App { id, name }, level)
    }

    #[test]
    fn what_covers_what() {
        use Level::{Control, See};
        let desktop = |level| Access::new(Scope::Desktop, level);
        let windows = |level| Access::new(Scope::Windows, level);
        assert!(app("a", Control).covers(&app("a", See)));
        assert!(!app("a", See).covers(&app("a", Control)));
        assert!(!app("a", Control).covers(&app("b", See)));
        assert!(!app("a", Control).covers(&desktop(See)));
        assert!(desktop(See).covers(&app("a", See)) && !desktop(See).covers(&app("a", Control)));
        // Who can click anywhere can arrange windows with that, too.
        assert!(desktop(See).covers(&windows(See)) && !desktop(See).covers(&windows(Control)));
        for scope in [Scope::Windows, Scope::Drawing, Scope::Opening] {
            assert!(desktop(Control).covers(&Access::new(scope.clone(), Control)));
            assert!(!app("a", Control).covers(&Access::new(scope, See)));
        }
        // Settings are never a part of something else.
        for scope in [Scope::Settings, Scope::Domain("dock".into())] {
            assert!(!desktop(Control).covers(&Access::new(scope, See)));
        }
        let domain = |name: &str| Access::new(Scope::Domain(name.into()), Control);
        assert!(domain("dock").covers(&domain("dock")) && !domain("dock").covers(&domain("x")));
    }

    #[test]
    fn closing_is_always_asked() {
        let deed = |act| Deed::Window {
            window: "A".into(),
            act,
        };
        assert_eq!(deed(Act::Close).access(), None);
        assert!(deed(Act::Minimize).access().is_some());
    }

    #[test]
    fn servers_know_who_asks() {
        let servers = Servers {
            program: "/bin/x".into(),
            words: vec!["--mcp".into()],
            socket: "/run/s".into(),
            names: vec!["byo-a", "byo-b"],
        };
        let all = servers.show("secret", "0123");
        assert_eq!(all.as_array().unwrap().len(), 2);
        assert_eq!(all[1]["args"], json!(["--mcp", "byo-b"]));
        assert_eq!(all[1]["env"][1], json!({"name": TOKEN, "value": "secret"}));
    }
}
