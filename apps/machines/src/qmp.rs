//! Talks to QEMU over a socket, in JSON: commands go out, and answers and events come back.

use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

/// A line that is longer can only be a mistake.
const MOST_BYTES: u64 = 16 << 20;

/// It answers at once, unless something is wrong with it.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Something has happened, such as `SHUTDOWN`, with what there is to say about it
    Event(String, Value),
    /// The answer to a command, by the name that this was given
    Answer(String, Result<Value, String>),
    /// QEMU has ended.
    Closed,
}

pub struct Qmp(UnixStream);

type Lines = BufReader<UnixStream>;

fn read(lines: &mut Lines) -> io::Result<Value> {
    let mut line = Vec::new();
    let count = lines.take(MOST_BYTES).read_until(b'\n', &mut line)?;
    if count == 0 || !line.ends_with(b"\n") {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    serde_json::from_slice(&line).map_err(io::Error::other)
}

/// What a line means. Greetings and so on mean nothing.
fn parse(mut value: Value) -> Option<Heard> {
    if let Some(name) = value["event"].as_str() {
        let name = name.to_owned();
        return Some(Heard::Event(name, value["data"].take()));
    }
    let id = value["id"].as_str().unwrap_or_default().to_owned();
    if let Some(why) = value["error"]["desc"].as_str() {
        return Some(Heard::Answer(id, Err(why.to_owned())));
    }
    let answer = value.get_mut("return")?.take();
    Some(Heard::Answer(id, Ok(answer)))
}

impl Qmp {
    /// Say hello, which doesn't take long. `say` hears everything afterwards, from another thread.
    pub fn connect(path: &Path, say: impl Fn(Heard) + Send + 'static) -> io::Result<Self> {
        Self::start(UnixStream::connect(path)?, say)
    }

    fn start(stream: UnixStream, say: impl Fn(Heard) + Send + 'static) -> io::Result<Self> {
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let mut lines = BufReader::new(stream.try_clone()?);
        let hello = read(&mut lines)?;
        if hello.get("QMP").is_none() {
            return Err(io::Error::other("this isn’t QEMU"));
        }
        let qmp = Self(stream);
        qmp.send("hello", "qmp_capabilities", Value::Null);
        while !matches!(parse(read(&mut lines)?), Some(Heard::Answer(..))) {}
        qmp.0.set_read_timeout(None)?;
        std::thread::spawn(move || {
            loop {
                match read(&mut lines) {
                    Ok(value) => parse(value).into_iter().for_each(&say),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            say(Heard::Closed);
        });
        Ok(qmp)
    }

    /// `id` is what the answer is called. `arguments` can be null.
    pub fn send(&self, id: &str, command: &str, arguments: Value) {
        let mut message = json!({ "execute": command, "id": id });
        if !arguments.is_null() {
            message["arguments"] = arguments;
        }
        // If QEMU has ended, the other thread notices.
        if let Err(e) = (&self.0).write_all(format!("{message}\n").as_bytes()) {
            tracing::debug!("can't write to QEMU: {e}");
        }
    }

    /// QEMU goes on without us.
    pub fn close(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

impl Drop for Qmp {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn a_conversation() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let qemu = std::thread::spawn(move || {
            let mut lines = BufReader::new(theirs.try_clone().unwrap());
            let mut line = move || {
                let mut line = String::new();
                lines.read_line(&mut line).unwrap();
                serde_json::from_str::<Value>(&line).unwrap()
            };
            let write = |text: &str| (&theirs).write_all(text.as_bytes()).unwrap();
            write("{\"QMP\": {\"version\": {}, \"capabilities\": []}}\r\n");
            assert_eq!(line()["execute"], "qmp_capabilities");
            write("{\"return\": {}, \"id\": \"hello\"}\r\n");
            let command = line();
            assert_eq!(command["arguments"]["name"], "a \"b\"");
            write("{\"timestamp\": {}, \"event\": \"SHUTDOWN\", \"data\": {\"guest\": true}}\r\n");
            write(
                "{\"id\": \"x\", \"error\": {\"class\": \"GenericError\", \"desc\": \"No\"}}\r\n",
            );
        });
        let (sender, heard) = mpsc::channel();
        let qmp = Qmp::start(ours, move |h| drop(sender.send(h))).unwrap();
        qmp.send("x", "test", json!({ "name": "a \"b\"" }));
        let event = Heard::Event("SHUTDOWN".into(), json!({ "guest": true }));
        assert_eq!(heard.recv().unwrap(), event);
        let answer = Heard::Answer("x".into(), Err("No".into()));
        assert_eq!(heard.recv().unwrap(), answer);
        assert_eq!(heard.recv().unwrap(), Heard::Closed);
        qemu.join().unwrap();
    }
}
