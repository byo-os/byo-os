//! Getting something from a server, with `curl`, which is on every computer that we run on.
//!
//! What to do is written to its stdin, as others can see the arguments of programs, and there can be something private
//! in an address. Everything has to be encrypted, except for what is on this computer.
//!
//! ```ignore
//! let request = Request {
//!     since: "Mon, 28 Dec 2026 10:00:00 GMT".into(),
//!     ..Request::new("https://example.org/list.json", AGENT)
//! };
//! match Curl.get(&request) {
//!     Ok(reply) if reply.status == 200 => …
//! ```
//!
//! This waits for the answer, so it is for a thread of its own. What takes a [`Fetch`] can be tested without a network.

use std::fmt;
use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::fmt::rfc2822::DateTimeParser;

use crate::uri;

/// How much there can be of headers
const HEADERS: u64 = 256 << 10;

/// Which servers may be asked, also if one sends us on
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hosts {
    /// Only the one in the address, as people have only agreed to that
    Same,
    /// Only those with this name, or whose names end with it: `met.no` is also `api.met.no`.
    Within(&'static str),
    /// All of them, for what isn't known before, such as a website that someone has opened
    Any,
}

#[derive(Clone)]
pub struct Request {
    pub url: String,
    /// What we are, for those who run the server. It says nothing about the person or the computer.
    pub agent: &'static str,
    pub hosts: Hosts,
    /// How many times it can send us on. With 0, one gets the answer that says so.
    pub moves: usize,
    /// What `Last-Modified` and `ETag` were the last time, exactly as they were. If nothing has changed since then, the
    /// status is 304.
    pub since: String,
    pub etag: String,
    /// More of them, such as `Accept: text/html`. No server but the first one gets them with [`Hosts::Any`].
    pub headers: Vec<String>,
    /// How many bytes there can be, also once they are unpacked
    pub largest: u64,
    /// How long to wait for the server, and for everything
    pub connect: Duration,
    pub time: Duration,
    /// Ends it from another thread
    pub stop: Stop,
}

/// There can be a key in an address, so only the server is shown.
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host = Server::of(&self.url).map(|s| s.host);
        f.debug_struct("Request")
            .field("host", &host)
            .finish_non_exhaustive()
    }
}

impl Request {
    pub fn new(url: impl Into<String>, agent: &'static str) -> Self {
        Self {
            url: url.into(),
            agent,
            hosts: Hosts::Same,
            moves: 0,
            since: String::new(),
            etag: String::new(),
            headers: Vec::new(),
            largest: 8_000_000,
            connect: Duration::from_secs(10),
            time: Duration::from_secs(30),
            stop: Stop::default(),
        }
    }

    /// What curl should do, in the format of its settings, without where to put the answer
    pub fn settings(&self) -> Vec<String> {
        let is_secure = Server::of(&self.url).is_none_or(|s| s.is_secure);
        let mut lines = vec![
            "silent".to_owned(),
            "globoff".to_owned(),
            format!("connect-timeout = {}", self.connect.as_secs()),
            format!("max-time = {}", self.time.as_secs()),
            format!("max-filesize = {}", self.largest),
            format!("proto = \"={}\"", if is_secure { "https" } else { "http" }),
            format!("user-agent = {}", quoted(self.agent)),
            format!("url = {}", quoted(&self.url)),
        ];
        // A proxy would look for it on its own computer.
        if Server::of(&self.url).is_some_and(|s| s.is_here()) {
            lines.push("noproxy = \"*\"".to_owned());
        }
        let known = [
            ("If-None-Match", &self.etag),
            ("If-Modified-Since", &self.since),
        ];
        let known = known.into_iter().filter(|(_, value)| !value.is_empty());
        let known = known.map(|(name, value)| format!("{name}: {value}"));
        let headers = known.chain(self.headers.iter().cloned());
        lines.extend(headers.map(|h| format!("header = {}", quoted(&h))));
        lines
    }
}

/// Text in quotes in a file with settings for curl. Nothing in it gets another line.
pub fn quoted(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Why there is no answer. A status that isn't good is one, too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// Nobody could be reached.
    Offline,
    /// It took too long.
    Slow,
    TooLarge,
    /// The address isn't encrypted, or isn't one that may be asked.
    NotAllowed,
    Stopped,
    /// Only a part has come, or something that makes no sense.
    Broken,
}

impl Trouble {
    /// See “Exit codes” in the manual of curl.
    fn of(code: Option<i32>) -> Self {
        match code {
            Some(5..=7) => Self::Offline,
            Some(28) => Self::Slow,
            Some(63) => Self::TooLarge,
            _ => Self::Broken,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reply {
    pub status: u16,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Where it was in the end
    pub url: String,
}

impl Reply {
    /// Mostly for tests. Names of headers are in lower case.
    pub fn of(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Self {
        let one = |(name, value): &(&str, &str)| ((*name).to_owned(), (*value).to_owned());
        Self {
            status,
            headers: headers.iter().map(one).collect(),
            body: body.to_vec(),
            url: String::new(),
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }

    /// A header with a time, such as `last-modified`
    pub fn time(&self, name: &str) -> Option<Timestamp> {
        let parser = DateTimeParser::new();
        parser.parse_timestamp(self.header(name)?).ok()
    }

    /// How many seconds the server wants us to wait: a number, or until a time
    pub fn wait(&self, now: Timestamp) -> Option<i64> {
        let seconds = self.header("retry-after")?.parse::<i64>().ok();
        let until = || Some(self.time("retry-after")?.as_second() - now.as_second());
        seconds.or_else(until).map(|s| s.max(0))
    }

    /// Whether it says that this is at another address
    pub fn is_elsewhere(&self) -> bool {
        matches!(self.status, 301 | 302 | 303 | 307 | 308)
    }

    /// The headers and what comes after them. There can be answers with 100 before it, which say nothing.
    fn read(mut data: &[u8]) -> Option<Self> {
        loop {
            if !data.starts_with(b"HTTP/") {
                return None;
            }
            let end = data.windows(4).position(|w| w == b"\r\n\r\n")?;
            let head = String::from_utf8_lossy(&data[..end]).into_owned();
            data = &data[end + 4..];
            let mut lines = head.lines();
            let status: u16 = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
            if (100..200).contains(&status) {
                continue;
            }
            let headers = lines.filter_map(|line| {
                let (name, value) = line.split_once(':')?;
                Some((name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            });
            return Some(Self {
                status,
                headers: headers.collect(),
                body: data.to_vec(),
                url: String::new(),
            });
        }
    }
}

/// Who asks servers. Tests have another one, which asks nobody.
pub trait Fetch {
    /// Waits for the answer.
    fn get(&self, request: &Request) -> Result<Reply, Trouble>;
}

pub struct Curl;

impl Fetch for Curl {
    fn get(&self, request: &Request) -> Result<Reply, Trouble> {
        follow(request, ask)
    }
}

/// Ask, also where the server says that it has moved to, as far as that may be asked.
fn follow(
    request: &Request,
    ask: impl Fn(&Request) -> Result<Reply, Trouble>,
) -> Result<Reply, Trouble> {
    let mut request = request.clone();
    let mut moves = 0;
    if !is_allowed(&request, None) {
        return Err(Trouble::NotAllowed);
    }
    loop {
        let reply = ask(&request)?;
        let reply = Reply {
            url: request.url.clone(),
            ..reply
        };
        if !reply.is_elsewhere() || moves >= request.moves {
            return Ok(reply);
        }
        let next = reply.header("location");
        let Some(next) = next.and_then(|to| join(&request.url, to)) else {
            return Ok(reply);
        };
        if !is_allowed(&request, Some(&next)) {
            let first = Server::of(&request.url).map(|s| s.host).unwrap_or_default();
            tracing::warn!("{first} sends us to another server, which may not be asked");
            return Ok(reply);
        }
        if request.hosts == Hosts::Any && Server::of(&next) != Server::of(&request.url) {
            request.headers.clear();
        }
        request.url = next;
        moves += 1;
    }
}

/// Whether the address of a request may be asked, or `next`, which comes after it
fn is_allowed(request: &Request, next: Option<&str>) -> bool {
    let now = Server::of(&request.url);
    let new = next.map_or_else(|| now.clone(), Server::of);
    let (Some(now), Some(new)) = (now, new) else {
        return false;
    };
    // Nobody else may send us to this computer, nor to names that only look right.
    let is_safe = new.is_secure || new.is_here() && now.is_here();
    let is_plain = next.is_none() || !new.has_person;
    let is_known = match request.hosts {
        Hosts::Any => true,
        Hosts::Same => (&now.host, now.port) == (&new.host, new.port),
        Hosts::Within(family) => {
            let before = new.host.strip_suffix(family);
            new.is_secure
                && new.port.is_none()
                && !new.has_person
                && before.is_some_and(|b| b.is_empty() || b.ends_with('.'))
        }
    };
    is_safe && is_plain && is_known
}

/// Ask once.
fn ask(request: &Request) -> Result<Reply, Trouble> {
    let mut lines = request.settings();
    // With gzip, and only the headers of the server itself
    lines.extend(["compressed", "include", "suppress-connect-headers"].map(str::to_owned));
    let settings = lines.join("\n") + "\n";
    let mut child = Command::new("curl")
        // First, so that nobody's settings count
        .args(["-q", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            tracing::warn!("curl: {e}");
            Trouble::Offline
        })?;
    let (input, output) = (child.stdin.take(), child.stdout.take());
    if !request.stop.hold(child) {
        return Err(Trouble::Stopped);
    }
    let is_written = input.is_some_and(|mut i| i.write_all(settings.as_bytes()).is_ok());
    let mut data = Vec::new();
    let most = request.largest.saturating_add(HEADERS);
    // If there is more, it can't write that any more, and ends.
    let read = output.map(|o| o.take(most + 1).read_to_end(&mut data));
    let status = request.stop.end();
    if request.stop.is_stopped() {
        return Err(Trouble::Stopped);
    }
    if data.len() as u64 > most {
        return Err(Trouble::TooLarge);
    }
    if !status.is_some_and(|s| s.success()) {
        return Err(Trouble::of(status.and_then(|s| s.code())));
    }
    // A part of an answer is none.
    let is_whole = is_written && matches!(read, Some(Ok(_)));
    let reply = is_whole.then(|| Reply::read(&data)).flatten();
    let reply = reply.ok_or(Trouble::Broken)?;
    match reply.body.len() as u64 > request.largest {
        true => Err(Trouble::TooLarge),
        false => Ok(reply),
    }
}

/// So that something that goes on can be stopped, from another thread. It is for one program at a time.
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<(bool, Option<Child>)>>);

impl Stop {
    fn with<T>(&self, f: impl FnOnce(&mut (bool, Option<Child>)) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn stop(&self) {
        self.with(|(is_stopped, child)| {
            *is_stopped = true;
            if let Some(child) = child {
                let _ = child.kill();
            }
        });
    }

    pub fn is_stopped(&self) -> bool {
        self.with(|(is_stopped, _)| *is_stopped)
    }

    /// This program is ended with the rest. Returns whether it can go on.
    pub fn hold(&self, mut new: Child) -> bool {
        self.with(|(is_stopped, child)| {
            if *is_stopped {
                let _ = new.kill();
                let _ = new.wait();
                return false;
            }
            *child = Some(new);
            true
        })
    }

    /// End only the program that it has now.
    pub fn kill(&self) {
        self.with(|(_, child)| child.as_mut().map(Child::kill));
    }

    /// Wait until the program has ended.
    pub fn end(&self) -> Option<ExitStatus> {
        let mut child = self.with(|(_, child)| child.take())?;
        child.wait().ok()
    }
}

/// So that a server isn't asked too often
pub struct Pace {
    between: Duration,
    last: Option<Instant>,
}

impl Pace {
    pub fn new(between: Duration) -> Self {
        Self {
            between,
            last: None,
        }
    }

    fn rest(&self, now: Instant) -> Option<Duration> {
        let since = now.saturating_duration_since(self.last?);
        self.between.checked_sub(since)
    }

    /// Sleep until it can be asked again.
    pub fn wait(&self) {
        if let Some(rest) = self.rest(Instant::now()) {
            std::thread::sleep(rest);
        }
    }

    /// It has just answered.
    pub fn note(&mut self) {
        self.last = Some(Instant::now());
    }
}

/// Who an address leads to
#[derive(Debug, Clone, PartialEq, Eq)]
struct Server {
    is_secure: bool,
    /// In lower case
    host: String,
    /// Unless it is the usual one
    port: Option<u16>,
    /// There is a name before it, with an `@`.
    has_person: bool,
}

impl Server {
    fn of(url: &str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        let is_secure = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return None,
        };
        let all = rest.split(['/', '?', '#']).next()?;
        let (person, all) = match all.rsplit_once('@') {
            Some((person, all)) => (Some(person), all),
            None => (None, all),
        };
        // Some programs take this for a slash.
        if person.is_some_and(|p| p.contains('\\')) {
            return None;
        }
        // Numbers of IPv6 have colons, too.
        let end = all.find(']').map_or(0, |at| at + 1);
        let colon = all[end..].find(':').map(|at| end + at);
        let (host, port) = all.split_at(colon.unwrap_or(all.len()));
        let port = match port.strip_prefix(':') {
            None | Some("") => None,
            Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => Some(port.parse().ok()?),
            Some(_) => return None,
        };
        // A name could look like another one with anything else in it.
        let is_plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
        let inside = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
        let is_fine = match inside {
            Some(number) => number.parse::<std::net::Ipv6Addr>().is_ok(),
            None => !host.is_empty() && host.bytes().all(is_plain),
        };
        let usual = if is_secure { 443 } else { 80 };
        is_fine.then(|| Self {
            is_secure,
            host: host.to_ascii_lowercase(),
            port: port.filter(|p| *p != usual),
            has_person: person.is_some(),
        })
    }

    fn is_here(&self) -> bool {
        let is_name = matches!(self.host.as_str(), "localhost" | "127.0.0.1" | "[::1]");
        is_name || self.host.ends_with(".localhost")
    }
}

/// The computer that an address is on, if it is encrypted. For an address with a port or a name in it, there is none, as
/// people wouldn't see that when they agree to it.
pub fn host(url: &str) -> Option<String> {
    let server = Server::of(url)?;
    let is_plain = server.is_secure && server.port.is_none() && !server.has_person;
    is_plain.then_some(server.host)
}

/// Whether it is encrypted, or on this computer
pub fn is_safe(url: &str) -> bool {
    Server::of(url).is_some_and(|s| s.is_secure || s.is_here())
}

/// Where a server sends us to, which can be only a part of an address
fn join(url: &str, to: &str) -> Option<String> {
    let to = uri::ascii(to.trim());
    let to = to.split('#').next().filter(|to| !to.is_empty())?;
    let start = to.split(['/', '?']).next().unwrap_or_default();
    if start.ends_with(':') {
        return Some(to.to_owned());
    }
    let (scheme, rest) = url.split_once("://")?;
    if to.starts_with("//") {
        return Some(format!("{scheme}:{to}"));
    }
    let rest = rest.split('#').next()?;
    let whole = rest.split('?').next()?;
    let server = whole.split('/').next()?;
    let before = match to.chars().next()? {
        '/' => server.to_owned(),
        '?' => whole.to_owned(),
        _ => match whole.rsplit_once('/') {
            Some((folder, _)) => format!("{folder}/"),
            None => format!("{server}/"),
        },
    };
    Some(format!("{scheme}://{before}{to}"))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const AGENT: &str = "byo-test/1";

    #[test]
    fn answers() {
        let data = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/2 200\r\nExpires: Mon, 28 Dec 2026 10:00:00 GMT\r\n\
            last-modified: x: y\r\n\r\nHTTP/1.1 {\"a\":\r\n\r\n1}";
        let reply = Reply::read(data).unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(
            reply.header("expires"),
            Some("Mon, 28 Dec 2026 10:00:00 GMT")
        );
        assert_eq!(reply.header("last-modified"), Some("x: y"));
        // What is in it isn't another answer, whatever it looks like.
        assert_eq!(reply.body, b"HTTP/1.1 {\"a\":\r\n\r\n1}");
        let empty = Reply::read(b"HTTP/2 304 \r\nx: 1\r\n\r\n").unwrap();
        assert_eq!((empty.status, empty.body.len()), (304, 0));
        assert_eq!(Reply::read(b""), None);
        assert_eq!(Reply::read(b"HTTP/2 200\r\n"), None);
        assert_eq!(Reply::read(b"HTTP/1.1 100\r\n\r\n"), None);
    }

    #[test]
    fn waiting() {
        let now: Timestamp = "2026-12-27T10:00:00Z".parse().unwrap();
        let wait = |text| Reply::of(429, &[("retry-after", text)], b"").wait(now);
        assert_eq!(wait("120"), Some(120));
        assert_eq!(wait("-5"), Some(0));
        assert_eq!(wait("Sun, 27 Dec 2026 10:05:00 GMT"), Some(300));
        assert_eq!(wait("Sun, 27 Dec 2026 09:05:00 GMT"), Some(0));
        assert_eq!(wait("soon"), None);
        assert_eq!(Reply::default().wait(now), None);

        let mut pace = Pace::new(Duration::from_secs(5));
        let now = Instant::now();
        assert_eq!(pace.rest(now), None);
        pace.last = Some(now);
        let later = |seconds| now + Duration::from_secs(seconds);
        assert_eq!(pace.rest(later(2)), Some(Duration::from_secs(3)));
        assert_eq!(pace.rest(later(6)), None);
    }

    #[test]
    fn what_curl_is_told() {
        let request = Request {
            since: "Mon, 28 Dec\r\nX: 1".into(),
            ..Request::new("https://a.org/?x=\"\n", AGENT)
        };
        let said = request.settings().join("\n");
        assert!(said.contains("url = \"https://a.org/?x=\\\"\"\n"), "{said}");
        assert!(said.contains("proto = \"=https\"\n") && said.contains("max-time = 30\n"));
        assert!(said.contains("max-filesize = 8000000\n"));
        assert!(said.contains("user-agent = \"byo-test/1\"\n"));
        // Nothing gets another line by itself.
        assert!(said.ends_with("header = \"If-Modified-Since: Mon, 28 DecX: 1\""));
        let said = Request::new("http://localhost:8080/", AGENT).settings();
        assert!(said.contains(&"proto = \"=http\"".to_owned()));
        assert!(!said.iter().any(|l| l.starts_with("header")));
        let request = Request {
            etag: "\"a\\b\"".into(),
            headers: vec!["A: b".into()],
            ..Request::new("https://a.org", AGENT)
        };
        let said = request.settings().join("\n");
        let end = "header = \"If-None-Match: \\\"a\\\\b\\\"\"\nheader = \"A: b\"";
        assert!(said.ends_with(end), "{said}");
    }

    #[test]
    fn keys_stay_secret() {
        let request = Request::new("https://a.org/?key=secret", AGENT);
        let shown = format!("{request:?}");
        assert!(
            shown.contains("a.org") && !shown.contains("secret"),
            "{shown}"
        );
    }

    /// The status, and which addresses were asked, if the first one sends us to `to`
    fn moved(to: &str, hosts: Hosts) -> (Result<u16, Trouble>, Vec<String>) {
        const FIRST: &str = "https://api.met.no/a?lat=1";
        let asked = RefCell::new(Vec::new());
        let request = Request {
            hosts,
            moves: 3,
            ..Request::new(FIRST, AGENT)
        };
        let reply = follow(&request, |request| {
            asked.borrow_mut().push(request.url.clone());
            Ok(match request.url == FIRST {
                true => Reply::of(302, &[("location", to)], b""),
                false => Reply::of(200, &[], b"{}"),
            })
        });
        (reply.map(|r| r.status), asked.into_inner())
    }

    #[test]
    fn moving() {
        let family = Hosts::Within("met.no");
        let (status, asked) = moved("https://b.met.no/b", family);
        assert_eq!((status, asked.len()), (Ok(200), 2));
        assert_eq!(
            moved("/b?lat=1", Hosts::Same).1[1],
            "https://api.met.no/b?lat=1"
        );
        // Nobody has agreed to these.
        for other in [
            "https://evil.org/",
            "https://notmet.no/",
            "https://b.met.no:444/",
            "http://api.met.no/",
            "http://localhost/",
            "https://api.met.no@evil.org/",
            "https://evil.org\\@api.met.no/",
            "https://ana@api.met.no/",
            "//evil.org/x",
            "file:///etc/passwd",
            "",
        ] {
            let (status, asked) = moved(other, family);
            assert_eq!((status, asked.len()), (Ok(302), 1), "{other}");
        }
        assert_eq!(moved("https://b.met.no/", Hosts::Same).0, Ok(302));
        assert_eq!(moved("https://b.org/", Hosts::Any).0, Ok(200));
        assert_eq!(moved("http://b.org/", Hosts::Any).0, Ok(302));
        assert_eq!(moved("http://localhost/", Hosts::Any).0, Ok(302));
        // It never ends.
        let (status, asked) = moved("https://api.met.no/a?lat=1", family);
        assert_eq!((status, asked.len()), (Ok(302), 4));
        // Not even the first one is asked if it may not be.
        let (status, asked) = moved("/", Hosts::Within("other.org"));
        assert_eq!((status, asked.len()), (Err(Trouble::NotAllowed), 0));
        let get = |url: &str| follow(&Request::new(url, AGENT), |_| Ok(Reply::default()));
        assert_eq!(get("http://a.org/"), Err(Trouble::NotAllowed));
        assert_eq!(
            get("http://localhost:8080/x").unwrap().url,
            "http://localhost:8080/x"
        );
    }

    #[test]
    fn headers_are_only_for_one() {
        let request = Request {
            hosts: Hosts::Any,
            moves: 1,
            headers: vec!["A: b".into()],
            ..Request::new("https://a.org/", AGENT)
        };
        let count = |to: &str| {
            let last = RefCell::new(0);
            let reply = follow(&request, |request| {
                *last.borrow_mut() = request.headers.len();
                Ok(Reply::of(302, &[("location", to)], b""))
            });
            assert!(reply.is_ok());
            last.into_inner()
        };
        assert_eq!((count("/x"), count("https://b.org/x")), (1, 0));
    }

    #[test]
    fn servers() {
        assert_eq!(host("https://A.org/x").as_deref(), Some("a.org"));
        assert_eq!(host("https://a.org:443?x").as_deref(), Some("a.org"));
        for wrong in [
            "http://a.org",
            "https://a.org:8443/",
            "https://ana@a.org/",
            "https:///x",
            "https://ä.org/",
            "https://a.org:x/",
            "a.org",
            "",
        ] {
            assert_eq!(host(wrong), None, "{wrong}");
        }
        for fine in [
            "https://a.org:8443/{z}",
            "http://localhost:8080/",
            "http://127.0.0.1",
            "http://[::1]:80/",
            "https://[2001:db8::1]:8443/",
        ] {
            assert!(is_safe(fine), "{fine}");
        }
        for wrong in [
            "http://a.org/",
            "http://localhost.a.org/",
            "http://localhost@a.org/",
            "https://[a.org]/",
            "file:///etc/passwd",
        ] {
            assert!(!is_safe(wrong), "{wrong}");
        }
    }

    #[test]
    fn parts_of_addresses() {
        let to = |to| join("https://a.org/x/y?z=/", to).unwrap_or_default();
        assert_eq!(
            to("https://b.org/?u=https://c.org"),
            "https://b.org/?u=https://c.org"
        );
        assert_eq!(to("//b.org/x"), "https://b.org/x");
        assert_eq!(to("/b c"), "https://a.org/b%20c");
        assert_eq!(to("?n=1#top"), "https://a.org/x/y?n=1");
        assert_eq!(to("b?u=c://d"), "https://a.org/x/b?u=c://d");
        assert_eq!(to("#top"), "");
        assert_eq!(
            join("https://a.org", "b").as_deref(),
            Some("https://a.org/b")
        );
    }

    #[test]
    fn why_not() {
        assert_eq!(Trouble::of(Some(6)), Trouble::Offline);
        assert_eq!(Trouble::of(Some(28)), Trouble::Slow);
        assert_eq!(Trouble::of(Some(63)), Trouble::TooLarge);
        assert_eq!(Trouble::of(Some(18)), Trouble::Broken);
        assert_eq!(Trouble::of(None), Trouble::Broken);
    }

    #[test]
    fn stopping() {
        let stop = Stop::default();
        assert!(!stop.is_stopped() && stop.end().is_none());
        stop.clone().stop();
        assert!(stop.is_stopped());
    }
}
