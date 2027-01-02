//! A conversation with an agent: what `session/update` says, put together.
//!
//! Everything in it comes from the agent, and is only data here.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::words;
use byo_kit::tr;

/// More than that in one message is cut, as nobody reads it, and every part of it has to be drawn.
const LONGEST: usize = 2 << 20;

/// So many things that were said or done are kept.
const MOST_ITEMS: usize = 5000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub kind: String,
    /// In base64
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Piece {
    Text(String),
    Picture(Picture),
    /// What a file is called, and where it is
    Link(String, String),
    /// `None` for a new file
    Diff {
        path: String,
        old: Option<String>,
        new: String,
    },
    /// The ID of one that we run
    Terminal(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Pending,
    Running,
    Done,
    Failed,
    /// Someone has stopped the agent before it was done.
    Stopped,
}

impl Status {
    fn read(name: &str) -> Option<Self> {
        Some(match name {
            "pending" => Self::Pending,
            "in_progress" => Self::Running,
            "completed" => Self::Done,
            "failed" => Self::Failed,
            _ => return None,
        })
    }

    pub fn is_over(self) -> bool {
        !matches!(self, Self::Pending | Self::Running)
    }
}

/// Something that the agent does
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    pub id: String,
    pub title: String,
    pub name: String,
    pub kind: String,
    pub status: Status,
    pub pieces: Vec<Piece>,
    pub places: Vec<(String, Option<u64>)>,
    pub input: Value,
    pub output: Value,
}

impl Tool {
    /// Those that are missing stay as they were.
    pub fn update(&mut self, value: &Value) {
        let text = |name: &str| value[name].as_str().map(str::to_owned);
        if let Some(title) = text("title") {
            self.title = title;
        }
        if let Some(name) = text("name") {
            self.name = name;
        }
        // Claude Code says it there.
        if let Some(name) = value["_meta"]["claudeCode"]["toolName"].as_str() {
            self.name = name.to_owned();
        }
        if let Some(kind) = text("kind") {
            self.kind = kind;
        }
        if let Some(status) = value["status"].as_str().and_then(Status::read) {
            self.status = status;
        }
        if let Some(content) = value["content"].as_array() {
            self.pieces = content.iter().filter_map(piece).collect();
        }
        if let Some(places) = value["locations"].as_array() {
            let place = |v: &Value| Some((v["path"].as_str()?.to_owned(), v["line"].as_u64()));
            self.places = places.iter().filter_map(place).collect();
        }
        for (own, name) in [
            (&mut self.input, "rawInput"),
            (&mut self.output, "rawOutput"),
        ] {
            if !value[name].is_null() {
                own.clone_from(&value[name]);
            }
        }
    }

    pub fn read(value: &Value) -> Self {
        let mut tool = Self {
            id: value["toolCallId"].as_str().unwrap_or_default().to_owned(),
            ..Self::default()
        };
        tool.update(value);
        tool
    }

    /// The command that it runs, if it says so in one of the ways that agents do.
    pub fn command(&self) -> Option<String> {
        let words = |value: &Value| {
            let words = value.as_array()?.iter().map(Value::as_str);
            let words: Vec<String> = words.map(|w| Some(w?.to_owned())).collect::<Option<_>>()?;
            let (first, rest) = words.split_first()?;
            Some(words::command(first, rest))
        };
        ["command", "cmd"].iter().find_map(|name| {
            let value = &self.input[*name];
            value.as_str().map(str::to_owned).or_else(|| words(value))
        })
    }

    pub fn has_terminal(&self, id: &str) -> bool {
        self.pieces
            .iter()
            .any(|p| matches!(p, Piece::Terminal(t) if t == id))
    }

    /// The server and the name of a tool of one, as many agents write it: `mcp__server__some_tool`. This is only for how
    /// it looks, as others can have such names, too. See `Engine::is_own_tool`.
    pub fn of_server(&self) -> Option<(&str, &str)> {
        let name = [&self.name, &self.title].into_iter();
        let mut rest = name.filter_map(|n| n.trim().strip_prefix("mcp__"));
        rest.next()?.split_once("__")
    }

    /// There is something in it that one wants to see at once.
    pub fn is_interesting(&self) -> bool {
        // An agent that uses the computer looks at it all the time, and people see it anyway.
        if self
            .of_server()
            .is_some_and(|(s, _)| s.starts_with("byo-computer-"))
        {
            return false;
        }
        let is_it = |p: &Piece| {
            matches!(
                p,
                Piece::Diff { .. } | Piece::Terminal(_) | Piece::Picture(_)
            )
        };
        self.pieces.iter().any(is_it)
    }
}

/// A `ContentBlock`
fn content(value: &Value) -> Option<Piece> {
    let text = |name: &str| value[name].as_str().unwrap_or_default().to_owned();
    Some(match value["type"].as_str()? {
        "text" => Piece::Text(value["text"].as_str()?.to_owned()),
        "image" => Piece::Picture(Picture {
            kind: text("mimeType"),
            data: value["data"].as_str()?.to_owned(),
        }),
        "resource_link" => {
            let name = value["title"].as_str().or(value["name"].as_str());
            Piece::Link(name.unwrap_or_default().to_owned(), text("uri"))
        }
        "resource" => {
            let resource = &value["resource"];
            let uri = resource["uri"].as_str().unwrap_or_default().to_owned();
            match resource["text"].as_str() {
                Some(text) if uri.is_empty() => Piece::Text(text.to_owned()),
                _ => Piece::Link(String::new(), uri),
            }
        }
        "audio" => Piece::Text(tr!("(Audio, {kind})", kind = text("mimeType"))),
        _ => return None,
    })
}

/// A `ToolCallContent`
fn piece(value: &Value) -> Option<Piece> {
    Some(match value["type"].as_str()? {
        "content" => return content(&value["content"]),
        "diff" => Piece::Diff {
            path: value["path"].as_str()?.to_owned(),
            old: value["oldText"].as_str().map(str::to_owned),
            new: value["newText"].as_str()?.to_owned(),
        },
        "terminal" => Piece::Terminal(value["terminalId"].as_str()?.to_owned()),
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Content {
    /// What someone has asked, and what was attached to it
    Question {
        text: String,
        with: Vec<String>,
    },
    Answer {
        text: String,
        pieces: Vec<Piece>,
    },
    Thought(String),
    Tool(Box<Tool>),
    /// Something that we say about it. The flag is for what went wrong.
    Note(String, bool),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    /// Another one whenever it has changed
    pub version: u64,
    pub content: Content,
    /// Whether someone has opened or closed it
    pub is_open: Option<bool>,
    /// The `messageId`, if there is one
    message: Option<String>,
}

impl Item {
    /// About how many bytes it has
    pub(crate) fn size(&self) -> usize {
        let piece = |p: &Piece| match p {
            Piece::Text(text) | Piece::Terminal(text) => text.len(),
            Piece::Picture(picture) => picture.data.len(),
            Piece::Link(name, uri) => name.len() + uri.len(),
            Piece::Diff { old, new, .. } => old.as_ref().map_or(0, String::len) + new.len(),
        };
        let pieces = |all: &[Piece]| all.iter().map(piece).sum::<usize>();
        100 + match &self.content {
            Content::Question { text, .. } | Content::Thought(text) | Content::Note(text, _) => {
                text.len()
            }
            Content::Answer { text, pieces: all } => text.len() + pieces(all),
            Content::Tool(tool) => pieces(&tool.pieces) + 1000,
        }
    }

    pub fn shows_all(&self) -> bool {
        self.is_open.unwrap_or(match &self.content {
            Content::Tool(tool) => tool.is_interesting(),
            _ => false,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub text: String,
    pub status: Status,
    pub is_important: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Plan {
    Steps(Vec<Step>),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub name: String,
    pub about: String,
    /// What can be written after it
    pub hint: String,
}

/// What can be chosen: a value, its name and what it means
pub type Choice = (String, String, String);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Setting {
    One { value: String, choices: Vec<Choice> },
    Flag(bool),
}

/// An option of the session, such as the model
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Knob {
    /// `None` is for the modes that older agents have.
    pub id: Option<String>,
    pub name: String,
    pub category: String,
    pub setting: Setting,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub used: u64,
    pub size: u64,
    /// Such as "$0.12"
    pub cost: String,
}

#[derive(Debug, Default)]
pub struct Talk {
    pub items: Vec<Item>,
    /// With their names, of which the one of older agents is empty
    pub plans: Vec<(String, Plan)>,
    pub offers: Vec<Offer>,
    pub knobs: Vec<Knob>,
    pub usage: Option<Usage>,
    pub title: String,
    /// It tells everything again that there was, also what people have said.
    pub is_loading: bool,
    /// The next message is a new one, even if it is of the same kind as the last.
    is_new: bool,
    next: u64,
    /// How often items were taken away
    cuts: u64,
}

fn steps(value: &Value) -> Vec<Step> {
    let entries = value["entries"].as_array().into_iter().flatten();
    let step = |v: &Value| {
        Some(Step {
            text: v["content"].as_str()?.to_owned(),
            status: Status::read(v["status"].as_str()?).unwrap_or_default(),
            is_important: v["priority"] == "high",
        })
    };
    entries.filter_map(step).collect()
}

fn choices(options: &Value) -> Vec<Choice> {
    let mut all = Vec::new();
    for option in options.as_array().into_iter().flatten() {
        // They can be in groups.
        if option["options"].is_array() {
            all.extend(choices(&option["options"]));
        } else if let Some(value) = option["value"].as_str() {
            let text = |name: &str| option[name].as_str().unwrap_or_default().to_owned();
            all.push((value.to_owned(), text("name"), text("description")));
        }
    }
    all
}

fn knobs(options: &Value) -> Vec<Knob> {
    let knob = |v: &Value| {
        let setting = match v["type"].as_str() {
            Some("boolean") => Setting::Flag(v["currentValue"].as_bool()?),
            Some("select") | None => Setting::One {
                value: v["currentValue"].as_str()?.to_owned(),
                choices: choices(&v["options"]),
            },
            Some(_) => return None,
        };
        Some(Knob {
            id: Some(v["id"].as_str()?.to_owned()),
            name: v["name"].as_str().unwrap_or_default().to_owned(),
            category: v["category"].as_str().unwrap_or_default().to_owned(),
            setting,
        })
    };
    options
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(knob)
        .collect()
}

fn modes(value: &Value) -> Option<Knob> {
    let mode = |v: &Value| {
        let text = |name: &str| v[name].as_str().unwrap_or_default().to_owned();
        Some((
            v["id"].as_str()?.to_owned(),
            text("name"),
            text("description"),
        ))
    };
    Some(Knob {
        id: None,
        name: tr!("Mode").to_owned(),
        category: "mode".to_owned(),
        setting: Setting::One {
            value: value["currentModeId"].as_str()?.to_owned(),
            choices: value["availableModes"]
                .as_array()?
                .iter()
                .filter_map(mode)
                .collect(),
        },
    })
}

impl Talk {
    /// What the agent says about a session when it begins or goes on
    pub fn begin(&mut self, result: &Value) {
        self.is_loading = false;
        self.knobs = knobs(&result["configOptions"]);
        // Those that have both keep them the same, so one is enough.
        if self.knobs.is_empty() {
            self.knobs.extend(modes(&result["modes"]));
        }
    }

    pub fn set_knobs(&mut self, options: &Value) {
        if options.is_array() {
            self.knobs = knobs(options);
        }
    }

    pub fn set_mode(&mut self, mode: &str) {
        for knob in self.knobs.iter_mut().filter(|k| k.id.is_none()) {
            if let Setting::One { value, .. } = &mut knob.setting {
                mode.clone_into(value);
            }
        }
    }

    pub fn push(&mut self, content: Content) -> u64 {
        self.next += 1;
        self.items.push(Item {
            id: self.next,
            version: self.next,
            content,
            is_open: None,
            message: None,
        });
        if self.items.len() > MOST_ITEMS {
            self.items.drain(..MOST_ITEMS / 10);
            self.cuts += 1;
        }
        self.next
    }

    /// Everything is told again.
    pub fn clear(&mut self) {
        self.items.clear();
        self.plans.clear();
        self.cuts += 1;
    }

    /// Without the last question, and what came after it
    pub fn take_back(&mut self) {
        self.cuts += 1;
        while let Some(item) = self.items.pop() {
            if matches!(item.content, Content::Question { .. }) {
                break;
            }
        }
    }

    pub fn cuts(&self) -> u64 {
        self.cuts
    }

    /// It is another one after each change of an item.
    pub fn version(&self) -> u64 {
        self.next
    }

    /// Items that have changed since then, the oldest change first, and up to which version these are. There are
    /// more if it would be much more than `most` bytes.
    pub fn changes(&self, since: u64, most: usize) -> (Vec<Item>, u64) {
        let mut new: Vec<&Item> = self.items.iter().filter(|i| i.version > since).collect();
        new.sort_unstable_by_key(|i| i.version);
        let (mut all, mut size, mut version) = (Vec::new(), 0, since);
        for item in new {
            if size > most {
                return (all, version);
            }
            size += item.size();
            version = item.version;
            all.push(item.clone());
        }
        (all, self.next)
    }

    /// The other side of that: these are from the `Talk` of someone else.
    pub fn learn(&mut self, items: Vec<Item>, is_all: bool) {
        if is_all {
            self.items.clear();
        }
        for mut item in items {
            // Versions are our own, as something may have been opened here in the meantime.
            self.next = self.next.max(item.id) + 1;
            item.version = self.next;
            match self.items.binary_search_by_key(&item.id, |i| i.id) {
                Ok(at) => {
                    item.is_open = self.items[at].is_open;
                    self.items[at] = item;
                }
                Err(at) => self.items.insert(at, item),
            }
        }
    }

    pub fn ask(&mut self, text: String, with: Vec<String>) {
        self.push(Content::Question { text, with });
        self.is_new = true;
    }

    pub fn note(&mut self, text: impl Into<String>, is_wrong: bool) {
        self.push(Content::Note(text.into(), is_wrong));
    }

    pub fn change(&mut self, id: u64, f: impl FnOnce(&mut Item)) {
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            f(item);
            self.next += 1;
            item.version = self.next;
        }
    }

    /// Something in a terminal is different, such as that it has ended.
    pub fn touch(&mut self, terminal: &str) {
        let is_it = |i: &&Item| matches!(&i.content, Content::Tool(t) if t.has_terminal(terminal));
        if let Some(id) = self.items.iter().find(is_it).map(|i| i.id) {
            self.change(id, |_| ());
        }
    }

    pub fn tool(&self, id: &str) -> Option<&Tool> {
        self.items.iter().rev().find_map(|i| match &i.content {
            Content::Tool(tool) if tool.id == id => Some(&**tool),
            _ => None,
        })
    }

    /// The last thing that it does now
    pub fn doing(&self) -> Option<&Tool> {
        self.items
            .iter()
            .rev()
            .take(50)
            .find_map(|i| match &i.content {
                Content::Tool(tool) if !tool.status.is_over() => Some(&**tool),
                _ => None,
            })
    }

    pub fn last_answer(&self) -> Option<&str> {
        self.items.iter().rev().find_map(|i| match &i.content {
            Content::Answer { text, .. } if !text.is_empty() => Some(text.as_str()),
            _ => None,
        })
    }

    /// The last item, if it is of the same message
    fn open_item(&mut self, message: Option<&str>, is_kind: fn(&Content) -> bool) -> Option<u64> {
        if std::mem::take(&mut self.is_new) {
            return None;
        }
        let last = self.items.last().filter(|i| is_kind(&i.content))?;
        let is_same = match (last.message.as_deref(), message) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        is_same.then_some(last.id)
    }

    /// A part of a message
    fn chunk(&mut self, value: &Value, empty: Content, is_kind: fn(&Content) -> bool) {
        let Some(piece) = content(&value["content"]) else {
            return;
        };
        let message = value["messageId"].as_str();
        let id = self.open_item(message, is_kind).unwrap_or_else(|| {
            let id = self.push(empty);
            self.items.last_mut().expect("it is there now").message = message.map(str::to_owned);
            id
        });
        let add = |text: &mut String, new: &str| {
            if text.len() + new.len() <= LONGEST {
                text.push_str(new);
            }
        };
        self.change(id, |item| match (&mut item.content, piece) {
            (
                Content::Question { text, .. }
                | Content::Answer { text, .. }
                | Content::Thought(text),
                Piece::Text(new),
            ) => add(text, &new),
            (Content::Question { with, .. }, Piece::Link(name, uri)) => {
                with.push(if name.is_empty() { uri } else { name });
            }
            (Content::Question { with, .. }, Piece::Picture(_)) => {
                with.push(tr!("Image").to_owned())
            }
            (Content::Answer { pieces, .. }, piece) => pieces.push(piece),
            _ => {}
        });
    }

    /// A `SessionUpdate`
    pub fn update(&mut self, value: &Value) {
        match value["sessionUpdate"].as_str().unwrap_or_default() {
            // Otherwise it is what we have said just now.
            "user_message_chunk" if self.is_loading => {
                let empty = Content::Question {
                    text: String::new(),
                    with: Vec::new(),
                };
                self.chunk(value, empty, |c| matches!(c, Content::Question { .. }));
            }
            "agent_message_chunk" => {
                let empty = Content::Answer {
                    text: String::new(),
                    pieces: Vec::new(),
                };
                self.chunk(value, empty, |c| matches!(c, Content::Answer { .. }));
            }
            "agent_thought_chunk" => {
                let empty = Content::Thought(String::new());
                self.chunk(value, empty, |c| matches!(c, Content::Thought(_)));
            }
            "tool_call" | "tool_call_update" => self.tool_call(value),
            "plan" => {
                let steps = Plan::Steps(steps(value));
                self.set_plan(String::new(), steps);
            }
            "plan_update" => {
                let plan = &value["plan"];
                let id = plan["planId"].as_str().unwrap_or_default().to_owned();
                match plan["type"].as_str() {
                    Some("items") => self.set_plan(id, Plan::Steps(steps(plan))),
                    Some("markdown") => {
                        let text = plan["content"].as_str().unwrap_or_default();
                        self.set_plan(id, Plan::Text(text.to_owned()));
                    }
                    _ => {}
                }
            }
            "plan_removed" => self.plans.retain(|(id, _)| value["planId"] != id.as_str()),
            "available_commands_update" => {
                let all = value["availableCommands"].as_array().into_iter().flatten();
                let offer = |v: &Value| {
                    let name = v["name"].as_str()?.trim_start_matches('/');
                    let is_right = !name.is_empty() && !name.contains(char::is_whitespace);
                    is_right.then(|| Offer {
                        name: name.to_owned(),
                        about: v["description"].as_str().unwrap_or_default().to_owned(),
                        hint: v["input"]["hint"].as_str().unwrap_or_default().to_owned(),
                    })
                };
                self.offers = all.filter_map(offer).collect();
            }
            "current_mode_update" => {
                self.set_mode(value["currentModeId"].as_str().unwrap_or_default());
            }
            "config_option_update" => self.set_knobs(&value["configOptions"]),
            "session_info_update" => {
                if let Some(title) = value.get("title") {
                    title
                        .as_str()
                        .unwrap_or_default()
                        .clone_into(&mut self.title);
                }
            }
            "usage_update" => {
                let cost = &value["cost"];
                let amount = cost["amount"].as_f64();
                let currency = cost["currency"].as_str().unwrap_or_default();
                self.usage = Some(Usage {
                    used: value["used"].as_u64().unwrap_or(0),
                    size: value["size"].as_u64().unwrap_or(0),
                    cost: amount.map_or(String::new(), |amount| match currency {
                        code if code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase()) => {
                            byo_kit::formats::money(amount, code)
                        }
                        other => format!(
                            "{} {}",
                            byo_kit::formats::fixed(amount, 2),
                            words::line(other, 10)
                        ),
                    }),
                });
            }
            _ => {}
        }
    }

    fn set_plan(&mut self, id: String, plan: Plan) {
        let is_empty = matches!(&plan, Plan::Steps(steps) if steps.is_empty());
        match self.plans.iter_mut().find(|(old, _)| *old == id) {
            Some((_, old)) => *old = plan,
            None => self.plans.push((id, plan)),
        }
        if is_empty {
            self.plans
                .retain(|(_, p)| !matches!(p, Plan::Steps(s) if s.is_empty()));
        }
    }

    fn tool_call(&mut self, value: &Value) {
        let Some(id) = value["toolCallId"].as_str() else {
            return;
        };
        let is_it = |i: &&Item| matches!(&i.content, Content::Tool(t) if t.id == id);
        match self.items.iter().rev().find(is_it).map(|i| i.id) {
            Some(item) => self.change(item, |item| {
                if let Content::Tool(tool) = &mut item.content {
                    tool.update(value);
                }
            }),
            None => {
                self.push(Content::Tool(Box::new(Tool::read(value))));
            }
        }
        self.is_new = false;
    }

    /// Nothing goes on any more. What wasn't done is told apart from what failed.
    pub fn end(&mut self) {
        self.is_loading = false;
        let running = self.items.iter().filter_map(|i| match &i.content {
            Content::Tool(tool) if !tool.status.is_over() => Some(i.id),
            _ => None,
        });
        for id in running.collect::<Vec<_>>() {
            self.change(id, |item| {
                if let Content::Tool(tool) = &mut item.content {
                    tool.status = Status::Stopped;
                }
            });
        }
    }

    /// All of it as Markdown, without what the agent thought and what came out of its tools
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for item in &self.items {
            match &item.content {
                Content::Question { text, .. } => {
                    let lines = text.lines().map(|l| format!("> {l}\n"));
                    out += &format!("{}\n", lines.collect::<String>());
                }
                Content::Answer { text, .. } if !text.trim().is_empty() => {
                    out += &format!("{}\n\n", text.trim());
                }
                Content::Tool(tool) => out += &format!("*{}*\n\n", words::line(&tool.title, 200)),
                _ => {}
            }
        }
        out.trim_end().to_owned()
    }

    pub fn contains(&self, query: &str) -> bool {
        self.items.iter().any(|i| match &i.content {
            Content::Question { text, .. } | Content::Answer { text, .. } => {
                byo_kit::find::simplify(text).contains(query)
            }
            _ => false,
        })
    }
}

/// `file://` addresses are shown as paths.
pub fn path_of(uri: &str) -> Option<PathBuf> {
    byo_kit::uri::to_paths(uri).pop()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn say(talk: &mut Talk, kind: &str, text: &str) {
        let content = json!({"type": "text", "text": text});
        talk.update(&json!({"sessionUpdate": kind, "content": content}));
    }

    #[test]
    fn telling_someone_else() {
        let mut talk = Talk::default();
        talk.ask("Hi".into(), vec![]);
        say(&mut talk, "agent_message_chunk", "Hel");
        let mut other = Talk::default();
        let (items, version) = talk.changes(0, usize::MAX);
        let items: Vec<Item> =
            serde_json::from_str(&serde_json::to_string(&items).unwrap()).unwrap();
        other.learn(items, true);
        assert_eq!(other.to_text(), talk.to_text());
        let answer = other.items[1].id;
        other.change(answer, |i| i.is_open = Some(true));
        let old = other.items[1].version;
        say(&mut talk, "agent_message_chunk", "lo");
        let (items, version) = talk.changes(version, usize::MAX);
        assert_eq!(items.len(), 1);
        other.learn(items, false);
        assert_eq!(other.last_answer(), Some("Hello"));
        assert!(other.items[1].is_open == Some(true) && other.items[1].version > old);
        assert!(talk.changes(version, usize::MAX).0.is_empty());
        // Only as much as wanted, but at least one
        let (items, version) = talk.changes(0, 0);
        assert_eq!((items.len(), items[0].id), (1, 1));
        assert_eq!(talk.changes(version, 0).0.len(), 1);
        let cuts = talk.cuts();
        talk.take_back();
        assert!(talk.items.is_empty() && talk.cuts() > cuts);
    }

    #[test]
    fn messages_in_parts() {
        let mut talk = Talk::default();
        talk.ask("Hi".into(), vec![]);
        // Some agents say again what they were asked.
        say(&mut talk, "user_message_chunk", "Hi");
        say(&mut talk, "agent_thought_chunk", "Hm");
        say(&mut talk, "agent_thought_chunk", "m");
        say(&mut talk, "agent_message_chunk", "Hel");
        let version = talk.items[2].version;
        say(&mut talk, "agent_message_chunk", "lo");
        assert_eq!(talk.items.len(), 3);
        assert_eq!(talk.items[1].content, Content::Thought("Hmm".into()));
        assert!(talk.items[2].version > version);
        assert_eq!(talk.last_answer(), Some("Hello"));
        talk.ask("Again".into(), vec![]);
        assert_eq!(talk.to_text(), "> Hi\n\nHello\n\n> Again");
        assert!(talk.contains("hell") && !talk.contains("hmm"));
    }

    #[test]
    fn messages_with_names() {
        let mut talk = Talk {
            is_loading: true,
            ..Talk::default()
        };
        for (id, text) in [("a", "1"), ("a", "2"), ("b", "3")] {
            let content = json!({"type": "text", "text": text});
            let kind = "user_message_chunk";
            talk.update(&json!({"sessionUpdate": kind, "messageId": id, "content": content}));
        }
        let text = |i: usize| match &talk.items[i].content {
            Content::Question { text, .. } => text.as_str(),
            other => panic!("{other:?}"),
        };
        assert_eq!((talk.items.len(), text(0), text(1)), (2, "12", "3"));
    }

    #[test]
    fn tools() {
        let mut talk = Talk::default();
        talk.update(&json!({
            "sessionUpdate": "tool_call", "toolCallId": "t", "title": "Run", "kind": "execute",
            "rawInput": {"command": ["sh", "-c", "a b"]},
        }));
        assert_eq!(talk.doing().map(|t| t.title.as_str()), Some("Run"));
        assert_eq!(
            talk.tool("t").and_then(Tool::command).as_deref(),
            Some("sh -c 'a b'")
        );
        talk.update(&json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "t", "status": "in_progress",
            "title": null,
            "content": [
                {"type": "diff", "path": "/a", "oldText": null, "newText": "x"},
                {"type": "terminal", "terminalId": "term1"},
                {"type": "something-new"},
            ],
        }));
        let tool = talk.tool("t").unwrap();
        assert_eq!((tool.title.as_str(), tool.status), ("Run", Status::Running));
        assert_eq!(tool.pieces.len(), 2);
        assert!(talk.items[0].shows_all() && tool.has_terminal("term1"));
        talk.end();
        assert_eq!(talk.tool("t").unwrap().status, Status::Stopped);
        assert!(talk.doing().is_none());
        // One that we haven't heard of
        talk.update(&json!({"sessionUpdate": "tool_call_update", "toolCallId": "u"}));
        assert_eq!(talk.items.len(), 2);
    }

    #[test]
    fn plans() {
        let mut talk = Talk::default();
        let entry = json!({"content": "a", "priority": "high", "status": "completed"});
        talk.update(&json!({"sessionUpdate": "plan", "entries": [entry]}));
        let plan = json!({"type": "markdown", "planId": "p", "content": "# x"});
        talk.update(&json!({"sessionUpdate": "plan_update", "plan": plan}));
        assert_eq!(talk.plans.len(), 2);
        talk.update(&json!({"sessionUpdate": "plan_removed", "planId": "p"}));
        let step = Step {
            text: "a".into(),
            status: Status::Done,
            is_important: true,
        };
        assert_eq!(talk.plans, [(String::new(), Plan::Steps(vec![step]))]);
        talk.update(&json!({"sessionUpdate": "plan", "entries": []}));
        assert!(talk.plans.is_empty());
    }

    #[test]
    fn options() {
        let mut talk = Talk::default();
        let modes = json!({
            "currentModeId": "ask",
            "availableModes": [{"id": "ask", "name": "Ask"}, {"id": "code", "name": "Code"}],
        });
        talk.begin(&json!({"modes": modes}));
        talk.update(&json!({"sessionUpdate": "current_mode_update", "currentModeId": "code"}));
        let one = |talk: &Talk, i: usize| match &talk.knobs[i].setting {
            Setting::One { value, choices } => (value.clone(), choices.len()),
            Setting::Flag(on) => (on.to_string(), 0),
        };
        assert_eq!(one(&talk, 0), ("code".into(), 2));
        assert_eq!(talk.knobs[0].id, None);
        let options = json!([
            {"id": "m", "name": "Model", "category": "model", "type": "select",
             "currentValue": "b", "options": [
                {"group": "g", "name": "G", "options": [{"value": "a", "name": "A"}]},
                {"group": "h", "name": "H", "options": [{"value": "b", "name": "B"}]}]},
            {"id": "f", "name": "Fast", "type": "boolean", "currentValue": true},
            {"id": "x", "name": "X", "type": "color", "currentValue": "red"},
        ]);
        talk.begin(&json!({"modes": modes, "configOptions": options}));
        assert_eq!(talk.knobs.len(), 2);
        assert_eq!(one(&talk, 0), ("b".into(), 2));
        assert_eq!(one(&talk, 1), ("true".into(), 0));
    }
}
