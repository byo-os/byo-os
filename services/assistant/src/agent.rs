//! Having an agent write something. It must not do anything else: it works in an empty folder of its own, gets no
//! tools from us, and whatever it asks for is refused. See “Agents” in `ASSISTANT.md` for what that can't promise.

use std::collections::BTreeSet;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo_acp::agents::Agent;
use byo_acp::rpc::{self, Connection, Event, Failure, Message};
use byo_acp::session::{Knob, Setting, Talk};
use byo_acp::words;
use serde_json::{Value, json};

use crate::local::Model;
use crate::prompts::{LONGEST_ANSWER, Prompt};
use crate::web::Stop;
use byo_kit::tr;

/// It may have to be downloaded first.
const PATIENCE: Duration = Duration::from_secs(300);

/// How often to look whether someone has stopped it
const OFTEN: Duration = Duration::from_millis(200);

/// Modes in which agents don't change anything, the best ones first
const CALM: [&str; 5] = ["read-only", "readonly", "plan", "ask", "chat"];

/// The names of the least effort, the least one first
const LEAST: [&str; 5] = ["none", "off", "minimal", "low", "default"];

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// Only say which models there are.
    Look,
    Write {
        model: String,
        effort: String,
        prompt: Prompt,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum Act {
    Ask(&'static str, Value),
    Answer(Value, Result<Value, Failure>),
    Text(String),
    Models(Vec<Model>),
    Done,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Hello,
    New,
    Options,
    Prompt,
}

/// What is said to an agent, one thing after the other
struct Errand {
    agent: String,
    name: String,
    folder: PathBuf,
    what: What,
    step: Step,
    session: String,
    /// What it says about its options
    talk: Talk,
    /// Options that were chosen already
    done: BTreeSet<String>,
    text: String,
}

fn is_in(name: &str, all: &[&str]) -> Option<usize> {
    let name = name.to_lowercase().replace([' ', '_'], "-");
    all.iter().position(|n| *n == name)
}

impl Errand {
    fn new(agent: &Agent, folder: &Path, what: What) -> Self {
        Self {
            agent: agent.id.clone(),
            name: agent.name.clone(),
            folder: folder.to_owned(),
            what,
            step: Step::Hello,
            session: String::new(),
            talk: Talk::default(),
            done: BTreeSet::new(),
            text: String::new(),
        }
    }

    fn begin() -> Act {
        // It isn't offered to read or write files, or to run commands.
        let hello = json!({
            "protocolVersion": 1,
            "clientCapabilities": {},
            "clientInfo": {
                "name": "byo-assistant",
                "title": "Writing Tools",
                "version": env!("CARGO_PKG_VERSION"),
            },
        });
        Act::Ask("initialize", hello)
    }

    fn new_session(&self) -> Act {
        let mut params = json!({"cwd": self.folder.to_string_lossy(), "mcpServers": []});
        // Its adapter gives these to it. Others have nothing like that.
        if self.agent == "claude" {
            let options = json!({
                "tools": [],
                "settingSources": [],
                "strictMcpConfig": true,
                "persistSession": false,
            });
            params["_meta"] = json!({"claudeCode": {"options": options}});
        }
        Act::Ask("session/new", params)
    }

    fn knob(&self, category: &str) -> Option<&Knob> {
        self.talk.knobs.iter().find(|k| k.category == category)
    }

    /// What an option should be, if it can be that and isn't yet
    fn wanted(&self, knob: &Knob) -> Option<String> {
        let Setting::One { value, choices } = &knob.setting else {
            return None;
        };
        let What::Write { model, effort, .. } = &self.what else {
            return None;
        };
        let has = |wanted: &str| {
            let found = choices.iter().find(|(id, ..)| id == wanted);
            found.map(|(id, ..)| id.clone())
        };
        let best = |names: &[&str]| {
            let rank = |(id, name, _): &&(String, String, String)| {
                is_in(id, names)
                    .or(is_in(name, names))
                    .unwrap_or(usize::MAX)
            };
            let best = choices.iter().min_by_key(rank)?;
            (rank(&best) < usize::MAX).then(|| best.0.clone())
        };
        let wanted = match knob.category.as_str() {
            "model" => has(model),
            "thought_level" if effort.is_empty() => best(&LEAST),
            "thought_level" => has(effort),
            "mode" => best(&CALM),
            _ => None,
        };
        wanted.filter(|w| w != value)
    }

    /// Choose the next option, or say what it is about.
    fn go_on(&mut self) -> Act {
        // The mode last: another model could bring back its own.
        for category in ["model", "thought_level", "mode"] {
            let Some(knob) = self.knob(category) else {
                continue;
            };
            let Some(value) = self.wanted(knob) else {
                continue;
            };
            let id = knob.id.clone();
            if !self.done.insert(category.to_owned()) {
                continue;
            }
            self.step = Step::Options;
            return match id {
                Some(id) => Act::Ask(
                    "session/set_config_option",
                    json!({"sessionId": self.session, "configId": id, "value": value}),
                ),
                None => {
                    // The answer to this has nothing in it.
                    self.talk.set_mode(&value);
                    let params = json!({"sessionId": self.session, "modeId": value});
                    Act::Ask("session/set_mode", params)
                }
            };
        }
        let What::Write { prompt, .. } = &self.what else {
            return Act::Models(self.models());
        };
        self.step = Step::Prompt;
        let mut text = json!([{"type": "text", "text": prompt.as_one()}]);
        if let (false, Some(all)) = (prompt.picture.is_empty(), text.as_array_mut()) {
            let data = BASE64.encode(&prompt.picture);
            all.push(json!({"type": "image", "mimeType": "image/png", "data": data}));
        }
        Act::Ask(
            "session/prompt",
            json!({"sessionId": self.session, "prompt": text}),
        )
    }

    fn models(&self) -> Vec<Model> {
        let choices = |category: &str| match self.knob(category).map(|k| &k.setting) {
            Some(Setting::One { choices, .. }) => choices.clone(),
            _ => Vec::new(),
        };
        let efforts: Vec<_> = choices("thought_level").into_iter().map(|c| c.0).collect();
        let model = |(id, name, _): (String, String, String)| Model {
            name: match words::line(&name, 60) {
                none if none.is_empty() => id.clone(),
                name => name,
            },
            id,
            is_remote: true,
            efforts: efforts.clone(),
            ..Model::default()
        };
        choices("model").into_iter().map(model).collect()
    }

    fn hear(&mut self, message: Message) -> Vec<Act> {
        match message {
            Message::Notice { method, params } if method == "session/update" => {
                self.update(&params["update"])
            }
            Message::Notice { .. } => Vec::new(),
            Message::Request { id, method, params } => {
                vec![Act::Answer(id, refuse(&method, &params))]
            }
            Message::Answer { result: Err(e), .. } => {
                if self.step == Step::Options {
                    // It works without that, too: whatever it asks for is refused anyway.
                    return vec![self.go_on()];
                }
                let why = match e.code {
                    rpc::NEEDS_LOGIN => tr!(
                        "You aren’t signed in to {name}. Sign in to {name} in Agents.",
                        name = self.name
                    ),
                    _ => words::line(&words::reveal(&e.message), 200),
                };
                vec![Act::Failed(why)]
            }
            Message::Answer {
                result: Ok(result), ..
            } => self.answered(&result),
        }
    }

    fn answered(&mut self, result: &Value) -> Vec<Act> {
        match self.step {
            Step::Hello => {
                if result["protocolVersion"] != 1 {
                    let why = tr!(
                        "{name} uses another version of the protocol.",
                        name = self.name
                    );
                    return vec![Act::Failed(why)];
                }
                let pictures = &result["agentCapabilities"]["promptCapabilities"]["image"];
                let has_picture =
                    matches!(&self.what, What::Write { prompt, .. } if !prompt.picture.is_empty());
                if has_picture && *pictures != true {
                    let why = tr!("{name} can’t see images.", name = self.name);
                    return vec![Act::Failed(why)];
                }
                self.step = Step::New;
                vec![self.new_session()]
            }
            Step::New => {
                result["sessionId"]
                    .as_str()
                    .unwrap_or_default()
                    .clone_into(&mut self.session);
                self.talk.begin(result);
                vec![self.go_on()]
            }
            Step::Options => {
                self.talk.set_knobs(&result["configOptions"]);
                vec![self.go_on()]
            }
            Step::Prompt => match result["stopReason"].as_str() {
                Some("end_turn") => vec![Act::Done],
                Some("refusal") => vec![Act::Failed(tr!(
                    "{name} declined to do this.",
                    name = self.name
                ))],
                Some("max_tokens") => vec![Act::Failed(tr!("The answer is too long.").to_owned())],
                _ => vec![Act::Failed(tr!(
                    "{name} stopped before it was done.",
                    name = self.name
                ))],
            },
        }
    }

    fn update(&mut self, update: &Value) -> Vec<Act> {
        if self.step != Step::Prompt {
            return Vec::new();
        }
        match update["sessionUpdate"].as_str().unwrap_or_default() {
            "agent_message_chunk" => {
                self.text += update["content"]["text"].as_str().unwrap_or_default();
                match self.text.len() > LONGEST_ANSWER {
                    true => vec![Act::Failed(tr!("The answer is too long.").to_owned())],
                    false => vec![Act::Text(self.text.clone())],
                }
            }
            // What it said before was about what it wants to do.
            "tool_call" => {
                self.text.clear();
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}

/// Nothing is ever allowed here, and nobody is asked either.
fn refuse(method: &str, params: &Value) -> Result<Value, Failure> {
    match method {
        "session/request_permission" => {
            let options = params["options"].as_array().into_iter().flatten();
            let mut options = options.filter(|o| o["kind"] == "reject_once");
            Ok(match options.find_map(|o| o["optionId"].as_str()) {
                Some(id) => json!({"outcome": {"outcome": "selected", "optionId": id}}),
                None => json!({"outcome": {"outcome": "cancelled"}}),
            })
        }
        "elicitation/create" => Ok(json!({"action": "decline"})),
        _ => Err(Failure::new(rpc::NOT_FOUND, "Method not found")),
    }
}

/// An empty folder that nobody else can look into, and that is gone afterwards
struct Folder(PathBuf);

impl Folder {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let place = runtime
            .filter(|r| r.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = place.join(format!("byo-writing-{}-{next}", std::process::id()));
        // It fails if there is something already, which could be of someone else.
        DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub enum Outcome {
    Text(String),
    Models(Vec<Model>),
}

/// Start the agent, and end it afterwards. `tell` gets all of the answer that there is so far.
pub fn run(
    agent: &Agent,
    what: What,
    stop: &Stop,
    tell: &mut dyn FnMut(&str),
) -> Result<Outcome, String> {
    let folder = Folder::new().map_err(|e| e.to_string())?;
    let (launch, _) = agent
        .launch(Some(folder.0.clone()))
        .ok_or_else(|| tr!("{name} isn’t installed.", name = agent.name))?;
    let (sender, events) = mpsc::channel();
    let hear = move |event| sender.send(event).is_ok();
    let mut connection = Connection::start(&launch, hear).map_err(|e| e.to_string())?;
    let mut errand = Errand::new(agent, &folder.0, what);
    let end = Instant::now() + PATIENCE;
    let mut acts = vec![Errand::begin()];
    loop {
        for act in acts.drain(..) {
            match act {
                Act::Ask(method, params) => {
                    connection.request(method, params);
                }
                Act::Answer(id, result) => connection.answer(&id, result),
                Act::Text(text) => tell(&text),
                Act::Models(models) => return Ok(Outcome::Models(models)),
                Act::Done => return Ok(Outcome::Text(errand.text)),
                Act::Failed(why) => return Err(why),
            }
        }
        acts = match events.recv_timeout(OFTEN) {
            Ok(Event::Message(message)) => errand.hear(message),
            Ok(Event::Ended(why)) => return Err(words::line(&words::reveal(&why), 200)),
            Err(RecvTimeoutError::Disconnected) => return Err(tr!("The agent quit.").to_owned()),
            Err(RecvTimeoutError::Timeout) => Vec::new(),
        };
        if stop.is_stopped() {
            return Err(String::new());
        }
        if Instant::now() > end {
            return Err(tr!("{name} took too long.", name = agent.name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errand(id: &str, what: What) -> Errand {
        let agent = Agent {
            id: id.into(),
            name: "Ada".into(),
            ..Agent::default()
        };
        Errand::new(&agent, Path::new("/empty"), what)
    }

    fn write(model: &str, effort: &str) -> What {
        let prompt = Prompt {
            system: "Do it".into(),
            text: "abc".into(),
            picture: Vec::new(),
        };
        What::Write {
            model: model.into(),
            effort: effort.into(),
            prompt,
        }
    }

    fn ok(result: Value) -> Message {
        let id = json!(1);
        Message::Answer {
            id,
            result: Ok(result),
        }
    }

    fn options(model: &str, effort: &str, mode: &str) -> Value {
        let select = |id: &str, category: &str, value: &str, all: &[&str]| {
            let all: Vec<_> = all.iter().map(|v| json!({"value": v, "name": v})).collect();
            json!({"id": id, "name": id, "category": category, "type": "select",
                   "currentValue": value, "options": all})
        };
        json!([
            select("model", "model", model, &["big", "small"]),
            select(
                "effort",
                "thought_level",
                effort,
                &["default", "low", "high"]
            ),
            select("mode", "mode", mode, &["build", "Plan"]),
        ])
    }

    #[test]
    fn it_only_writes() {
        let mut e = errand("claude", write("small", ""));
        let Act::Ask("initialize", hello) = Errand::begin() else {
            panic!("it says hello first");
        };
        assert_eq!(hello["clientCapabilities"], json!({}));
        let acts = e.hear(ok(json!({"protocolVersion": 1})));
        let [Act::Ask("session/new", new)] = acts.as_slice() else {
            panic!("{acts:?}");
        };
        assert_eq!(
            (&new["cwd"], &new["mcpServers"]),
            (&json!("/empty"), &json!([]))
        );
        assert_eq!(new["_meta"]["claudeCode"]["options"]["tools"], json!([]));

        let mut acts = e.hear(ok(
            json!({"sessionId": "s", "configOptions": options("big", "high", "build")}),
        ));
        let chosen = [("model", "small"), ("effort", "low"), ("mode", "Plan")];
        let mut now = ["big", "high", "build"];
        for (i, (id, value)) in chosen.into_iter().enumerate() {
            let params = json!({"sessionId": "s", "configId": id, "value": value});
            assert_eq!(acts, [Act::Ask("session/set_config_option", params)]);
            now[i] = value;
            let options = options(now[0], now[1], now[2]);
            acts = e.hear(ok(json!({ "configOptions": options })));
        }
        let [Act::Ask("session/prompt", prompt)] = acts.as_slice() else {
            panic!("{acts:?}");
        };
        assert_eq!(prompt["prompt"][0]["text"], "Do it\n\nabc");

        let say = |text: &str| Message::Notice {
            method: "session/update".into(),
            params: json!({"update": {"sessionUpdate": "agent_message_chunk",
                                      "content": {"type": "text", "text": text}}}),
        };
        assert_eq!(e.hear(say("I look")), [Act::Text("I look".into())]);
        let call = Message::Notice {
            method: "session/update".into(),
            params: json!({"update": {"sessionUpdate": "tool_call", "toolCallId": "t"}}),
        };
        assert!(e.hear(call).is_empty());
        e.hear(say("Yes"));
        assert_eq!(e.hear(ok(json!({"stopReason": "end_turn"}))), [Act::Done]);
        assert_eq!(e.text, "Yes");
    }

    #[test]
    fn nothing_is_allowed() {
        let options = json!([{"optionId": "a", "kind": "allow_always"}, {"optionId": "n", "kind": "reject_once"}]);
        let answer = refuse("session/request_permission", &json!({ "options": options })).unwrap();
        assert_eq!(answer["outcome"]["optionId"], "n");
        let options = json!([{"optionId": "a", "kind": "allow_once"}]);
        let answer = refuse("session/request_permission", &json!({ "options": options })).unwrap();
        assert_eq!(answer["outcome"]["outcome"], "cancelled");
        for method in ["fs/read_text_file", "fs/write_text_file", "terminal/create"] {
            assert_eq!(refuse(method, &json!({})).unwrap_err().code, rpc::NOT_FOUND);
        }
    }

    #[test]
    fn older_agents_and_models() {
        let modes = json!({"currentModeId": "code", "availableModes": [
            {"id": "code", "name": "Code"}, {"id": "x1", "name": "Read Only"}]});
        let mut e = errand("x", write("", ""));
        e.hear(ok(json!({"protocolVersion": 1})));
        let acts = e.hear(ok(json!({"sessionId": "s", "modes": modes})));
        let params = json!({"sessionId": "s", "modeId": "x1"});
        assert_eq!(acts, [Act::Ask("session/set_mode", params)]);
        assert!(matches!(
            e.hear(ok(json!({})))[..],
            [Act::Ask("session/prompt", _)]
        ));

        let mut e = errand("x", What::Look);
        e.hear(ok(json!({"protocolVersion": 1})));
        let options = options("big", "low", "build");
        let acts = e.hear(ok(json!({"sessionId": "s", "configOptions": options})));
        let [Act::Models(models)] = acts.as_slice() else {
            panic!("{acts:?}");
        };
        assert_eq!(models[1].id, "small");
        assert_eq!(models[1].efforts, ["default", "low", "high"]);

        let mut e = errand("x", What::Look);
        let acts = e.hear(ok(json!({"protocolVersion": 2})));
        assert!(matches!(acts[..], [Act::Failed(_)]));
    }

    #[test]
    fn a_folder_for_it() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new().unwrap();
        let mode = folder.0.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let path = folder.0.clone();
        drop(folder);
        assert!(!path.exists());
    }
}
