//! Talking to a Syncthing of ours over its socket. HTTP/1.0 is enough, as each answer then ends with the connection.

use std::io::{self, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

/// What it lists can be long, but not that long.
const LONGEST: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Rest {
    pub socket: PathBuf,
    pub key: String,
}

fn wrong(what: impl Into<String>) -> io::Error {
    io::Error::other(what.into())
}

/// The status and the content of an answer
fn parse(answer: &[u8]) -> io::Result<(u16, &[u8])> {
    let end = answer.windows(4).position(|w| w == b"\r\n\r\n");
    let (head, body) = answer.split_at(end.ok_or_else(|| wrong("the answer is incomplete"))?);
    let head = String::from_utf8_lossy(head);
    let first = head.lines().next().unwrap_or_default();
    let status = first.split(' ').nth(1).and_then(|s| s.parse().ok());
    let status = status.ok_or_else(|| wrong("the answer isn't HTTP"))?;
    let body = body.get(4..).unwrap_or_default();
    let length = head.lines().find_map(|l| {
        let (name, value) = l.split_once(':')?;
        name.eq_ignore_ascii_case("content-length")
            .then(|| value.trim().parse::<usize>().ok())?
    });
    match length.is_some_and(|l| l != body.len()) {
        true => Err(wrong("the answer is incomplete")),
        false => Ok((status, body)),
    }
}

impl Rest {
    fn ask(
        &self,
        how: &str,
        path: &str,
        body: Option<&Value>,
        wait: Duration,
    ) -> io::Result<Value> {
        let mut socket = UnixStream::connect(&self.socket)?;
        socket.set_read_timeout(Some(wait))?;
        socket.set_write_timeout(Some(wait))?;
        let body = body.map_or_else(String::new, Value::to_string);
        write!(
            socket,
            "{how} {path} HTTP/1.0\r\nHost: localhost\r\nX-API-Key: {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            self.key,
            body.len()
        )?;
        let mut answer = Vec::new();
        socket.take(LONGEST).read_to_end(&mut answer)?;
        let (status, body) = parse(&answer)?;
        if !(200..300).contains(&status) {
            let text = String::from_utf8_lossy(body);
            let text = byo_kit::out::clean(text.trim(), 200);
            return Err(wrong(format!("{how} {path}: {status} {text}")));
        }
        // Some only say that it is done.
        Ok(serde_json::from_slice(body).unwrap_or(Value::Null))
    }

    pub fn get(&self, path: &str) -> io::Result<Value> {
        self.ask("GET", path, None, Duration::from_secs(20))
    }

    /// For what takes until something happens
    pub fn wait(&self, path: &str, wait: Duration) -> io::Result<Value> {
        self.ask("GET", path, None, wait)
    }

    pub fn put(&self, path: &str, body: &Value) -> io::Result<()> {
        self.ask("PUT", path, Some(body), Duration::from_secs(20))
            .map(drop)
    }

    pub fn post(&self, path: &str, body: Option<&Value>) -> io::Result<Value> {
        self.ask("POST", path, body, Duration::from_secs(60))
    }

    pub fn delete(&self, path: &str) -> io::Result<()> {
        self.ask("DELETE", path, None, Duration::from_secs(20))
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers() {
        let fine = b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(parse(fine).unwrap(), (200, &b"{}"[..]));
        assert_eq!(parse(b"HTTP/1.0 403 No\r\n\r\n").unwrap(), (403, &b""[..]));
        for wrong in [
            &b""[..],
            b"HTTP/1.0 200 OK\r\n",
            b"hello\r\n\r\n",
            b"HTTP/1.0 200 OK\r\nContent-Length: 9\r\n\r\n{}",
        ] {
            assert!(parse(wrong).is_err());
        }
    }
}
