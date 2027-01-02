//! What the engine and those who show what it does tell each other, as JSON.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::agents::Agent;
use crate::asks::{Ask, Entered};
use crate::compose::Message;
use crate::pty::Exit;
use crate::session::{Item, Knob, Offer, Plan, Setting, Usage};
use crate::tools::{Access, Change, Grant};

/// The object that has them, and its type
pub const TYPE: &str = "agent-sessions";
pub const OBJECT: &str = "sessions";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum State {
    /// It is only known here. The agent doesn't have it open.
    Asleep,
    Starting,
    Ready,
    Working,
    /// Someone has to sign in to the agent.
    SignedOut,
    /// It doesn't go on, and why
    Broken(String),
}

/// A way to sign in
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Method {
    pub id: String,
    pub name: String,
    pub about: String,
    /// More arguments and variables for the agent, which asks in a terminal then
    pub terminal: Option<(Vec<String>, Vec<(String, String)>)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Abilities {
    pub loads: bool,
    pub resumes: bool,
    pub lists: bool,
    pub closes: bool,
    pub pictures: bool,
    pub signs_out: bool,
}

/// An agent that runs
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub agent: String,
    pub can: Abilities,
    pub methods: Vec<Method>,
}

/// Everything about a session but what was said
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Head {
    pub agent: String,
    #[serde(with = "lossy")]
    pub folder: PathBuf,
    pub session: Option<String>,
    pub link: Option<u64>,
    pub state: State,
    /// Since when it does what it does, in milliseconds since 1970
    pub since: i64,
    pub title: String,
    pub time: i64,
    pub is_unread: bool,
    pub is_stopping: bool,
    /// What is sent once the agent is done
    pub queue: Vec<String>,
    /// What was written, but not sent, when the app was closed
    pub draft: String,
    pub plans: Vec<(String, Plan)>,
    pub offers: Vec<Offer>,
    pub knobs: Vec<Knob>,
    pub usage: Option<Usage>,
    /// What our tools may do for it on this computer
    pub grants: Vec<Grant>,
    /// What they have changed
    pub changes: Vec<Change>,
    /// Something is drawn on the screen.
    pub has_drawings: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ChatNews {
    pub key: u64,
    pub head: Option<Head>,
    /// The items from before don't count any more.
    pub is_all: bool,
    pub items: Vec<Item>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TerminalNews {
    pub number: u64,
    pub command: String,
    pub exit: Option<Exit>,
    /// What was written before doesn't count any more.
    pub is_all: bool,
    #[serde(with = "bytes")]
    pub data: Vec<u8>,
}

/// Someone is signing in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Login {
    pub link: u64,
    pub error: String,
    pub is_waiting: bool,
    /// What runs in a terminal for it
    pub command: Option<String>,
}

/// Things that are only said once
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Notice {
    /// A title, and more about it
    Tell(String, String),
    /// These weren't sent, as someone has stopped the agent.
    Returned(u64, Vec<Message>),
    /// Someone has clicked a task or a notification.
    Show(u64),
}

/// What is different since the last time
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct News {
    /// To be said when asking for the next ones
    pub number: u64,
    /// Nothing from before counts any more.
    pub is_all: bool,
    pub chats: Vec<ChatNews>,
    pub gone: Vec<u64>,
    pub links: Option<BTreeMap<u64, Link>>,
    pub asks: Option<Vec<Ask>>,
    pub agents: Option<Vec<Agent>>,
    pub has_login: bool,
    /// If `has_login`: how that is now
    pub login: Option<Login>,
    /// What the terminal for it should show
    #[serde(with = "bytes")]
    pub login_data: Vec<u8>,
    pub terminals: Vec<TerminalNews>,
    pub gone_terminals: Vec<u64>,
    pub notices: Vec<Notice>,
}

impl News {
    pub fn is_empty(&self) -> bool {
        let has_lists = self.links.is_some() || self.asks.is_some() || self.agents.is_some();
        !self.is_all
            && !has_lists
            && !self.has_login
            && self.chats.is_empty()
            && self.gone.is_empty()
            && self.login_data.is_empty()
            && self.terminals.is_empty()
            && self.gone_terminals.is_empty()
            && self.notices.is_empty()
    }
}

/// What someone wants. Sessions are known by numbers that the one who makes them chooses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Wish {
    /// A session: a new one, or one of the agent
    Make {
        key: u64,
        agent: String,
        #[serde(with = "lossy")]
        folder: PathBuf,
        session: Option<String>,
    },
    Begin(u64),
    Send(u64, Message),
    Stop(u64),
    Forget(u64),
    /// Which one is shown, and whether its window is the active one
    Look(Option<u64>, bool),
    /// What was written, but not sent
    Draft(u64, String),
    /// One of the buttons, and what was entered above them
    Answer(u64, usize, Vec<Entered>),
    /// An option of a session, by its ID, or the mode
    Set(u64, Option<String>, Setting),
    /// List the sessions that the agent has, of a folder.
    Earlier(String, #[serde(with = "lossy")] PathBuf),
    SignIn(u64),
    SignInWith(u64, usize),
    NoSignIn,
    /// Typed into the terminal for signing in
    Type(#[serde(with = "bytes")] Vec<u8>),
    /// How large a terminal is. `None` is the one for signing in.
    Resize(Option<u64>, u16, u16),
    SignOut(u64),
    /// Those that someone has added
    Agents(Vec<Agent>),
    /// Our tools may not do that for a session any more.
    Revoke(u64, Access),
    /// Undo one of its changes.
    Undo(u64, u64),
    /// Clear what it has drawn on the screen.
    ClearDrawings(u64),
}

/// Paths that aren't text can't be told completely.
pub(crate) mod lossy {
    use std::path::{Path, PathBuf};

    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(path: &Path, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&path.to_string_lossy())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<PathBuf, D::Error> {
        String::deserialize(from).map(PathBuf::from)
    }
}

pub(crate) mod lossy_option {
    use std::path::PathBuf;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(path: &Option<PathBuf>, to: S) -> Result<S::Ok, S::Error> {
        let path = path.as_ref().map(|p| p.to_string_lossy());
        path.serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<PathBuf>, D::Error> {
        Ok(Option::<String>::deserialize(from)?.map(PathBuf::from))
    }
}

/// In base64
pub(crate) mod bytes {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(data: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&STANDARD.encode(data))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(from)?;
        STANDARD.decode(text).map_err(Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::asks::{self, About};
    use crate::compose::Attachment;

    fn again<T: Serialize + for<'a> Deserialize<'a>>(what: &T) -> T {
        serde_json::from_str(&serde_json::to_string(what).unwrap()).unwrap()
    }

    #[test]
    fn there_and_back() {
        let message = Message {
            text: "a “b”\n".into(),
            with: vec![
                Attachment::File("/a b".into()),
                Attachment::Picture("image/png".into(), vec![0, 255]),
            ],
        };
        let wishes = [
            Wish::Send(1, message),
            Wish::NoSignIn,
            Wish::Look(None, true),
            Wish::Type(vec![3]),
            Wish::Set(2, None, Setting::Flag(true)),
        ];
        assert_eq!(again(&wishes.to_vec()), wishes);

        // Numbers without limits are something that JSON doesn't have.
        let schema = json!({"properties": {"n": {"type": "number", "minimum": 1}}});
        let fields = asks::fields(&schema).unwrap();
        let ask = Ask {
            id: 1,
            connection: 2,
            session: None,
            request: json!("x"),
            about: About::Form {
                message: String::new(),
                fields,
            },
        };
        assert_eq!(again(&ask), ask);
        let news = News {
            links: Some(BTreeMap::from([(
                7,
                Link {
                    agent: "a".into(),
                    can: Abilities::default(),
                    methods: Vec::new(),
                },
            )])),
            ..News::default()
        };
        assert!(again(&news).links.unwrap().contains_key(&7));
        assert!(!news.is_empty() && News::default().is_empty());
    }
}
