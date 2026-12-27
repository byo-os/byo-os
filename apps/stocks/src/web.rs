//! Asking servers. This is the only place that does.
//!
//! Like Maps and the weather, it uses `curl`, which is on every computer that we run on. It gets the address over its
//! stdin, so that others can't see it in the list of processes. There can be a key in it.

use std::io::Write;
use std::process::{Command, Stdio};

use crate::item::Kind;
use crate::sources::{self, Data, Found, Source, Trouble};

/// What we are. There is nothing about the person or the computer in it.
const AGENT: &str = concat!(
    "byo-stocks/",
    env!("CARGO_PKG_VERSION"),
    " github.com/byo-os/byo-os"
);

const LARGEST: &str = "32000000";

/// What was asked
#[derive(Debug, Clone, PartialEq)]
pub enum About {
    /// Something that is kept with this key
    Data(String),
    /// With a number, as only the last one counts
    Search(u64),
}

/// It can't be shown with `{:?}`, as there can be a key in the address.
pub struct Question {
    pub kind: Kind,
    pub about: About,
    pub url: String,
    /// What `Last-Modified` was the last time
    pub since: String,
}

pub enum News {
    Data(Data, String),
    /// It is as it was.
    Same,
    Found(Vec<Found>),
}

pub struct Answer {
    pub kind: Kind,
    pub about: About,
    pub result: Result<News, Trouble>,
    /// How many seconds the server wants us to wait
    pub wait: Option<i64>,
}

pub trait Web {
    /// Ask in the background.
    fn ask(&mut self, question: Question);
}

/// Each question has a thread of its own. There are never more than one for each source.
pub struct Curl<F>(pub F);

impl<F: Fn(Answer) + Clone + Send + 'static> Web for Curl<F> {
    fn ask(&mut self, question: Question) {
        let tell = self.0.clone();
        std::thread::spawn(move || tell(judge(&question, get(&question).as_ref())));
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Reply {
    fn header(&self, name: &str) -> &str {
        let found = self.headers.iter().find(|(n, _)| n == name);
        found.map_or("", |(_, value)| value)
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
            reply = Some((status, headers.collect()));
        }
        let (status, headers) = reply?;
        Some(Self {
            status,
            headers,
            body: data.to_vec(),
        })
    }
}

/// What an answer means. Without one, nobody could be reached.
fn judge(question: &Question, reply: Option<&Reply>) -> Answer {
    let source = sources::of(question.kind);
    let result = match reply {
        None => Err(Trouble::Offline),
        Some(reply) => match reply.status {
            200 => read(source, question, reply),
            304 if !question.since.is_empty() => Ok(News::Same),
            429 => Err(Trouble::Busy),
            401 | 403 => Err(Trouble::Refused),
            400 | 404 => Err(Trouble::Unknown),
            500.. => Err(Trouble::Offline),
            // Also if it sends us elsewhere, as people have only agreed to this server.
            _ => Err(Trouble::Broken),
        },
    };
    if let Err(trouble) = &result {
        let status = reply.map(|r| r.status);
        tracing::warn!("{}: {trouble:?} ({status:?})", source.host());
    }
    let wait = reply.and_then(|r| r.header("retry-after").parse().ok());
    Answer {
        kind: question.kind,
        about: question.about.clone(),
        result,
        wait: wait.map(|w: i64| w.clamp(0, 86400)),
    }
}

fn read(source: &dyn Source, question: &Question, reply: &Reply) -> Result<News, Trouble> {
    match &question.about {
        About::Data(key) => {
            let data = source.read(key, &reply.body)?;
            Ok(News::Data(data, reply.header("last-modified").to_owned()))
        }
        About::Search(_) => source.found(&reply.body).map(News::Found),
    }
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
        "max-time = 60".to_owned(),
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

fn get(question: &Question) -> Option<Reply> {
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
    let written = input.write_all(config(&question.url, &question.since).as_bytes());
    drop(input);
    let output = child.wait_with_output().ok()?;
    // A part of an answer is none.
    (written.is_ok() && output.status.success())
        .then(|| Reply::read(&output.stdout))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(about: About, since: &str) -> Question {
        Question {
            kind: Kind::Crypto,
            about,
            url: "https://api.coingecko.com/x".into(),
            since: since.into(),
        }
    }

    #[test]
    fn answers() {
        let of = |data: &str, about: About, since: &str| {
            let reply = Reply::read(data.replace('\n', "\r\n").as_bytes());
            let answer = judge(&question(about, since), reply.as_ref());
            (answer.result.map(|_| ()), answer.wait)
        };
        let chart = || About::Data("coin-a-eur-1".into());
        let good = "HTTP/1.1 100 Continue\n\nHTTP/2 200\nLast-Modified: x\n\n{\"prices\":[]}";
        assert_eq!(of(good, chart(), ""), (Ok(()), None));
        assert_eq!(of(good, About::Search(1), ""), (Err(Trouble::Broken), None));
        let busy = "HTTP/2 429\nretry-after: 58\n\nThrottled";
        assert_eq!(of(busy, chart(), ""), (Err(Trouble::Busy), Some(58)));
        let same = "HTTP/2 304\nx: y\n\n";
        assert_eq!(of(same, chart(), "x").0, Ok(()));
        assert_eq!(of(same, chart(), "").0, Err(Trouble::Broken));
        // Nobody has agreed to another server.
        let moved = "HTTP/2 302\nlocation: https://evil.org\n\n";
        assert_eq!(of(moved, chart(), "").0, Err(Trouble::Broken));
        assert_eq!(of("", chart(), "").0, Err(Trouble::Offline));
    }

    #[test]
    fn what_is_said() {
        let said = config("https://a.org/?x=\"\n", "Mon, 28 Dec\r\nX: 1");
        assert!(said.contains("url = \"https://a.org/?x=\\\"\""), "{said}");
        // Nothing gets another line by itself.
        assert!(said.ends_with("header = \"If-Modified-Since: Mon, 28 DecX: 1\"\n"));
        assert!(!config("https://a.org", "").contains("If-Modified"));
        assert!(!said.contains("location"));
    }
}
