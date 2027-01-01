//! Asking Transmission something: JSON in HTTP, to this computer only. See `docs/rpc-spec.md` in its sources. This is
//! the protocol of version 4.0, which newer ones understand, too.

use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo_kit::tr;
use serde_json::{Value, json};

pub const USER: &str = "byo";

const PATIENCE: Duration = Duration::from_secs(20);

/// An answer with a hundred thousand files is about 30 MB.
const LARGEST: u64 = 256 * 1024 * 1024;

/// Headers aren't longer than that.
const HEAD: u64 = 64 * 1024;

#[derive(Debug)]
pub enum Error {
    /// It doesn't answer.
    Gone(io::Error),
    /// It says that something is wrong.
    Refused(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gone(e) => f.write_str(&tr!("Transmission isn’t responding: {error}", error = e)),
            Self::Refused(why) => write!(f, "{why}"),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Gone(e)
    }
}

pub struct Client {
    port: u16,
    login: String,
    /// It changes now and then, and is in the answer to a request with the wrong one.
    session: String,
}

#[derive(Debug, PartialEq)]
struct Answer {
    status: u16,
    session: Option<String>,
    body: Vec<u8>,
}

fn wrong(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

impl Client {
    pub fn new(port: u16, password: &str) -> Self {
        Self {
            port,
            login: BASE64.encode(format!("{USER}:{password}")),
            session: String::new(),
        }
    }

    pub fn call(&mut self, method: &str, arguments: Value) -> Result<Value, Error> {
        let request = json!({ "method": method, "arguments": arguments });
        let request = request.to_string();
        let mut answer = self.post(&request)?;
        if answer.status == 409 {
            self.session = answer.session.take().unwrap_or_default();
            answer = self.post(&request)?;
        }
        if answer.status != 200 {
            return Err(Error::Refused(tr!(
                "Transmission returned error {number}.",
                number = answer.status
            )));
        }
        let mut answer: Value =
            serde_json::from_slice(&answer.body).map_err(|_| wrong("this isn’t JSON"))?;
        match answer["result"].as_str() {
            Some("success") => Ok(answer["arguments"].take()),
            Some(why) => Err(Error::Refused(why.to_owned())),
            None => Err(wrong("there is no result").into()),
        }
    }

    fn post(&self, body: &str) -> io::Result<Answer> {
        let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.port);
        let mut stream = TcpStream::connect_timeout(&address.into(), PATIENCE)?;
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let head = format!(
            "POST /transmission/rpc HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Basic {}\r\n\
             X-Transmission-Session-Id: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n",
            self.port,
            self.login,
            self.session,
            body.len()
        );
        stream.write_all(head.as_bytes())?;
        stream.write_all(body.as_bytes())?;
        read(&mut BufReader::new(stream))
    }
}

fn line(from: &mut impl BufRead) -> io::Result<String> {
    let mut line = String::new();
    from.by_ref().take(HEAD).read_line(&mut line)?;
    if !line.ends_with('\n') {
        return Err(wrong("the answer isn’t complete"));
    }
    Ok(line.trim_end().to_owned())
}

fn read(from: &mut impl BufRead) -> io::Result<Answer> {
    let first = line(from)?;
    let status = first
        .strip_prefix("HTTP/1.")
        .and_then(|l| l.split(' ').nth(1));
    let status = status
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| wrong("this isn’t HTTP"))?;
    let (mut length, mut session, mut is_chunked) = (None, None, false);
    for _ in 0..100 {
        let line = line(from)?;
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse::<u64>().ok(),
            "transfer-encoding" => is_chunked = value.eq_ignore_ascii_case("chunked"),
            // It goes into a header of ours again.
            "x-transmission-session-id" => {
                let is_known = |b: u8| b.is_ascii_alphanumeric();
                session = Some(value.to_owned()).filter(|v| v.bytes().all(is_known));
            }
            _ => {}
        }
    }
    let mut body = Vec::new();
    if is_chunked {
        chunks(from, &mut body)?;
    } else {
        let length = length.unwrap_or(LARGEST);
        if length > LARGEST {
            return Err(wrong("the answer is too long"));
        }
        from.by_ref().take(length).read_to_end(&mut body)?;
    }
    Ok(Answer {
        status,
        session,
        body,
    })
}

fn chunks(from: &mut impl BufRead, body: &mut Vec<u8>) -> io::Result<()> {
    loop {
        let line = line(from)?;
        let size = line.split(';').next().unwrap_or_default().trim();
        let size = u64::from_str_radix(size, 16).map_err(|_| wrong("a part has no size"))?;
        if size == 0 {
            return Ok(());
        }
        if size > LARGEST - body.len() as u64 {
            return Err(wrong("the answer is too long"));
        }
        if from.by_ref().take(size).read_to_end(body)? as u64 != size {
            return Err(wrong("the answer isn’t complete"));
        }
        self::line(from)?;
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn answers() {
        let read = |text: &str| read(&mut text.as_bytes());
        let answer = read("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}more").unwrap();
        assert_eq!((answer.status, &*answer.body), (200, &b"{}"[..]));
        let text = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\nA;x\r\n0123456789\r\n0\r\n\r\n";
        assert_eq!(read(text).unwrap().body, b"abc0123456789");
        let text =
            "HTTP/1.1 409 Conflict\r\nX-Transmission-Session-Id: aB3\r\nContent-Length: 0\r\n\r\n";
        assert_eq!(read(text).unwrap().session.as_deref(), Some("aB3"));
        for text in [
            "",
            "SSH-2.0\r\n",
            "HTTP/1.1 200",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nFFFFFFFFFFFF\r\n",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9\r\nabc",
            "HTTP/1.1 200 OK\r\nContent-Length: 99999999999\r\n\r\n",
        ] {
            assert!(read(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_call() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            let answers = [
                "HTTP/1.1 409 Conflict\r\nX-Transmission-Session-Id: xyz\r\nContent-Length: 0\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Length: 48\r\n\r\n{\"arguments\":{\"version\":\"4\"},\"result\":\"success\"}",
                "HTTP/1.1 200 OK\r\n\r\n{\"result\":\"no such thing\"}",
                "HTTP/1.1 401 Unauthorized\r\n\r\n",
            ];
            let ask = |answer: &str| {
                let (mut stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    reader.read_line(&mut head).unwrap();
                }
                let length = head.split("Content-Length: ").nth(1).unwrap();
                let length = length.lines().next().unwrap().parse().unwrap();
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                stream.write_all(answer.as_bytes()).unwrap();
                head + std::str::from_utf8(&body).unwrap()
            };
            answers.map(ask)
        });
        let mut client = Client::new(port, "secret");
        let answer = client.call("session-get", json!({ "fields": ["version"] }));
        assert_eq!(answer.unwrap()["version"], "4");
        let Err(Error::Refused(why)) = client.call("x", json!({})) else {
            panic!("it worked");
        };
        assert_eq!(why, "no such thing");
        assert!(matches!(
            client.call("x", json!({})),
            Err(Error::Refused(_))
        ));
        let asked = thread.join().unwrap();
        // "byo:secret"
        assert!(asked[0].contains("Authorization: Basic YnlvOnNlY3JldA==\r\n"));
        assert!(asked[1].contains("X-Transmission-Session-Id: xyz\r\n"));
        assert!(asked[1].contains("\"method\":\"session-get\""));
    }
}
