//! JSON-RPC with a program that was started for it: one message per line, over stdin and stdout.
//!
//! What goes over it isn't logged, as there can be anything in it, also secrets.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
#[cfg(not(target_os = "wasi"))]
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Longer messages would only fill the memory.
const LONGEST: u64 = 64 << 20;

/// How many lines of stderr are kept, to show why a program has ended
const LAST_WORDS: usize = 12;

pub const NOT_FOUND: i64 = -32601;
pub const WRONG: i64 = -32602;
pub const FAILED: i64 = -32603;
pub const CANCELLED: i64 = -32800;
pub const NEEDS_LOGIN: i64 = -32000;
pub const NO_SUCH_THING: i64 = -32002;

#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub code: i64,
    pub message: String,
}

impl Failure {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Many only say what is wrong in `data`.
    fn read(error: &Value) -> Self {
        let message = error["message"].as_str().unwrap_or("Something went wrong");
        let data = &error["data"];
        let more = ["details", "message", "error"].iter();
        let more = more.filter_map(|name| data[*name].as_str()).next();
        let more = more.or(data.as_str()).filter(|m| !message.contains(m));
        Self {
            code: error["code"].as_i64().unwrap_or(FAILED),
            message: more.map_or(message.to_owned(), |more| format!("{message}: {more}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notice {
        method: String,
        params: Value,
    },
    Answer {
        id: Value,
        result: Result<Value, Failure>,
    },
}

/// `None` if it isn't one. Some programs write other things to stdout before they begin.
pub fn read(line: &str) -> Option<Message> {
    let mut value: Value = serde_json::from_str(line).ok()?;
    let object = value.as_object_mut()?;
    let id = object.remove("id");
    let params = object.remove("params").unwrap_or(Value::Null);
    if let Some(method) = object.get("method") {
        let method = method.as_str()?.to_owned();
        return Some(match id {
            Some(id) => Message::Request { id, method, params },
            None => Message::Notice { method, params },
        });
    }
    let result = match (object.remove("result"), object.get("error")) {
        (_, Some(error)) if !error.is_null() => Err(Failure::read(error)),
        (Some(result), _) => Ok(result),
        _ => return None,
    };
    Some(Message::Answer { id: id?, result })
}

/// What to start
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Launch {
    #[serde(with = "crate::news::lossy")]
    pub program: PathBuf,
    pub words: Vec<String>,
    pub variables: Vec<(String, String)>,
    #[serde(with = "crate::news::lossy_option")]
    pub folder: Option<PathBuf>,
}

impl Launch {
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(&self.words)
            .env("PATH", crate::agents::search_path())
            .envs(self.variables.iter().map(|(k, v)| (k, v)))
            // That is who we are, not what the agent is.
            .env_remove("BYO_CLIENT");
        if let Some(folder) = self.folder.as_ref().filter(|f| f.is_dir()) {
            command.current_dir(folder).env("PWD", folder);
        }
        command
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Message(Message),
    /// It has ended, and why. Nothing comes after that.
    Ended(String),
}

/// A program that runs. It ends when this is dropped.
pub struct Connection {
    input: Option<Sender<String>>,
    next: u64,
    group: i32,
    has_ended: Arc<AtomicBool>,
}

#[cfg(not(target_os = "wasi"))]
fn describe(status: io::Result<ExitStatus>) -> String {
    match status {
        Ok(status) => match (status.code(), status.signal()) {
            (Some(0), _) => "The agent quit.".to_owned(),
            (Some(127), _) => "The agent’s program can’t be found.".to_owned(),
            (Some(code), _) => format!("The agent quit with status {code}."),
            (None, Some(signal)) => format!("The agent crashed with signal {signal}."),
            (None, None) => "The agent crashed.".to_owned(),
        },
        Err(e) => format!("The agent quit: {e}"),
    }
}

/// Read a line, unless it is too long.
fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<bool> {
    line.clear();
    let count = reader.take(LONGEST).read_until(b'\n', line)?;
    if count as u64 == LONGEST {
        return Err(io::Error::other("a message is too long"));
    }
    Ok(count > 0)
}

impl Connection {
    /// `tell` gets what it says. It returns whether anyone still wants it.
    #[cfg(not(target_os = "wasi"))]
    pub fn start(
        launch: &Launch,
        tell: impl Fn(Event) -> bool + Clone + Send + 'static,
    ) -> io::Result<Self> {
        let mut child = launch
            .command()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Whatever it starts itself ends with it.
            .process_group(0)
            .spawn()?;
        let missing = || io::Error::other("there is no pipe");
        let mut stdin = child.stdin.take().ok_or_else(missing)?;
        let stdout = child.stdout.take().ok_or_else(missing)?;
        let stderr = child.stderr.take().ok_or_else(missing)?;
        let group = child.id() as i32;
        let has_ended = Arc::new(AtomicBool::new(false));

        // One that doesn't read shouldn't hold up anything else.
        let (input, inputs) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            while let Ok(line) = inputs.recv() {
                let result = stdin.write_all(line.as_bytes());
                if result.and_then(|()| stdin.flush()).is_err() {
                    break;
                }
            }
        });

        let words = Arc::new(Mutex::new(VecDeque::new()));
        let last_words = words.clone();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut line = Vec::new();
            while let Ok(true) = read_line(&mut reader, &mut line) {
                let line = String::from_utf8_lossy(&line).trim_end().to_owned();
                let mut words = words.lock().expect("nobody panics with it");
                if !line.is_empty() {
                    words.push_back(line);
                }
                if words.len() > LAST_WORDS {
                    words.pop_front();
                }
            }
        });

        let (done, is_done) = mpsc::channel();
        let tell_messages = tell.clone();
        std::thread::spawn(move || drop(done.send(pass_on(stdout, &tell_messages))));
        let ended = has_ended.clone();
        std::thread::spawn(move || {
            let (status, trouble) = wait(child, group, &is_done);
            ended.store(true, Ordering::Release);
            // What it wrote at the end is still on its way.
            std::thread::sleep(Duration::from_millis(50));
            let words = last_words.lock().expect("nobody panics with it");
            let words: Vec<String> = words.iter().cloned().collect();
            let why = trouble.unwrap_or_else(|| describe(status));
            tell(Event::Ended(
                [why, words.join("\n")].join("\n").trim().to_owned(),
            ));
        });
        Ok(Self {
            input: Some(input),
            next: 0,
            group,
            has_ended,
        })
    }

    fn send(&self, message: &Value) {
        if let Some(input) = &self.input {
            // It only fails if the program is gone.
            let _ = input.send(format!("{message}\n"));
        }
    }

    #[cfg(target_os = "wasi")]
    pub fn start(
        _: &Launch,
        _: impl Fn(Event) -> bool + Clone + Send + 'static,
    ) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "External agents need a BYO host.",
        ))
    }

    pub fn request(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    pub fn answer(&self, id: &Value, result: Result<Value, Failure>) {
        self.send(&match result {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(e) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": e.code, "message": e.message},
            }),
        });
    }
}

/// Give all messages to `tell`, and say what was wrong if it wasn't just the end.
fn pass_on(stdout: impl Read, tell: &impl Fn(Event) -> bool) -> Option<String> {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        match read_line(&mut reader, &mut line) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(e) => return Some(format!("The agent’s response can’t be read: {e}")),
        }
        let message = std::str::from_utf8(&line).ok().and_then(read);
        if let Some(message) = message
            && !tell(Event::Message(message))
        {
            return Some("Nobody listens any more.".to_owned());
        }
    }
}

/// Wait until it ends, and say what was wrong if there was something. Others that it has started can still have
/// its stdout open then. One that has closed that can't say anything any more, so it has to go after a moment.
#[cfg(not(target_os = "wasi"))]
fn wait(
    mut child: Child,
    group: i32,
    is_done: &Receiver<Option<String>>,
) -> (io::Result<ExitStatus>, Option<String>) {
    let moment = Duration::from_millis(100);
    let mut trouble = None;
    let mut left = None;
    loop {
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(status)) => {
                if left.is_none() {
                    trouble = is_done.recv_timeout(3 * moment).ok().flatten();
                }
                return (Ok(status), trouble);
            }
            Err(e) => return (Err(e), trouble),
        }
        match left {
            None => {
                if let Ok(found) = is_done.recv_timeout(moment) {
                    left = Some(if found.is_some() { 0 } else { 20 });
                    trouble = found;
                }
            }
            Some(0) => {
                // SAFETY: It only sends a signal, to a group whose leader wasn't waited for yet.
                unsafe { libc::kill(-group, libc::SIGKILL) };
                return (child.wait(), trouble);
            }
            Some(count) => {
                left = Some(count - 1);
                std::thread::sleep(moment);
            }
        }
    }
}

#[cfg(not(target_os = "wasi"))]
impl Drop for Connection {
    fn drop(&mut self) {
        // This closes its stdin, which is how it knows.
        self.input = None;
        if !self.has_ended.load(Ordering::Acquire) {
            // SAFETY: It only sends a signal.
            unsafe { libc::kill(-self.group, libc::SIGTERM) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages() {
        let request = read(r#"{"jsonrpc":"2.0","id":"a","method":"x/y","params":{"b":1}}"#);
        let params = json!({"b": 1});
        let id = json!("a");
        let method = "x/y".to_owned();
        assert_eq!(request, Some(Message::Request { id, method, params }));
        let notice = read(r#"{"method":"x"}"#);
        assert!(matches!(notice, Some(Message::Notice { params, .. }) if params.is_null()));
        let answer = read(r#"{"id":3,"result":null}"#);
        assert_eq!(
            answer,
            Some(Message::Answer {
                id: json!(3),
                result: Ok(Value::Null),
            })
        );
        for line in [
            "",
            "hello",
            "[1]",
            "{}",
            "3",
            r#"{"id":1}"#,
            r#"{"result":1}"#,
        ] {
            assert_eq!(read(line), None, "{line}");
        }
    }

    #[test]
    fn failures() {
        let error = |line: &str| match read(line) {
            Some(Message::Answer { result: Err(e), .. }) => e,
            other => panic!("{other:?}"),
        };
        let e = error(r#"{"id":1,"error":{"code":-32000,"message":"Sign in"}}"#);
        assert_eq!(e, Failure::new(NEEDS_LOGIN, "Sign in"));
        let e = error(r#"{"id":1,"error":{"code":-1,"message":"No","data":{"details":"why"}}}"#);
        assert_eq!(e.message, "No: why");
        let e = error(r#"{"id":1,"result":null,"error":{}}"#);
        assert_eq!(e.code, FAILED);
    }

    fn run(script: &str) -> (Connection, Receiver<Event>) {
        let launch = Launch {
            program: "/bin/sh".into(),
            words: vec!["-c".into(), script.into()],
            ..Launch::default()
        };
        let (sender, events) = mpsc::channel();
        let connection = Connection::start(&launch, move |e| sender.send(e).is_ok());
        (connection.unwrap(), events)
    }

    fn next(events: &Receiver<Event>) -> Event {
        events.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[test]
    fn programs() {
        // It answers with the request itself, exactly as it came: without `-r`, and with `echo`, a shell
        // changes the line breaks in it.
        let script = r#"echo Welcome; read -r a; printf '{"id":1,"result":%s}\n' "$a"; echo why >&2; exit 4"#;
        let (mut connection, events) = run(script);
        assert_eq!(connection.request("m", json!({"text": "a\nb"})), 1);
        let Event::Message(Message::Answer {
            result: Ok(sent), ..
        }) = next(&events)
        else {
            panic!("no answer");
        };
        assert_eq!(sent["method"], "m");
        assert_eq!(sent["params"]["text"], "a\nb");
        let end = "The agent quit with status 4.\nwhy".to_owned();
        assert_eq!(next(&events), Event::Ended(end));
    }

    #[test]
    fn it_ends_with_us() {
        let (connection, events) = run("sleep 60");
        drop(connection);
        assert!(matches!(next(&events), Event::Ended(why) if why.contains("signal")));
    }
}
