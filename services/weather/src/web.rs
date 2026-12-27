//! Asking servers. This is the only place that does.
//!
//! Like Maps, it uses `curl`, which is on every computer that we run on. It gets the address over its stdin, so that
//! others can't see it in the list of processes.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// Both services want programs to say what they are. There is nothing about the person or the computer in it.
const AGENT: &str = concat!(
    "byo-weather/",
    env!("CARGO_PKG_VERSION"),
    " github.com/byo-os/byo-os"
);

/// Nominatim allows one request per second.
const BETWEEN: Duration = Duration::from_millis(1100);
const LARGEST: &str = "8000000";
/// How many times a server can send us to another address
const MOVES: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub enum About {
    /// With the name of what is kept
    Forecast(String),
    /// With the number of the request
    Search(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub about: About,
    pub url: String,
    /// What `Last-Modified` was the last time, exactly as it was
    pub since: String,
    /// It may only send us to its own host, or to those that end like this. People have only agreed to these.
    pub family: &'static str,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reply {
    pub status: u16,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }

    /// All answers with their headers, one after the other. Only the last one counts.
    fn read(mut data: &[u8]) -> Option<Self> {
        let mut reply = None;
        while data.starts_with(b"HTTP/") {
            let end = data.windows(4).position(|w| w == b"\r\n\r\n")?;
            let head = String::from_utf8_lossy(&data[..end]).into_owned();
            data = &data[end + 4..];
            let mut lines = head.lines();
            let status = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
            let headers = lines.filter_map(|line| {
                let (name, value) = line.split_once(':')?;
                Some((name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            });
            reply = Some(Self {
                status,
                headers: headers.collect(),
                body: Vec::new(),
            });
        }
        let body = data.to_vec();
        reply.map(|reply| Self { body, ..reply })
    }

    /// For tests
    #[cfg(test)]
    pub fn of(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Self {
        let headers = headers.iter();
        Self {
            status,
            headers: headers
                .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                .collect(),
            body: body.to_vec(),
        }
    }
}

/// `None` if nobody could be reached
pub type Answer = (About, Option<Reply>);

/// Who asks. Tests have another one, which asks nobody.
pub trait Web {
    fn ask(&mut self, question: Question);
}

/// Two threads, so that nobody who looks for a place has to wait for a forecast
pub struct Curl {
    forecasts: Sender<Question>,
    searches: Sender<Question>,
}

impl Curl {
    pub fn new(tell: impl Fn(Answer) + Clone + Send + 'static) -> Self {
        let start = || {
            let (sender, questions) = channel();
            let tell = tell.clone();
            std::thread::spawn(move || run(&questions, tell));
            sender
        };
        Self {
            forecasts: start(),
            searches: start(),
        }
    }
}

impl Web for Curl {
    fn ask(&mut self, question: Question) {
        let to = match question.about {
            About::Forecast(_) => &self.forecasts,
            About::Search(_) => &self.searches,
        };
        if to.send(question).is_err() {
            tracing::error!("nobody asks servers any more");
        }
    }
}

fn run(questions: &Receiver<Question>, tell: impl Fn(Answer)) {
    let mut last: Option<Instant> = None;
    while let Ok(question) = questions.recv() {
        if let Some(rest) = last.and_then(|l| BETWEEN.checked_sub(l.elapsed())) {
            std::thread::sleep(rest);
        }
        let reply = follow(&question, get);
        last = Some(Instant::now());
        tell((question.about, reply));
    }
}

/// The computer that an address is on, if it is encrypted
pub fn host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?.to_ascii_lowercase();
    // A name could look like another one with these in it.
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    (!host.is_empty() && host.chars().all(is_plain)).then_some(host)
}

fn is_allowed(url: &str, first: &str, family: &str) -> bool {
    let Some(host) = host(url) else {
        return false;
    };
    let is_family = host.strip_suffix(family).is_some_and(|h| h.ends_with('.'));
    host == first || (!family.is_empty() && (is_family || host == family))
}

/// Ask, also where the server says that it has moved to.
fn follow(question: &Question, get: impl Fn(&str, &str) -> Option<Reply>) -> Option<Reply> {
    let first = host(&question.url)?;
    let mut url = question.url.clone();
    for _ in 0..=MOVES {
        let reply = get(&url, &question.since)?;
        let to = match reply.status {
            301 | 302 | 303 | 307 | 308 => reply.header("location"),
            _ => return Some(reply),
        };
        let to = to.unwrap_or_default();
        let next = match to.starts_with('/') && !to.starts_with("//") {
            true => format!("https://{}{to}", host(&url)?),
            false => to.to_owned(),
        };
        if !is_allowed(&next, &first, question.family) {
            tracing::warn!("{first} sends us to another server, which nobody has agreed to");
            return Some(reply);
        }
        url = next;
    }
    None
}

fn quoted(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// What curl should do, in the format of its settings
fn config(url: &str, since: &str) -> String {
    let mut lines = vec![
        "silent".to_owned(),
        "globoff".to_owned(),
        // With gzip, and only the headers of the server itself
        "compressed".to_owned(),
        "include".to_owned(),
        "suppress-connect-headers".to_owned(),
        "connect-timeout = 10".to_owned(),
        "max-time = 30".to_owned(),
        format!("max-filesize = {LARGEST}"),
        "proto = \"=https\"".to_owned(),
        format!("user-agent = {}", quoted(AGENT)),
        format!("url = {}", quoted(url)),
    ];
    if !since.is_empty() {
        let header = format!("If-Modified-Since: {since}");
        lines.push(format!("header = {}", quoted(&header)));
    }
    lines.join("\n") + "\n"
}

fn get(url: &str, since: &str) -> Option<Reply> {
    let mut child = Command::new("curl")
        // First, so that nobody's settings count
        .args(["-q", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .inspect_err(|e| tracing::warn!("curl: {e}"))
        .ok()?;
    let mut input = child.stdin.take()?;
    let written = input.write_all(config(url, since).as_bytes());
    drop(input);
    let output = child.wait_with_output().ok()?;
    // A part of an answer is none.
    (written.is_ok() && output.status.success())
        .then(|| Reply::read(&output.stdout))
        .flatten()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn answers() {
        let data = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/2 200\r\nExpires: Mon, 28 Dec 2026 10:00:00 GMT\r\n\
            last-modified: x: y\r\n\r\n{\"a\":\r\n\r\n1}";
        let reply = Reply::read(data).unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(
            reply.header("expires"),
            Some("Mon, 28 Dec 2026 10:00:00 GMT")
        );
        assert_eq!(reply.header("last-modified"), Some("x: y"));
        assert_eq!(reply.body, b"{\"a\":\r\n\r\n1}");
        let empty = Reply::read(b"HTTP/2 304 \r\nx: 1\r\n\r\n").unwrap();
        assert_eq!((empty.status, empty.body.len()), (304, 0));
        assert_eq!(Reply::read(b""), None);
        assert_eq!(Reply::read(b"HTTP/2 200\r\n"), None);
    }

    #[test]
    fn what_is_said() {
        assert!(AGENT.starts_with("byo-weather/") && AGENT.ends_with(" github.com/byo-os/byo-os"));
        let said = config("https://a.org/?x=\"\n", "Mon, 28 Dec\r\nX: 1");
        assert!(said.contains("url = \"https://a.org/?x=\\\"\""), "{said}");
        assert!(said.contains("compressed\n") && said.contains("proto = \"=https\""));
        // Nothing gets another line by itself.
        assert!(said.ends_with("header = \"If-Modified-Since: Mon, 28 DecX: 1\"\n"));
        assert!(!config("https://a.org", "").contains("If-Modified"));
    }

    #[test]
    fn moving() {
        let asked = RefCell::new(Vec::new());
        let ask = |to: &str, family| {
            asked.borrow_mut().clear();
            let question = Question {
                about: About::Search(0),
                url: "https://api.met.no/a?lat=1".into(),
                since: String::new(),
                family,
            };
            let get = |url: &str, _: &str| {
                asked.borrow_mut().push(url.to_owned());
                let is_new = url != "https://api.met.no/a?lat=1";
                Some(match is_new {
                    true => Reply::of(200, &[], b"{}"),
                    false => Reply::of(302, &[("location", to)], b""),
                })
            };
            let status = follow(&question, get).map(|r| r.status);
            (status, asked.borrow().len())
        };
        assert_eq!(ask("https://b.met.no/b", "met.no"), (Some(200), 2));
        assert_eq!(ask("/b?lat=1", ""), (Some(200), 2));
        // Nobody has agreed to these.
        for other in [
            "https://evil.org/",
            "https://notmet.no/",
            "http://api.met.no/",
            "https://api.met.no@evil.org/",
            "//evil.org/x",
            "",
        ] {
            assert_eq!(ask(other, "met.no"), (Some(302), 1), "{other}");
        }
        assert_eq!(ask("https://b.met.no/", ""), (Some(302), 1));
        // It never ends.
        assert_eq!(ask("https://api.met.no/a?lat=1", "met.no"), (None, 4));
    }
}
