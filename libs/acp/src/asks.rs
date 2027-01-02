//! What an agent waits for until someone has answered: whether it may do something, or questions.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::rpc::Launch;
use crate::session::{Piece, Tool};
use crate::tools::{Access, Deed};
use crate::words;
use byo_kit::{tr, trc};

/// What a `PermissionOption` does
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Allow,
    AllowAlways,
    Reject,
    RejectAlways,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub kind: Kind,
}

impl Choice {
    /// The names are the agent's, but nobody should be able to miss that something is for more than once.
    pub fn label(&self) -> String {
        let name = self.name.to_lowercase();
        let words: Vec<&str> = name
            .split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’')
            .filter(|w| !w.is_empty())
            .collect();
        let has = |all: &[&str]| words.iter().any(|w| all.contains(w));
        // At one of its ends, as "Yes, and always…" is easy to miss.
        let ends = [words.first(), words.last()];
        let says = |word: &str| ends.iter().flatten().any(|w| **w == word);
        let is_no = has(&["no", "not", "don't", "don’t", "reject", "deny", "refuse"]);
        let is_once = has(&["once", "now", "time"]);
        let is_clear = match self.kind {
            Kind::Allow | Kind::Reject => true,
            Kind::AllowAlways => says("always") && !is_no && !is_once && !has(&["never"]),
            Kind::RejectAlways => (says("never") || (says("always") && is_no)) && !is_once,
        };
        match self.kind {
            _ if is_clear => self.name.clone(),
            Kind::RejectAlways => tr!("Never: {choice}", choice = self.name),
            _ => tr!("Always: {choice}", choice = self.name),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum About {
    /// It asks before it does something itself.
    Tool {
        tool: Box<Tool>,
        choices: Vec<Choice>,
    },
    /// It wants something from us that it doesn't get without asking.
    Read {
        #[serde(with = "crate::news::lossy")]
        path: PathBuf,
        line: Option<u64>,
        limit: Option<u64>,
    },
    Write {
        #[serde(with = "crate::news::lossy")]
        path: PathBuf,
        text: String,
        /// What is there now
        old: Option<String>,
        /// It says what programs may do.
        is_rule: bool,
    },
    Run {
        launch: Box<Launch>,
        limit: Option<u64>,
    },
    Form {
        message: String,
        fields: Vec<Field>,
    },
    Website {
        message: String,
        address: String,
    },
    /// One of our tools wants to see or use something on this computer, and why the agent needs that.
    Access {
        access: Access,
        why: String,
    },
    /// One of them is about to change something.
    Change {
        deed: Deed,
        why: String,
    },
}

/// Something that waits. `request` is what the answer has to have as its ID.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    pub id: u64,
    pub connection: u64,
    /// `None` if it isn't about a session, such as when signing in
    pub session: Option<u64>,
    pub request: Value,
    pub about: About,
}

impl Ask {
    /// For notifications and lists
    pub fn summary(&self) -> String {
        match &self.about {
            About::Tool { tool, .. } => match tool.command() {
                Some(command) => tr!(
                    "Run {command}",
                    command = words::line(&words::reveal(&command), 120)
                ),
                None => words::line(&tool.title, 120),
            },
            About::Read { path, .. } => tr!("Read {file}", file = crate::paths::show(path)),
            About::Write { path, .. } => tr!("Change {file}", file = crate::paths::show(path)),
            About::Run { launch, .. } => tr!(
                "Run {command}",
                command = words::line(&command_of(launch), 120)
            ),
            About::Form { message, .. } | About::Website { message, .. } => {
                words::line(message, 120)
            }
            About::Access { access, .. } => access.label(),
            About::Change { deed, .. } => deed.label(),
        }
    }

    /// The answer if nobody wants to give one
    pub fn cancelled(&self) -> Result<Value, crate::rpc::Failure> {
        match &self.about {
            About::Tool { .. } => Ok(json!({"outcome": {"outcome": "cancelled"}})),
            About::Form { .. } | About::Website { .. } => Ok(json!({"action": "cancel"})),
            _ => Err(crate::rpc::Failure::new(crate::rpc::CANCELLED, "Cancelled")),
        }
    }

    /// What "always" is about for things that we do for the agent
    pub fn rule(&self) -> Option<String> {
        rule(&self.about)
    }
}

pub fn rule(about: &About) -> Option<String> {
    Some(match about {
        About::Read { path, .. } => {
            format!("read {}", path.parent().unwrap_or(path).display())
        }
        About::Write { path, .. } => format!("write {}", path.display()),
        About::Run { launch, .. } => {
            let folder = launch.folder.clone().unwrap_or_default();
            let variables = &launch.variables;
            format!(
                "run {} {variables:?} {}",
                folder.display(),
                command_of(launch)
            )
        }
        _ => return None,
    })
}

/// With everything in it that one can't see otherwise
pub fn command_of(launch: &Launch) -> String {
    words::reveal(&words::command(
        &launch.program.to_string_lossy(),
        &launch.words,
    ))
}

pub fn choices(value: &Value) -> Vec<Choice> {
    let choice = |v: &Value| {
        let kind = match v["kind"].as_str()? {
            "allow_once" => Kind::Allow,
            "allow_always" => Kind::AllowAlways,
            "reject_once" => Kind::Reject,
            "reject_always" => Kind::RejectAlways,
            _ => return None,
        };
        let id = v["optionId"].as_str()?.to_owned();
        let name = match (
            words::line(v["name"].as_str().unwrap_or_default(), 60),
            kind,
        ) {
            (name, _) if !name.is_empty() => name,
            (_, Kind::Allow) => tr!("Allow").to_owned(),
            (_, Kind::AllowAlways) => tr!("Always Allow").to_owned(),
            (_, Kind::Reject) => tr!("Don’t Allow").to_owned(),
            (_, Kind::RejectAlways) => tr!("Never Allow").to_owned(),
        };
        Some(Choice { id, name, kind })
    };
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(choice)
        .collect()
}

/// What a tool was given, besides what is shown in a way of its own: the command and changes to files
pub fn input_of(tool: &Tool) -> Vec<(String, String)> {
    let is_shown = |text: &str| {
        let mut diffs = tool.pieces.iter().filter_map(|p| match p {
            Piece::Diff { path, old, new } => Some((path, old, new)),
            _ => None,
        });
        diffs.any(|(path, old, new)| text == path || text == new || Some(text) == old.as_deref())
    };
    let show = |value: &Value| match value {
        Value::String(text) => words::reveal(text),
        other => words::reveal(&format!("{other:#}")),
    };
    match &tool.input {
        Value::Null => Vec::new(),
        Value::Object(all) => {
            let has_command = tool.command().is_some();
            let rest = all.iter().filter(|(name, value)| {
                let is_command = has_command && matches!(name.as_str(), "command" | "cmd");
                !is_command && !value.is_null() && !value.as_str().is_some_and(is_shown)
            });
            rest.map(|(name, value)| (words::reveal(name), show(value)))
                .collect()
        }
        other => vec![(trc!("data", "Input").to_owned(), show(other))],
    }
}

// -- Forms ----------------------------------------------------------------------

/// JSON has no infinite numbers, so they are `null` there.
fn least<'de, D: Deserializer<'de>>(from: D) -> Result<f64, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or(f64::NEG_INFINITY))
}

fn most<'de, D: Deserializer<'de>>(from: D) -> Result<f64, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or(f64::INFINITY))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    Text {
        least: usize,
        most: usize,
    },
    Number {
        is_whole: bool,
        #[serde(deserialize_with = "least")]
        least: f64,
        #[serde(deserialize_with = "most")]
        most: f64,
    },
    Flag,
    /// A value, and what it is called
    One(Vec<(String, String)>),
    Many {
        all: Vec<(String, String)>,
        least: usize,
        most: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Entered {
    Text(String),
    Flag(bool),
    /// Which of them
    Chosen(BTreeSet<usize>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub title: String,
    pub about: String,
    pub shape: Shape,
    pub is_required: bool,
    pub entered: Entered,
}

fn options(value: &Value) -> Option<Vec<(String, String)>> {
    let titled = value["oneOf"].as_array().or(value["anyOf"].as_array());
    if let Some(all) = titled {
        let option = |v: &Value| {
            let id = v["const"].as_str()?;
            let title = v["title"].as_str().unwrap_or(id);
            let title = match v["description"].as_str() {
                Some(more) if !more.is_empty() => format!("{title}: {more}"),
                _ => title.to_owned(),
            };
            Some((id.to_owned(), words::line(&title, 160)))
        };
        return Some(all.iter().filter_map(option).collect());
    }
    let all = value["enum"].as_array()?.iter().filter_map(Value::as_str);
    Some(
        all.map(|id| (id.to_owned(), words::line(id, 160)))
            .collect(),
    )
}

/// `None` if there is something in it that we don't know, but that has to be filled in.
pub fn fields(schema: &Value) -> Option<Vec<Field>> {
    let required = schema["required"].as_array().into_iter().flatten();
    let required: Vec<&str> = required.filter_map(Value::as_str).collect();
    let mut all = Vec::new();
    for (name, value) in schema["properties"].as_object().into_iter().flatten() {
        let size = |key: &str, other: usize| {
            let size = value[key].as_u64().and_then(|n| usize::try_from(n).ok());
            size.unwrap_or(other)
        };
        let limit = |key: &str, other: f64| value[key].as_f64().unwrap_or(other);
        let first = &value["default"];
        let is_required = required.contains(&name.as_str());
        let text = Entered::Text(first.as_str().unwrap_or_default().to_owned());
        let (shape, entered) = match value["type"].as_str() {
            Some("string") => match options(value) {
                Some(all) => {
                    let at = all.iter().position(|(id, _)| first == id.as_str());
                    (Shape::One(all), Entered::Chosen(at.into_iter().collect()))
                }
                None => {
                    let (least, most) = (size("minLength", 0), size("maxLength", usize::MAX));
                    (Shape::Text { least, most }, text)
                }
            },
            Some(kind @ ("number" | "integer")) => {
                let shape = Shape::Number {
                    is_whole: kind == "integer",
                    least: limit("minimum", f64::NEG_INFINITY),
                    most: limit("maximum", f64::INFINITY),
                };
                let first = first.as_number().map(ToString::to_string);
                (shape, Entered::Text(first.unwrap_or_default()))
            }
            Some("boolean") => (Shape::Flag, Entered::Flag(first.as_bool().unwrap_or(false))),
            Some("array") if options(&value["items"]).is_some() => {
                let all = options(&value["items"]).unwrap_or_default();
                let is_on = |id: &str| first.as_array().is_some_and(|f| f.iter().any(|v| v == id));
                let on = all.iter().enumerate().filter(|(_, (id, _))| is_on(id));
                let on = on.map(|(i, _)| i).collect();
                let (least, most) = (size("minItems", 0), size("maxItems", usize::MAX));
                (Shape::Many { all, least, most }, Entered::Chosen(on))
            }
            _ if is_required => return None,
            _ => continue,
        };
        let line = |key: &str| words::plain(value[key].as_str().unwrap_or_default());
        all.push(Field {
            name: name.clone(),
            title: match line("title") {
                none if none.is_empty() => name.clone(),
                title => title,
            },
            about: line("description"),
            shape,
            is_required,
            entered,
        });
    }
    Some(all)
}

impl Field {
    /// The value for the answer, or what is wrong. `None` if nothing was entered, and that is fine.
    fn value(&self) -> Result<Option<Value>, String> {
        let title = &self.title;
        let missing = || match self.is_required {
            true => Err(tr!("“{title}” is required", title)),
            false => Ok(None),
        };
        match (&self.shape, &self.entered) {
            (Shape::Text { least, most }, Entered::Text(text)) => {
                if text.is_empty() {
                    return missing();
                }
                match text.chars().count() {
                    count if count < *least => Err(tr!("“{title}” is too short", title)),
                    count if count > *most => Err(tr!("“{title}” is too long", title)),
                    _ => Ok(Some(json!(text))),
                }
            }
            (
                Shape::Number {
                    is_whole,
                    least,
                    most,
                },
                Entered::Text(text),
            ) => {
                let text = text.trim();
                if text.is_empty() {
                    return missing();
                }
                let number = match is_whole {
                    true => text.parse::<i64>().ok().map(|n| (n as f64, json!(n))),
                    false => text.parse::<f64>().ok().map(|n| (n, json!(n))),
                };
                let Some((number, value)) = number.filter(|(n, _)| n.is_finite()) else {
                    return Err(tr!("“{title}” isn’t a valid number", title));
                };
                match number {
                    n if n < *least => Err(tr!("“{title}” must be at least {least}", title, least)),
                    n if n > *most => Err(tr!("“{title}” must be at most {most}", title, most)),
                    _ => Ok(Some(value)),
                }
            }
            (Shape::Flag, Entered::Flag(on)) => Ok(Some(json!(on))),
            (Shape::One(all), Entered::Chosen(on)) => {
                let chosen = on.first().and_then(|i| all.get(*i));
                chosen.map_or_else(missing, |(id, _)| Ok(Some(json!(id))))
            }
            (Shape::Many { all, least, most }, Entered::Chosen(on)) => {
                if on.is_empty() && !self.is_required {
                    return Ok(None);
                }
                match on.len() {
                    count if count < *least => {
                        Err(tr!("Choose at least {least} for “{title}”", least, title))
                    }
                    count if count > *most => {
                        Err(tr!("Choose at most {most} for “{title}”", most, title))
                    }
                    _ => {
                        let ids = on.iter().filter_map(|i| Some(&all.get(*i)?.0));
                        Ok(Some(json!(ids.collect::<Vec<_>>())))
                    }
                }
            }
            _ => missing(),
        }
    }
}

/// The answer to a form, or what is still wrong with it
pub fn content(fields: &[Field]) -> Result<Value, String> {
    let mut all = serde_json::Map::new();
    for field in fields {
        if let Some(value) = field.value()? {
            all.insert(field.name.clone(), value);
        }
    }
    Ok(json!({"action": "accept", "content": all}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_was_given() {
        let tool = Tool::read(&json!({
            "toolCallId": "t",
            "rawInput": {
                "command": "rm -r x", "timeout": 5, "file": "/a", "note": "a\u{202e}b", "no": null,
            },
            "content": [{"type": "diff", "path": "/a", "newText": "b"}],
        }));
        let rest = input_of(&tool);
        let rest: Vec<_> = rest.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
        assert_eq!(rest, [("note", "a⟨U+202E⟩b"), ("timeout", "5")]);
    }

    #[test]
    fn names_of_choices() {
        let label = |name: &str, kind: Kind| {
            let name = name.to_owned();
            let id = String::new();
            Choice { id, name, kind }.label()
        };
        for name in ["Always allow", "Allow always", "Always Allow ls"] {
            assert_eq!(label(name, Kind::AllowAlways), name);
        }
        for name in [
            "Yes",
            "Yes, and always allow ls",
            "Not always",
            "Always ask, allow once",
        ] {
            assert_eq!(label(name, Kind::AllowAlways), format!("Always: {name}"));
        }
        for name in ["Never allow", "Always reject", "Reject always"] {
            assert_eq!(label(name, Kind::RejectAlways), name);
        }
        for name in ["No", "Always"] {
            assert_eq!(label(name, Kind::RejectAlways), format!("Never: {name}"));
        }
        assert_eq!(label("Yes", Kind::Allow), "Yes");
    }

    #[test]
    fn rules() {
        let run = |words: &[&str], variables: &[(&str, &str)]| {
            let launch = Launch {
                program: "git".into(),
                words: words.iter().map(|w| (*w).to_owned()).collect(),
                variables: variables
                    .iter()
                    .map(|(k, v)| ((*k).into(), (*v).into()))
                    .collect(),
                folder: Some("/a".into()),
            };
            rule(&About::Run {
                launch: Box::new(launch),
                limit: None,
            })
        };
        assert_eq!(run(&["status"], &[]), run(&["status"], &[]));
        assert_ne!(run(&["status"], &[]), run(&["push"], &[]));
        assert_ne!(run(&["status"], &[]), run(&["status"], &[("PATH", "/x")]));
        assert_ne!(run(&["a b"], &[]), run(&["a", "b"], &[]));
    }

    #[test]
    fn forms() {
        let schema = json!({
            "type": "object",
            "required": ["count", "name", "way"],
            "properties": {
                "count": {"type": "integer", "minimum": 1, "maximum": 9, "default": 3},
                "extra": {"type": "array", "maxItems": 1, "items": {"type": "string",
                          "enum": ["x", "y"]}, "default": ["y"]},
                "name": {"type": "string", "title": "Your name", "maxLength": 4},
                "sure": {"type": "boolean"},
                "way": {"type": "string", "oneOf": [{"const": "a", "title": "One"},
                                                    {"const": "b", "title": "Other"}]},
            },
        });
        let mut all = fields(&schema).unwrap();
        assert_eq!(content(&all), Err("“Your name” is required".into()));
        let mut set = |name: &str, entered: Entered| {
            all.iter_mut().find(|f| f.name == name).unwrap().entered = entered;
            content(&all)
        };
        assert!(
            set("name", Entered::Text("Ana".into()))
                .unwrap_err()
                .contains("way")
        );
        let answer = set("way", Entered::Chosen([1].into())).unwrap();
        let wanted = json!({"count": 3, "extra": ["y"], "name": "Ana", "sure": false, "way": "b"});
        assert_eq!(answer, json!({"action": "accept", "content": wanted}));
        assert!(set("count", Entered::Text("10".into())).is_err());
        assert!(set("count", Entered::Text("1.5".into())).is_err());
        set("count", Entered::Text("9".into())).unwrap();
        assert!(set("extra", Entered::Chosen([0, 1].into())).is_err());
        set("extra", Entered::Chosen([].into())).unwrap();
        assert!(set("name", Entered::Text("Annika".into())).is_err());

        let odd = json!({"properties": {"a": {"type": "color"}}, "required": ["a"]});
        assert_eq!(fields(&odd), None);
        let odd = json!({"properties": {"a": {"type": "color"}}});
        assert_eq!(fields(&odd), Some(vec![]));
    }
}
