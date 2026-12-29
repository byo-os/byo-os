//! As much of HTTP/1.1 as is needed in the local network: for links that work there, and for LocalSend. Whoever is on the
//! other side can be anyone, so everything has a limit.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

/// All lines before the body
const LONGEST_HEAD: u64 = 16 * 1024;
/// How long to wait for more of something
pub const PATIENCE: Duration = Duration::from_secs(30);
/// How much of a body that nobody wanted is read, so that the answer arrives
const REST: u64 = 1024 * 1024;

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Head {
    /// The first line in three parts
    pub first: [String; 3],
    headers: Vec<(String, String)>,
}

impl Head {
    /// One without headers
    pub fn new(first: [String; 3]) -> Self {
        Self {
            first,
            headers: Vec::new(),
        }
    }

    pub fn method(&self) -> &str {
        &self.first[0]
    }

    pub fn path(&self) -> &str {
        self.first[1].split('?').next().unwrap_or_default()
    }

    pub fn query(&self) -> &str {
        self.first[1].split_once('?').map_or("", |(_, q)| q)
    }

    /// One value of the query. Others may write it with `%`.
    pub fn value(&self, name: &str) -> Option<String> {
        let mut pairs = self.query().split('&').filter_map(|p| p.split_once('='));
        decode(pairs.find(|(n, _)| *n == name)?.1)
    }

    pub fn header(&self, name: &str) -> &str {
        let mut all = self.headers.iter();
        let found = all.find(|(n, _)| n.eq_ignore_ascii_case(name));
        found.map_or("", |(_, value)| value)
    }

    /// The next head, or nothing if the other side is done
    fn read(from: &mut impl BufRead) -> io::Result<Option<Self>> {
        let mut from = from.take(LONGEST_HEAD);
        let mut line = || -> io::Result<Option<String>> {
            let mut line = Vec::new();
            from.read_until(b'\n', &mut line)?;
            if line.is_empty() {
                return Ok(None);
            }
            let end = line
                .strip_suffix(b"\n")
                .ok_or_else(|| invalid("a long head"))?;
            let end = end.strip_suffix(b"\r").unwrap_or(end);
            String::from_utf8(end.to_vec())
                .map(Some)
                .map_err(|_| invalid("a head that isn't text"))
        };
        let Some(first) = line()? else {
            return Ok(None);
        };
        let mut parts = first.splitn(3, ' ').map(str::to_owned);
        let mut head = Self {
            first: std::array::from_fn(|_| parts.next().unwrap_or_default()),
            headers: Vec::new(),
        };
        loop {
            let line = line()?.ok_or_else(|| invalid("half a head"))?;
            if line.is_empty() {
                return Ok(Some(head));
            }
            let (name, value) = line
                .split_once(':')
                .ok_or_else(|| invalid("an odd header"))?;
            // Two servers could understand these differently.
            if name.is_empty() || name.contains([' ', '\t']) {
                return Err(invalid("an odd header"));
            }
            head.headers
                .push((name.to_owned(), value.trim().to_owned()));
        }
    }

    fn body(&self, is_answer: bool) -> io::Result<Left> {
        let coding = self.header("transfer-encoding");
        let mut lengths = self
            .headers
            .iter()
            .filter(|h| h.0.eq_ignore_ascii_case("content-length"));
        let length = lengths.next();
        if lengths.next().is_some() || (length.is_some() && !coding.is_empty()) {
            return Err(invalid("two lengths"));
        }
        match length {
            _ if coding.eq_ignore_ascii_case("chunked") => Ok(Left::Chunked {
                left: 0,
                is_first: true,
            }),
            _ if !coding.is_empty() => Err(invalid("an unknown coding")),
            Some((_, text)) if text.bytes().all(|b| b.is_ascii_digit()) => Ok(Left::Length(
                text.parse().map_err(|_| invalid("an odd length"))?,
            )),
            Some(_) => Err(invalid("an odd length")),
            None if is_answer => Ok(Left::Open),
            None => Ok(Left::Length(0)),
        }
    }
}

fn decode(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut out = Vec::new();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'%' => {
                let digit = |b: Option<u8>| char::from(b?).to_digit(16);
                (digit(bytes.next())? * 16 + digit(bytes.next())?) as u8
            }
            b'+' => b' ',
            byte => byte,
        });
    }
    String::from_utf8(out).ok()
}

/// How much of a body is still to come
#[derive(Debug, PartialEq)]
enum Left {
    Length(u64),
    Chunked {
        left: u64,
        is_first: bool,
    },
    /// Until the connection ends
    Open,
}

/// A body, which ends with an error if it isn't complete
pub struct Body<'a, R> {
    from: &'a mut R,
    left: Left,
}

impl<R: BufRead> Body<'_, R> {
    fn line(&mut self) -> io::Result<String> {
        let mut line = Vec::new();
        (&mut *self.from).take(200).read_until(b'\n', &mut line)?;
        let line = line
            .strip_suffix(b"\n")
            .ok_or_else(|| invalid("half a chunk"))?;
        Ok(String::from_utf8_lossy(line).trim_end().to_owned())
    }

    /// Go to the next chunk. The last one has nothing in it.
    fn next(&mut self, is_first: bool) -> io::Result<u64> {
        if !is_first && !self.line()?.is_empty() {
            return Err(invalid("an odd chunk"));
        }
        let line = self.line()?;
        let digits = line.split(';').next().unwrap_or_default().trim();
        if digits.starts_with('+') {
            return Err(invalid("an odd chunk"));
        }
        let length = u64::from_str_radix(digits, 16).map_err(|_| invalid("an odd chunk"))?;
        if length == 0 {
            for _ in 0..20 {
                if self.line()?.is_empty() {
                    return Ok(0);
                }
            }
            return Err(invalid("too much after the chunks"));
        }
        Ok(length)
    }
}

impl<R: BufRead> Read for Body<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if into.is_empty() {
            return Ok(0);
        }
        if let Left::Chunked { left: 0, is_first } = self.left {
            let left = self.next(is_first)?;
            self.left = match left {
                0 => Left::Length(0),
                left => Left::Chunked {
                    left,
                    is_first: false,
                },
            };
        }
        let left = match &mut self.left {
            Left::Open => return self.from.read(into),
            Left::Length(0) => return Ok(0),
            Left::Length(left) | Left::Chunked { left, .. } => left,
        };
        let most = into.len().min(usize::try_from(*left).unwrap_or(usize::MAX));
        let count = self.from.read(&mut into[..most])?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        *left -= count as u64;
        Ok(count)
    }
}

/// All of it, if it isn't longer than that
pub fn whole(body: &mut dyn Read, most: usize) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    body.take(most as u64 + 1).read_to_end(&mut data)?;
    match data.len() <= most {
        true => Ok(data),
        false => Err(invalid("too long")),
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200..=299 => "OK",
        400..=499 => "Refused",
        _ => "Failed",
    }
}

/// What is answered
pub struct Answer {
    pub status: u16,
    pub kind: &'static str,
    pub headers: &'static [(&'static str, &'static str)],
    pub body: Vec<u8>,
}

/// Answer requests until the other side ends, or something is wrong with it.
pub fn serve<S: Read + Write>(
    stream: S,
    answer: &mut dyn FnMut(&Head, &mut dyn Read) -> Answer,
) -> io::Result<()> {
    let mut stream = BufReader::new(stream);
    while let Some(head) = Head::read(&mut stream)? {
        let left = head.body(false)?;
        if head.header("expect").eq_ignore_ascii_case("100-continue") {
            stream
                .get_mut()
                .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
            stream.get_mut().flush()?;
        }
        let mut body = Body {
            from: &mut stream,
            left,
        };
        let reply = answer(&head, &mut body);
        let rest = io::copy(&mut (&mut body).take(REST), &mut io::sink());
        let is_over = !matches!(body.read(&mut [0]), Ok(0)) || rest.is_err();
        let is_last = is_over || head.header("connection").eq_ignore_ascii_case("close");
        let mut text = format!("HTTP/1.1 {} {}\r\n", reply.status, reason(reply.status));
        // This one may not have a body at all.
        if reply.status != 204 {
            text += &format!(
                "Content-Type: {}\r\nContent-Length: {}\r\n",
                reply.kind,
                reply.body.len()
            );
        }
        for (name, value) in reply.headers {
            text += &format!("{name}: {value}\r\n");
        }
        text += if is_last {
            "Connection: close\r\n\r\n"
        } else {
            "\r\n"
        };
        let to = stream.get_mut();
        to.write_all(text.as_bytes())?;
        if reply.status != 204 {
            to.write_all(&reply.body)?;
        }
        to.flush()?;
        if is_last {
            break;
        }
    }
    Ok(())
}

/// Ask for one thing over a new connection. Returns the status, and as much of the answer as `most`.
pub fn request<S: Read + Write>(
    mut stream: S,
    line: &str,
    host: &str,
    kind: &str,
    (length, body): (u64, &mut dyn Read),
    most: usize,
) -> io::Result<(u16, Vec<u8>)> {
    if [line, host, kind]
        .iter()
        .any(|t| t.contains(char::is_control))
    {
        return Err(invalid("an odd request"));
    }
    let head = format!(
        "{line} HTTP/1.1\r\nHost: {host}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes())?;
    let sent = io::copy(&mut body.take(length), &mut stream);
    // It may have been refused before all was sent, and then the answer says why.
    let is_sent = matches!(sent, Ok(count) if count == length) && stream.flush().is_ok();
    let mut stream = BufReader::new(stream);
    let head = loop {
        let head = match Head::read(&mut stream) {
            Ok(Some(head)) => head,
            _ if !is_sent => {
                return Err(sent
                    .err()
                    .unwrap_or_else(|| invalid("it has become shorter")));
            }
            Ok(None) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Err(e) => return Err(e),
        };
        if head.first[1] != "100" {
            break head;
        }
    };
    let status = head.first[1]
        .parse()
        .map_err(|_| invalid("an odd status"))?;
    let left = match status {
        204 | 304 => Left::Length(0),
        _ => head.body(true)?,
    };
    let mut body = Body {
        from: &mut stream,
        left,
    };
    let answer = whole(&mut body, most)?;
    match is_sent || status >= 400 {
        true => Ok((status, answer)),
        false => Err(invalid("not all was sent")),
    }
}

/// A port that is listened to until this is dropped
pub struct Listening {
    is_over: Arc<AtomicBool>,
    pub port: u16,
}

impl Listening {
    /// Each connection has a thread, but only `most` at once. Others are closed again.
    pub fn new(
        listener: TcpListener,
        most: usize,
        serve: impl Fn(TcpStream, SocketAddr) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let port = listener.local_addr()?.port();
        let is_over = Arc::new(AtomicBool::new(false));
        let ends = is_over.clone();
        let serve = Arc::new(serve);
        let count = Arc::new(AtomicUsize::new(0));
        thread::spawn(move || {
            for stream in listener.incoming() {
                if ends.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else {
                    // Such as too many open files, which passes
                    thread::sleep(Duration::from_millis(200));
                    continue;
                };
                let Ok(from) = stream.peer_addr() else {
                    continue;
                };
                let is_set = stream.set_read_timeout(Some(PATIENCE)).is_ok()
                    && stream.set_write_timeout(Some(PATIENCE)).is_ok();
                if !is_set || count.load(Ordering::SeqCst) >= most {
                    continue;
                }
                count.fetch_add(1, Ordering::SeqCst);
                let (serve, one) = (serve.clone(), One(count.clone()));
                thread::spawn(move || {
                    let _one = one;
                    serve(stream, from);
                });
            }
        });
        Ok(Self { is_over, port })
    }
}

/// One connection that counts
struct One(Arc<AtomicUsize>);

impl Drop for One {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::SeqCst);
        // It only notices once somebody comes.
        let own = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let _ = TcpStream::connect_timeout(&own, Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Both {
        from: io::Cursor<Vec<u8>>,
        to: Vec<u8>,
    }

    impl Read for Both {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            self.from.read(into)
        }
    }

    impl Write for Both {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.to.write(data)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn both(text: &str) -> Both {
        Both {
            from: io::Cursor::new(text.as_bytes().to_vec()),
            to: Vec::new(),
        }
    }

    /// Bodies that were heard, and how it ended
    fn heard(text: &str) -> (Vec<String>, bool) {
        let mut all = Vec::new();
        let end = serve(both(text), &mut |head, body| {
            let body =
                whole(body, 20).map_or_else(|e| e.to_string(), |b| String::from_utf8(b).unwrap());
            all.push(format!("{} {} {body}", head.method(), head.path()));
            Answer {
                status: 200,
                kind: "text/plain",
                headers: &[],
                body: Vec::new(),
            }
        });
        (all, end.is_ok())
    }

    #[test]
    fn requests() {
        let two = "POST /a?b=1 HTTP/1.1\r\nContent-Length: 3\r\n\r\nabcGET /c HTTP/1.1\r\n\r\n";
        assert_eq!(
            heard(two),
            (vec!["POST /a abc".into(), "GET /c ".into()], true)
        );
        let chunked = "POST /a HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\nA;x\r\n0123456789\r\n0\r\n\r\nGET /b HTTP/1.1\r\n\r\n";
        assert_eq!(heard(chunked).0, ["POST /a abc0123456789", "GET /b "]);
        let long = format!(
            "POST /a HTTP/1.1\r\nContent-Length: 21\r\n\r\n{}",
            "a".repeat(21)
        );
        assert_eq!(heard(&long).0, ["POST /a too long"]);
        for wrong in [
            "GET /a HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab",
            "GET /a HTTP/1.1\r\nContent-Length: +1\r\n\r\na",
            "GET /a HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\na",
            "GET /a HTTP/1.1\r\nContent-Length : 1\r\n\r\na",
            "GET /a HTTP/1.1\r\nA: b",
        ] {
            assert_eq!(heard(wrong), (vec![], false), "{wrong}");
        }
        let endless = format!("GET /a HTTP/1.1\r\nA: {}\r\n\r\n", "b".repeat(20000));
        assert_eq!(heard(&endless), (vec![], false));
        // One that ends too early isn't taken for a whole one.
        let half = heard("POST /a HTTP/1.1\r\nContent-Length: 9\r\n\r\nabc");
        assert!(!half.0[0].ends_with("abc"), "{half:?}");
    }

    #[test]
    fn values() {
        let head = Head {
            first: ["GET".into(), "/a?b=1%202&c=%zz&d=".into(), String::new()],
            headers: Vec::new(),
        };
        assert_eq!(head.value("b").as_deref(), Some("1 2"));
        assert_eq!(
            (head.value("c"), head.value("d")),
            (None, Some(String::new()))
        );
    }

    #[test]
    fn over_a_network() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let listening = Listening::new(listener, 2, |stream, _| {
            let _ = serve(stream, &mut |head, body| Answer {
                status: if head.path() == "/a" { 200 } else { 204 },
                kind: "text/plain",
                headers: &[("X-Test", "1")],
                body: whole(body, 100).unwrap(),
            });
        });
        let listening = listening.unwrap();
        let ask = |line: &str| {
            let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, listening.port))?;
            request(
                stream,
                line,
                "localhost",
                "text/plain",
                (5, &mut &b"hello"[..]),
                100,
            )
        };
        assert_eq!(ask("POST /a").unwrap(), (200, b"hello".to_vec()));
        assert_eq!(ask("POST /b").unwrap(), (204, Vec::new()));
        assert!(ask("POST /b\r\nX: 1").is_err());
    }
}
