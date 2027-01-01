//! Getting feeds, only if they have changed.
//!
//! These wait for the answer, so they are for a thread of their own.

use byo_kit::tr;
use std::time::Duration;

use byo_kit::web::{Fetch, Hosts, Reply, Request, Stop, Trouble};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::find::{self, Link};
use crate::{Feed, address, markup, parse};

/// Feeds of podcasts can have thousands of episodes with notes.
const LARGEST: u64 = 32 << 20;

/// Where feeds often are, if a website doesn't say it
const USUAL: [&str; 5] = ["/feed", "/feed.xml", "/rss.xml", "/atom.xml", "/index.xml"];

const ACCEPT: &str = "Accept: application/atom+xml, application/rss+xml, application/feed+json, \
    application/rdf+xml, application/xml;q=0.9, text/xml;q=0.9, application/json;q=0.8, text/html;q=0.7, */*;q=0.5";

/// How to ask
#[derive(Clone)]
pub struct Ask {
    /// What we are, such as `byo-reader/1`, for those who run the server
    pub agent: &'static str,
    /// How many bytes there can be
    pub largest: u64,
    /// Ends it from another thread
    pub stop: Stop,
}

impl Ask {
    pub fn new(agent: &'static str) -> Self {
        Self {
            agent,
            largest: LARGEST,
            stop: Stop::default(),
        }
    }

    fn request(&self, url: &str, known: &Known) -> Request {
        Request {
            hosts: Hosts::Any,
            moves: 5,
            since: known.since.clone(),
            etag: known.etag.clone(),
            headers: vec![ACCEPT.into()],
            largest: self.largest,
            time: Duration::from_secs(60),
            stop: self.stop.clone(),
            ..Request::new(url, self.agent)
        }
    }
}

/// What the server has said about the state of a feed. Keep it with the feed, and pass it on the next time.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    pub etag: String,
    pub since: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// Nothing has changed.
    Same,
    New(Box<News>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct News {
    pub feed: Feed,
    pub known: Known,
    /// Where the feed was in the end
    pub url: String,
}

/// What is at an address that someone has typed
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    Feed(Box<News>),
    /// It is a website, with at least one of these.
    Links(Vec<Link>),
}

/// Why there is no feed
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Web(Trouble),
    /// It isn't there any more (410), so nobody has to ask again.
    Gone,
    /// The server wants us to wait for so many seconds.
    Wait(i64),
    Status(u16),
    /// There is something, but no feed.
    NoFeed,
    /// This is no address.
    NoAddress,
}

impl Problem {
    /// A sentence for people
    pub fn text(self) -> &'static str {
        match self {
            Self::Web(Trouble::Offline) => tr!("The server couldn’t be reached."),
            Self::Web(Trouble::Slow) => tr!("The server took too long to answer."),
            Self::Web(Trouble::TooLarge) => tr!("The feed is too large."),
            Self::Web(Trouble::NotAllowed) => tr!("The connection wouldn’t be encrypted."),
            Self::Web(Trouble::Stopped) => tr!("This was canceled."),
            Self::Web(Trouble::Broken) => tr!("The server’s answer couldn’t be read."),
            Self::Gone => tr!("This feed no longer exists."),
            Self::Wait(_) => tr!("The server is busy. Try again later."),
            Self::Status(401 | 403) => tr!("The server doesn’t give access to this."),
            Self::Status(404) => tr!("There is nothing at this address."),
            Self::Status(_) => tr!("The server had a problem."),
            Self::NoFeed => tr!("There is no feed at this address."),
            Self::NoAddress => tr!("This isn’t an address of a website."),
        }
    }
}

fn check(reply: Reply) -> Result<Reply, Problem> {
    match reply.status {
        200..=299 => Ok(reply),
        410 => Err(Problem::Gone),
        429 | 503 => Err(Problem::Wait(
            reply.wait(Timestamp::now()).unwrap_or(3600).min(7 * 86400),
        )),
        // It would have sent us somewhere that may not be asked, such as without encryption.
        300..=399 => Err(Problem::Web(Trouble::NotAllowed)),
        status => Err(Problem::Status(status)),
    }
}

fn news(reply: &Reply) -> Option<News> {
    let kind = reply.header("content-type").unwrap_or_default();
    let feed = parse(&reply.body, kind, &reply.url)?;
    let header = |name| reply.header(name).unwrap_or_default().to_owned();
    Some(News {
        feed,
        known: Known {
            etag: header("etag"),
            since: header("last-modified"),
        },
        url: reply.url.clone(),
    })
}

/// Get a feed, unless nothing has changed since `known`.
pub fn get(web: &dyn Fetch, url: &str, known: &Known, ask: &Ask) -> Result<Answer, Problem> {
    let url = address::typed(url).ok_or(Problem::NoAddress)?;
    let reply = web.get(&ask.request(&url, known)).map_err(Problem::Web)?;
    if reply.status == 304 {
        return Ok(Answer::Same);
    }
    let news = news(&check(reply)?).ok_or(Problem::NoFeed)?;
    Ok(Answer::New(Box::new(news)))
}

/// Get a file that belongs to a feed, such as chapters, a transcript or a small picture, with its type.
pub fn file(web: &dyn Fetch, url: &str, ask: &Ask) -> Result<(Vec<u8>, String), Problem> {
    let mut request = ask.request(&address::secure(url), &Known::default());
    request.headers.clear();
    let reply = check(web.get(&request).map_err(Problem::Web)?)?;
    let kind = reply.header("content-type").unwrap_or_default().to_owned();
    Ok((reply.body, kind))
}

/// What is at an address that someone has typed: a feed, or a website that has some
pub fn find(web: &dyn Fetch, typed: &str, ask: &Ask) -> Result<Found, Problem> {
    let url = address::typed(typed).ok_or(Problem::NoAddress)?;
    let known = Known::default();
    let reply = web.get(&ask.request(&url, &known)).map_err(Problem::Web)?;
    let reply = check(reply)?;
    if let Some(news) = news(&reply) {
        return Ok(Found::Feed(Box::new(news)));
    }
    let kind = reply.header("content-type").unwrap_or_default();
    let links = find::links(&markup::text_of(&reply.body, kind), &reply.url);
    if !links.is_empty() {
        return Ok(Found::Links(links));
    }
    for path in USUAL {
        if ask.stop.is_stopped() {
            return Err(Problem::Web(Trouble::Stopped));
        }
        let Some(url) = address::join(&reply.url, path) else {
            break;
        };
        let reply = web.get(&ask.request(&url, &known));
        let found = reply.ok().filter(|r| r.status == 200);
        if let Some(news) = found.as_ref().and_then(news) {
            return Ok(Found::Feed(Box::new(news)));
        }
    }
    Err(Problem::NoFeed)
}
