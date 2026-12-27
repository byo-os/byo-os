//! Asking servers. This is the only place that does.

use std::time::Duration;

use byo_kit::web::{Curl as Program, Fetch, Reply, Request};
use jiff::Timestamp;

use crate::item::Kind;
use crate::sources::{self, Data, Found, Source, Trouble};

/// What we are. There is nothing about the person or the computer in it.
const AGENT: &str = concat!(
    "byo-stocks/",
    env!("CARGO_PKG_VERSION"),
    " github.com/byo-os/byo-os"
);

const LARGEST: u64 = 32_000_000;
const PATIENCE: Duration = Duration::from_secs(60);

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
        std::thread::spawn(move || {
            let reply = Program.get(&request(&question)).ok();
            tell(judge(&question, reply.as_ref()));
        });
    }
}

/// It stays with this server, as people have only agreed to that.
fn request(question: &Question) -> Request {
    Request {
        since: question.since.clone(),
        largest: LARGEST,
        time: PATIENCE,
        ..Request::new(&question.url, AGENT)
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
    let wait = reply.and_then(|r| r.wait(Timestamp::now()));
    Answer {
        kind: question.kind,
        about: question.about.clone(),
        result,
        wait: wait.map(|w| w.min(86400)),
    }
}

fn read(source: &dyn Source, question: &Question, reply: &Reply) -> Result<News, Trouble> {
    match &question.about {
        About::Data(key) => {
            let data = source.read(key, &reply.body)?;
            let modified = reply.header("last-modified").unwrap_or_default();
            Ok(News::Data(data, modified.to_owned()))
        }
        About::Search(_) => source.found(&reply.body).map(News::Found),
    }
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
        let of = |reply: Option<Reply>, about: About, since: &str| {
            let answer = judge(&question(about, since), reply.as_ref());
            (answer.result.map(|_| ()), answer.wait)
        };
        let reply =
            |status, headers: &[(&str, &str)], body: &[u8]| Some(Reply::of(status, headers, body));
        let chart = || About::Data("coin-a-eur-1".into());
        let good = || reply(200, &[("last-modified", "x")], b"{\"prices\":[]}");
        assert_eq!(of(good(), chart(), ""), (Ok(()), None));
        assert_eq!(
            of(good(), About::Search(1), ""),
            (Err(Trouble::Broken), None)
        );
        let busy = reply(429, &[("retry-after", "58")], b"Throttled");
        assert_eq!(of(busy, chart(), ""), (Err(Trouble::Busy), Some(58)));
        assert_eq!(of(reply(304, &[], b""), chart(), "x").0, Ok(()));
        assert_eq!(
            of(reply(304, &[], b""), chart(), "").0,
            Err(Trouble::Broken)
        );
        // Nobody has agreed to another server.
        let moved = reply(302, &[("location", "https://evil.org")], b"");
        assert_eq!(of(moved, chart(), "").0, Err(Trouble::Broken));
        assert_eq!(request(&question(chart(), "")).moves, 0);
        assert_eq!(of(None, chart(), "").0, Err(Trouble::Offline));
    }
}
