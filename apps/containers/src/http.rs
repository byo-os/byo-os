//! HTTP/1.1 over a Unix socket or to another computer, as container engines speak it: one connection for each request, answers that
//! never end, and connections that turn into something else.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

/// Lists of thousands of containers aren't larger than that.
const LARGEST: u64 = 64 * 1024 * 1024;

/// A line of the head isn't longer than that.
const LINE: u64 = 64 * 1024;

const TO_CONNECT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    Unix(PathBuf),
    /// With a port
    Tcp(String),
}

/// A connection
#[derive(Debug)]
pub enum Socket {
    Unix(UnixStream),
    Tcp(TcpStream),
}

impl Socket {
    pub fn connect(to: &Address) -> io::Result<Self> {
        match to {
            Address::Unix(path) => UnixStream::connect(path).map(Self::Unix),
            Address::Tcp(address) => {
                let mut last = io::Error::from(io::ErrorKind::NotFound);
                for one in address.to_socket_addrs()? {
                    match TcpStream::connect_timeout(&one, TO_CONNECT) {
                        Ok(stream) => return Ok(Self::Tcp(stream)),
                        Err(e) => last = e,
                    }
                }
                Err(last)
            }
        }
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        match self {
            Self::Unix(s) => s.try_clone().map(Self::Unix),
            Self::Tcp(s) => s.try_clone().map(Self::Tcp),
        }
    }

    fn set_patience(&self, patience: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Unix(s) => {
                s.set_read_timeout(patience)?;
                s.set_write_timeout(patience)
            }
            Self::Tcp(s) => {
                s.set_read_timeout(patience)?;
                s.set_write_timeout(patience)
            }
        }
    }

    /// End it, also for whoever waits for something from it.
    pub fn end(&self) {
        // It may have ended already.
        let _ = match self {
            Self::Unix(s) => s.shutdown(Shutdown::Both),
            Self::Tcp(s) => s.shutdown(Shutdown::Both),
        };
    }
}

impl Read for Socket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Unix(s) => s.read(buffer),
            Self::Tcp(s) => s.read(buffer),
        }
    }
}

impl Write for Socket {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self {
            Self::Unix(s) => s.write(data),
            Self::Tcp(s) => s.write(data),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn wrong(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// Part of a path or a query
pub fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            _ => out += &format!("%{byte:02X}"),
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct Request {
    method: &'static str,
    path: String,
    body: Option<String>,
    /// The connection is for something else after the answer.
    upgrades: bool,
}

impl Request {
    /// Whatever isn't known to be plain has to be encoded already in `path`.
    pub fn new(method: &'static str, path: impl Into<String>) -> Self {
        Self {
            method,
            path: path.into(),
            body: None,
            upgrades: false,
        }
    }

    pub fn query(mut self, name: &str, value: &str) -> Self {
        self.path.push(match self.path.contains('?') {
            true => '&',
            false => '?',
        });
        self.path += &format!("{name}={}", encode(value));
        self
    }

    pub fn json(mut self, body: &Value) -> Self {
        self.body = Some(body.to_string());
        self
    }

    pub fn upgrade(mut self) -> Self {
        self.upgrades = true;
        self
    }

    /// Put something before the path, such as a version.
    pub fn below(mut self, start: &str) -> Self {
        self.path.insert_str(0, start);
        self
    }

    fn write(&self, host: &str) -> Vec<u8> {
        let mut head = format!(
            "{} {} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: byo-containers\r\n",
            self.method, self.path
        );
        head += match self.upgrades {
            true => "Connection: Upgrade\r\nUpgrade: tcp\r\n",
            false => "Connection: close\r\n",
        };
        let body = self.body.as_deref().unwrap_or_default();
        if self.body.is_some() {
            head += "Content-Type: application/json\r\n";
        }
        if self.method != "GET" {
            head += &format!("Content-Length: {}\r\n", body.len());
        }
        format!("{head}\r\n{body}").into_bytes()
    }

    /// Send it, and read the head of the answer. Nothing may take longer than `patience`, which counts for what is read of the
    /// answer later as well, unless `goes_on`.
    pub fn send(
        &self,
        to: &Address,
        patience: Duration,
        goes_on: bool,
    ) -> io::Result<Answer<Socket>> {
        let mut socket = Socket::connect(to)?;
        socket.set_patience(Some(patience))?;
        let host = match to {
            Address::Unix(_) => "localhost",
            Address::Tcp(address) => address,
        };
        socket.write_all(&self.write(host))?;
        let answer = read(socket)?;
        if goes_on && let Err(e) = answer.body.from.get_ref().set_patience(None) {
            // macOS says so if the other side has ended already.
            tracing::debug!("can't wait for longer: {e}");
        }
        Ok(answer)
    }
}

pub struct Answer<R> {
    pub status: u16,
    pub body: Body<R>,
}

impl<R> std::fmt::Debug for Answer<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Answer({})", self.status)
    }
}

/// How one knows where it ends
#[derive(Debug, Clone, Copy, PartialEq)]
enum Length {
    /// So much is left.
    Known(u64),
    /// So much is left of this chunk.
    Chunks {
        left: u64,
        is_first: bool,
    },
    ToEnd,
}

/// What comes after the head, without what is only there to send it
pub struct Body<R> {
    from: BufReader<R>,
    length: Length,
}

impl Body<Socket> {
    /// The same connection, to write to it or to end it
    pub fn socket(&self) -> io::Result<Socket> {
        self.from.get_ref().try_clone()
    }
}

impl<R: Read> Body<R> {
    /// All of it
    pub fn all(self) -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        self.take(LARGEST + 1).read_to_end(&mut data)?;
        match data.len() as u64 > LARGEST {
            true => Err(wrong("the answer is too long")),
            false => Ok(data),
        }
    }
}

impl<R: Read> Read for Body<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        if let Length::Chunks { left: 0, is_first } = self.length {
            if !is_first {
                line(&mut self.from)?;
            }
            let size = line(&mut self.from)?;
            let size = size.split(';').next().unwrap_or_default().trim();
            let size = u64::from_str_radix(size, 16).map_err(|_| wrong("a chunk has no size"))?;
            self.length = match size {
                0 => Length::Known(0),
                left => Length::Chunks {
                    left,
                    is_first: false,
                },
            };
        }
        let left = match &mut self.length {
            Length::Known(0) => return Ok(0),
            Length::ToEnd => return self.from.read(buffer),
            Length::Known(left) | Length::Chunks { left, .. } => left,
        };
        let most = usize::try_from(*left).unwrap_or(usize::MAX);
        let most = most.min(buffer.len());
        let count = self.from.read(&mut buffer[..most])?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        *left -= count as u64;
        Ok(count)
    }
}

fn line(from: &mut impl BufRead) -> io::Result<String> {
    let mut line = Vec::new();
    from.by_ref().take(LINE).read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Err(wrong("the answer isn't complete"));
    }
    Ok(String::from_utf8_lossy(&line).trim_end().to_owned())
}

pub fn read<R: Read>(from: R) -> io::Result<Answer<R>> {
    let mut from = BufReader::new(from);
    let first = line(&mut from)?;
    let status = first
        .strip_prefix("HTTP/1.")
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| wrong("this isn't HTTP"))?;
    let mut length = Length::ToEnd;
    let mut is_over = false;
    for _ in 0..200 {
        let line = line(&mut from)?;
        if line.is_empty() {
            is_over = true;
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let is_chunked = matches!(length, Length::Chunks { .. });
        match name.to_ascii_lowercase().as_str() {
            "transfer-encoding" if value.to_ascii_lowercase().contains("chunked") => {
                length = Length::Chunks {
                    left: 0,
                    is_first: true,
                };
            }
            "content-length" if !is_chunked => {
                let count = value.trim().parse();
                length = Length::Known(count.map_err(|_| wrong("the length isn't a number"))?);
            }
            _ => {}
        }
    }
    if !is_over {
        return Err(wrong("the head of the answer is too long"));
    }
    if matches!(status, 204 | 304) {
        length = Length::Known(0);
    } else if status == 101 {
        length = Length::ToEnd;
    }
    Ok(Answer {
        status,
        body: Body { from, length },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn body(text: &str) -> io::Result<(u16, String)> {
        let answer = read(text.as_bytes())?;
        let status = answer.status;
        Ok((status, String::from_utf8(answer.body.all()?).unwrap()))
    }

    #[test]
    fn answers() {
        let text = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}more";
        assert_eq!(body(text).unwrap(), (200, "{}".into()));
        let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
        let text = format!("{head}3\r\nabc\r\nA;x\r\n0123456789\r\n0\r\n\r\n");
        assert_eq!(body(&text).unwrap(), (200, "abc0123456789".into()));
        assert!(body(&format!("{head}5\r\nabc")).is_err());
        assert!(body(&format!("{head}x\r\nabc")).is_err());
        let text = "HTTP/1.1 101 UPGRADED\r\nConnection: Upgrade\r\n\r\nhello";
        assert_eq!(body(text).unwrap(), (101, "hello".into()));
        assert_eq!(
            body("HTTP/1.1 204 No Content\r\n\r\n").unwrap(),
            (204, String::new())
        );
        assert!(body("SSH-2.0\r\n\r\n").is_err());
        assert!(body("HTTP/1.1 200 OK\r\nA: b").is_err());
    }

    #[test]
    fn requests() {
        let request = Request::new("POST", "/containers/create")
            .query("name", "a b&c")
            .json(&json!({"Image": "x"}))
            .below("/v1.44");
        let text = String::from_utf8(request.write("localhost")).unwrap();
        assert!(
            text.starts_with("POST /v1.44/containers/create?name=a%20b%26c HTTP/1.1\r\n"),
            "{text}"
        );
        assert!(
            text.ends_with("Content-Length: 13\r\n\r\n{\"Image\":\"x\"}"),
            "{text}"
        );
        let text = Request::new("GET", "/a").query("x", "1").query("y", "2");
        assert_eq!(text.path, "/a?x=1&y=2");
    }

    /// Over a real socket, with something that goes on in both directions
    #[test]
    fn a_connection_that_becomes_a_terminal() {
        let folder =
            std::env::temp_dir().join(format!("byo-containers-http-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("s");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap());
            while !line(&mut lines).unwrap().is_empty() {}
            stream
                .write_all(b"HTTP/1.1 101 UPGRADED\r\nUpgrade: tcp\r\n\r\n$ ")
                .unwrap();
            let mut typed = [0; 2];
            lines.read_exact(&mut typed).unwrap();
            stream.write_all(&typed).unwrap();
        });
        let request = Request::new("POST", "/exec/1/start").upgrade();
        let answer = request
            .send(&Address::Unix(path), Duration::from_secs(10), true)
            .unwrap();
        assert_eq!(answer.status, 101);
        answer.body.socket().unwrap().write_all(b"ls").unwrap();
        assert_eq!(answer.body.all().unwrap(), b"$ ls");
        server.join().unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }
}
