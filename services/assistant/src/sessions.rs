//! The sessions of agents, for the app that shows them. The [`Engine`] does the work, here is only who hears what.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use byo::Prop;
use byo_acp::agents::Agent;
use byo_acp::engine::{Engine, Happening, Tell};
use byo_acp::news::{OBJECT, TYPE, Wish};
use byo_kit::out::{SharedOut, val};
use byo_kit::props::get;

const APP: &str = "org.byo.Agents";

/// The setting that says whether there are notifications
const NOTIFY: &str = "agents-notify";

pub struct Sessions {
    out: SharedOut,
    engine: Engine,
    /// Someone waits for something new: where the answer goes, and what they know already.
    waiting: Option<(u64, u64)>,
    /// The `app` objects of the app
    apps: BTreeSet<String>,
}

impl Sessions {
    pub fn new(out: SharedOut, tell: Tell, folder: PathBuf) -> Self {
        Self {
            engine: Engine::new(out.clone(), tell, folder, false),
            out,
            waiting: None,
            apps: BTreeSet::new(),
        }
    }

    pub fn begin(&self) {
        let notify = [
            val("domain", "agents"),
            val("key", "notify"),
            val("default", "true"),
        ];
        byo_kit::formats::observe(&self.out);
        self.out.batch(|em| {
            em.observe_many(&["app", "clipboard"])?;
            em.upsert(TYPE, OBJECT, &[] as &[Prop])?;
            em.upsert("setting", NOTIFY, &notify)
        });
    }

    pub fn agents(&self) -> &[Agent] {
        self.engine.agents()
    }

    fn respond(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    /// The firewall only lets the app through to this.
    pub fn request(&mut self, kind: &str, seq: u64, props: &[Prop]) {
        match kind {
            "news" => {
                let known = get(props, "known")
                    .and_then(|k| k.parse().ok())
                    .unwrap_or(0);
                if let Some((old, _)) = self.waiting.replace((seq, known)) {
                    self.respond("news", old, &[val("error", "replaced")]);
                }
                self.engine.set_watched(true);
            }
            "act" => {
                let wish = get(props, "data").map(serde_json::from_str::<Wish>);
                match wish {
                    Some(Ok(wish)) => {
                        self.engine.wish(wish);
                        self.respond("act", seq, &[]);
                    }
                    Some(Err(e)) => self.respond("act", seq, &[val("error", e.to_string())]),
                    None => self.respond("act", seq, &[val("error", "no-data")]),
                }
            }
            _ => self.respond(kind, seq, &[val("error", "unhandled")]),
        }
    }

    /// An `app` object is there, with this ID of its app, or it is gone.
    pub fn app(&mut self, id: &str, app: Option<&str>) {
        if app == Some(APP) {
            self.apps.insert(id.to_owned());
        } else if self.apps.remove(id) && self.apps.is_empty() {
            // Nobody hears the answer any more.
            self.waiting = None;
            self.engine.set_watched(false);
        }
    }

    pub fn hear(&mut self, what: Happening) {
        self.engine.hear(what);
    }

    /// `None` if it isn't about something of this
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Option<bool> {
        if id == NOTIFY {
            if kind == "change" {
                self.engine
                    .set_notifies(get(props, "value") != Some("false"));
            }
            return Some(true);
        }
        self.engine.event(kind, id)
    }

    /// To be called after something has happened
    pub fn tick(&mut self) {
        self.engine.tick();
        let Some((seq, known)) = self.waiting else {
            return;
        };
        let news = self.engine.news(known);
        if news.is_empty() {
            return;
        }
        self.waiting = None;
        match serde_json::to_string(&news) {
            Ok(data) => self.respond("news", seq, &[val("data", data)]),
            Err(e) => {
                tracing::error!("can't tell the news: {e}");
                self.respond("news", seq, &[val("error", "failed")]);
            }
        }
    }

    pub fn wait(&self) -> Duration {
        self.engine.wait()
    }

    pub fn end(&mut self) {
        self.engine.save();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use byo_acp::news::News;
    use byo_kit::out::test_out;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("byo-assistant-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    /// What the last answer has in it
    fn news(out: &str) -> Option<News> {
        let commands = out.split("\u{1b}_B").skip(1);
        let commands = commands.map(|c| c.split("\u{1b}\\").next().unwrap_or_default());
        commands
            .flat_map(|c| byo::parser::parse(c).unwrap())
            .find_map(|c| match c {
                byo::Command::Response { kind, props, .. } if kind.as_str() == "news" => {
                    get(&props, "data").map(|d| serde_json::from_str(d).unwrap())
                }
                _ => None,
            })
    }

    #[test]
    fn whoever_asks_hears_it() {
        let (out, take) = test_out();
        let place = folder("hears");
        let mut sessions = Sessions::new(out, Arc::new(|_| true), place.clone());
        sessions.begin();
        assert!(take().contains("+agent-sessions sessions"));
        sessions.app("agents:main", Some(APP));
        sessions.request("news", 0, &[val("known", "0")]);
        sessions.tick();
        let all = news(&take()).unwrap();
        assert!(all.is_all && all.agents.is_some_and(|a| a.len() > 3));

        // Then only once there is something
        sessions.request("news", 1, &[val("known", all.number.to_string())]);
        sessions.tick();
        assert_eq!(take(), "");
        let wish = Wish::Make {
            key: 7,
            agent: "x".into(),
            folder: "/".into(),
            session: None,
        };
        let data = serde_json::to_string(&wish).unwrap();
        sessions.request("act", 0, &[val("data", data)]);
        sessions.tick();
        let some = news(&take()).unwrap();
        assert!(!some.is_all && some.chats[0].key == 7);

        // Another one takes over.
        sessions.request("news", 2, &[]);
        sessions.request("news", 3, &[]);
        assert!(take().contains(".news 2 error=replaced"));
        sessions.app("agents:main", None);
        sessions.tick();
        assert!(news(&take()).is_none());

        sessions.request("act", 1, &[val("data", "{}")]);
        assert!(take().contains(".act 1 error="));
        sessions.request("obey", 1, &[]);
        assert!(take().contains("error=unhandled"));
        let _ = std::fs::remove_dir_all(place);
    }
}
