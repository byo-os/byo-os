//! What programs can ask of the orchestrator itself: to start and end others.
//!
//! ```text
//! ?start 0 orchestrator:session name=notes command="byo-notes 'my notes.txt'"
//! .start 0 process=orchestrator:app-notes
//! ?end 1 orchestrator:session process=orchestrator:app-notes
//! +environment display WAYLAND_DISPLAY=byo-0
//! ```
//!
//! Only programs whose rules allow it may, because others can run on
//! another machine, or be kept from this one for other reasons. See `SESSION.md`.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::protocol::{Command, Prop, RequestKind, ResponseKind};

/// The object that requests go to.
pub const SESSION: &str = "session";

#[derive(Debug, PartialEq)]
pub enum Ask {
    Start(Program),
    /// A process by its name, or else everything.
    End {
        process: Option<String>,
        force: bool,
    },
    /// What someone has decided about an app, see `permissions.rs`
    Decide(Decision),
    /// What a process has written after that much
    Output {
        process: String,
        from: u64,
    },
    /// All rules, and who has which
    Rules,
    /// Have others of people. It has what would be in their file, and which version it was made from.
    ChangeRules {
        rules: String,
        revision: u64,
    },
    Try(Trial),
    /// What programs weren't allowed to do since then
    Refused {
        after: u64,
        /// What they were allowed to do, too
        with_allowed: bool,
    },
}

/// Whether a process may do something, without doing it
#[derive(Debug, Default, PartialEq)]
pub struct Trial {
    pub process: String,
    /// As in a rule: `event view!click to notes`
    pub action: String,
    pub what: String,
    pub part: String,
    pub of: String,
    /// With these rules of people instead of those that count now
    pub rules: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Decision {
    /// Of a question that was asked
    Answer { question: String, answer: String },
    /// In the settings. `None` is to ask again.
    Choice {
        app: String,
        permission: String,
        allowed: Option<bool>,
        /// End the app if it runs, as it would only count when it starts the next time otherwise.
        end: bool,
    },
}

/// What someone does in the console of a process
#[derive(Debug, PartialEq)]
pub enum Tell {
    Type(Vec<u8>),
    Size(u16, u16),
}

/// A message for the console of a process, by its name
pub fn tell(command: &Command) -> Option<(String, Tell)> {
    let Command::Message { kind, props, .. } = command else {
        return None;
    };
    let number = |name| value(props, name).and_then(|v| v.parse().ok());
    let tell = match kind.as_str() {
        "type" => Tell::Type(BASE64.decode(value(props, "data")?).ok()?),
        "size" => Tell::Size(number("cols")?, number("rows")?),
        _ => return None,
    };
    Some((process(props)?, tell))
}

fn process(props: &[Prop]) -> Option<String> {
    let process = value(props, "process")?;
    let name = process.strip_prefix("orchestrator:").unwrap_or(process);
    Some(name.to_owned())
}

#[derive(Debug, Default, PartialEq)]
pub struct Program {
    /// Something that is an ID, and not in use by others.
    pub name: String,
    pub command: Vec<String>,
    pub environment: Vec<(String, String)>,
    pub folder: Option<String>,
    /// It doesn't use the protocol.
    pub is_foreign: bool,
    /// Nobody waits for it, so it only gets what others leave.
    pub is_background: bool,
    /// The name of the sandbox that it should have
    pub sandbox: Option<String>,
}

/// What a request is about. `None` if it isn't one of ours.
pub fn ask(command: &Command) -> Option<(String, u64, Result<Ask, &'static str>)> {
    let Command::Request {
        kind: RequestKind::Other(kind),
        seq,
        props,
        ..
    } = command
    else {
        return None;
    };
    let ask = match kind.as_ref() {
        "start" => program(props).map(Ask::Start),
        "end" => Ok(Ask::End {
            process: process(props),
            force: is_set(props, "force"),
        }),
        "decide" => decision(props).ok_or("invalid").map(Ask::Decide),
        "output" => match process(props) {
            Some(process) => Ok(Ask::Output {
                process,
                from: value(props, "from")
                    .and_then(|f| f.parse().ok())
                    .unwrap_or(0),
            }),
            None => Err("invalid"),
        },
        "rules" => Ok(Ask::Rules),
        "change-rules" => match (value(props, "rules"), whole(props, "revision")) {
            (Some(rules), Some(revision)) => Ok(Ask::ChangeRules {
                rules: rules.to_owned(),
                revision,
            }),
            _ => Err("invalid"),
        },
        "try-rule" => trial(props).ok_or("invalid").map(Ask::Try),
        "refused" => Ok(Ask::Refused {
            after: whole(props, "after").unwrap_or(0),
            with_allowed: is_set(props, "allowed"),
        }),
        _ => Err("unhandled"),
    };
    Some((kind.to_string(), *seq, ask))
}

fn whole(props: &[Prop], name: &str) -> Option<u64> {
    value(props, name)?.parse().ok()
}

fn trial(props: &[Prop]) -> Option<Trial> {
    let get = |key| value(props, key).unwrap_or_default().to_owned();
    Some(Trial {
        process: process(props)?,
        action: value(props, "action")?.to_owned(),
        what: get("what"),
        part: get("part"),
        of: get("to"),
        rules: value(props, "rules").map(str::to_owned),
    })
}

fn decision(props: &[Prop]) -> Option<Decision> {
    let get = |key| value(props, key).map(str::to_owned);
    let answer = get("answer")?;
    if let Some(question) = get("question") {
        return Some(Decision::Answer { question, answer });
    }
    Some(Decision::Choice {
        app: get("app")?,
        permission: get("permission")?,
        allowed: match answer.as_str() {
            "allow" => Some(true),
            "deny" => Some(false),
            "ask" => None,
            _ => return None,
        },
        end: is_set(props, "end"),
    })
}

fn program(props: &[Prop]) -> Result<Program, &'static str> {
    let words = |key| match value(props, key) {
        Some(value) => shlex::split(value).ok_or("invalid"),
        None => Ok(Vec::new()),
    };
    let command = words("command")?;
    let first = command.first().ok_or("invalid")?;
    let name = value(props, "name").unwrap_or(first);
    let environment = words("env")?.into_iter().map(|word| {
        let (key, value) = word.split_once('=').ok_or("invalid")?;
        Ok((key.to_owned(), value.to_owned()))
    });
    Ok(Program {
        name: app_name(name),
        environment: environment.collect::<Result<_, _>>()?,
        folder: value(props, "folder").map(str::to_owned),
        is_foreign: is_set(props, "foreign"),
        is_background: is_set(props, "background"),
        sandbox: value(props, "sandbox").map(str::to_owned),
        command,
    })
}

/// A name for a process from what an app is called, such as `app-notes` for `/usr/bin/notes`.
/// It is never one from the configuration, whose programs others may rely on.
pub fn app_name(raw: &str) -> String {
    let stem = std::path::Path::new(raw).file_stem();
    let stem = stem.and_then(|s| s.to_str()).unwrap_or(raw);
    let is_fine = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let name: String = stem.chars().filter(is_fine).collect();
    format!("app-{name}")
}

fn value<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key.as_ref() == name => Some(value.as_ref()),
        _ => None,
    })
}

fn is_set(props: &[Prop], name: &str) -> bool {
    let is_it = |p: &Prop| matches!(p, Prop::Boolean { key } if key.as_ref() == name);
    props.iter().any(is_it)
}

pub fn answer(kind: &str, seq: u64, props: Vec<Prop>) -> Command {
    Command::Response {
        kind: ResponseKind::Other(kind.to_owned().into()),
        seq,
        props,
        body: None,
    }
}

/// Variables that processes get when they start, from all `environment` objects.
#[derive(Default)]
pub struct Environment(BTreeMap<String, BTreeMap<String, String>>);

impl Program {
    /// What the program is called, without its folder
    pub fn file(&self) -> String {
        let first = self.command.first().map_or("", |c| c);
        first.rsplit('/').next().unwrap_or_default().to_owned()
    }
}

impl Environment {
    /// `may` says who can set which variable.
    pub fn update(&mut self, commands: &[Command], may: &mut dyn FnMut(&str, &str) -> bool) {
        for command in commands {
            match command {
                Command::Upsert { kind, id, props } | Command::Patch { kind, id, props }
                    if kind.as_ref() == "environment" =>
                {
                    let client = id.split_once(':').map_or("", |(client, _)| client);
                    let object = self.0.entry(id.to_string()).or_default();
                    if matches!(command, Command::Upsert { .. }) {
                        object.clear();
                    }
                    for prop in props {
                        let (Prop::Value { key, .. }
                        | Prop::Boolean { key }
                        | Prop::Remove { key }) = prop;
                        if !may(client, key) {
                            continue;
                        }
                        match prop {
                            Prop::Value { key, value } => {
                                object.insert(key.to_string(), value.to_string());
                            }
                            Prop::Boolean { key } | Prop::Remove { key } => {
                                object.remove(key.as_ref());
                            }
                        }
                    }
                }
                Command::Destroy { kind, id } if kind.as_ref() == "environment" => {
                    self.0.remove(id.as_ref());
                }
                _ => {}
            }
        }
    }

    pub fn all(&self) -> impl Iterator<Item = (String, String)> {
        let all = self.0.values().flatten();
        all.map(|(k, v)| (k.clone(), v.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(payload: &str) -> Vec<Command> {
        byo::parser::parse(payload).unwrap()
    }

    #[test]
    fn requests() {
        let get = |payload| ask(&parse(payload)[0]).unwrap().2;
        let ask = get(
            "?start 0 session command=\"/usr/bin/foot -e 'a b'\" env=\"A='1 2' B=\" folder=/tmp foreign",
        );
        let program = Program {
            name: "app-foot".into(),
            command: vec!["/usr/bin/foot".into(), "-e".into(), "a b".into()],
            environment: vec![("A".into(), "1 2".into()), ("B".into(), String::new())],
            folder: Some("/tmp".into()),
            is_foreign: true,
            is_background: false,
            sandbox: None,
        };
        assert_eq!(ask, Ok(Ask::Start(program)));
        assert_eq!(get("?start 0 session"), Err("invalid"));
        assert_eq!(get("?start 0 session command=\"a 'b\""), Err("invalid"));
        assert_eq!(get("?start 0 session command=a env=b"), Err("invalid"));
        let choice = Decision::Choice {
            app: "app-a".into(),
            permission: "calendars".into(),
            allowed: Some(false),
            end: true,
        };
        assert_eq!(
            get("?decide 0 session app=app-a permission=calendars answer=deny end"),
            Ok(Ask::Decide(choice))
        );
        assert_eq!(
            get("?decide 0 session app=app-a permission=calendars answer=yes"),
            Err("invalid")
        );
        assert_eq!(get("?rules 0 session"), Ok(Ask::Rules));
        let change = Ask::ChangeRules {
            rules: "[[rule]]\n".into(),
            revision: 3,
        };
        let asked = get("?change-rules 0 session rules=\"[[rule]]\\n\" revision=3");
        assert_eq!(asked, Ok(change));
        assert_eq!(get("?change-rules 0 session rules=x"), Err("invalid"));
        let trial = Trial {
            process: "notes".into(),
            action: "event".into(),
            what: "view".into(),
            part: "click".into(),
            of: "mail".into(),
            rules: None,
        };
        let asked =
            get("?try-rule 0 session process=notes action=event what=view part=click to=mail");
        assert_eq!(asked, Ok(Ask::Try(trial)));
        assert_eq!(get("?try-rule 0 session process=notes"), Err("invalid"));
        let refused = Ask::Refused {
            after: 7,
            with_allowed: true,
        };
        assert_eq!(get("?refused 0 session after=7 allowed"), Ok(refused));
        assert_eq!(get("?dance 0 session"), Err("unhandled"));
        let end = Ask::End {
            process: Some("app-a".into()),
            force: false,
        };
        assert_eq!(get("?end 0 session process=orchestrator:app-a"), Ok(end));
    }

    #[test]
    fn environment() {
        let mut environment = Environment::default();
        let mut update = |payload| {
            environment.update(&parse(payload), &mut |c, _| c == "a");
            environment.all().collect::<Vec<_>>()
        };
        let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        assert_eq!(
            update("+environment a:x A=1 B=2 +environment b:x C=3"),
            [pair("A", "1"), pair("B", "2")]
        );
        assert_eq!(update("@environment a:x ~A B=3"), [pair("B", "3")]);
        assert_eq!(update("-environment a:x"), []);
    }
}
