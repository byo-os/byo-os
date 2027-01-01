//! Asking servers, and everything else that takes a while. This and `downloads.rs` are the only places that ask any.
//!
//! The feed of a podcast is on a server of whoever makes it, and following one means to ask that. The two servers where one can
//! search are another thing: `main.rs` only asks these after someone has agreed (`consent.rs`), and they can't send us on to others.

use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use byo_feeds::transcript::{self, Line};
use byo_feeds::{Answer, Ask, Chapter, Found, Known, Problem, chapters, fetch, markup};
use byo_kit::tr;
use byo_kit::uri::encode_part;
use byo_kit::web::{Curl, Fetch, Reply, Request, Trouble};
use serde::Deserialize;

use crate::books::{self, Book};
use crate::library::Id;

/// What we are. There is nothing about the person or the computer in it.
pub const AGENT: &str = concat!(
    "byo-podcasts/",
    env!("CARGO_PKG_VERSION"),
    " github.com/byo-os/byo-os"
);

pub const DIRECTORY: &str = "api.podcastindex.org";
pub const LIBRIVOX: &str = "librivox.org";

/// So many feeds are asked at once.
const THREADS: usize = 4;
/// Pictures, chapters and transcripts
const LARGEST: u64 = 16 << 20;
const MOST_HITS: usize = 50;

/// Something that was found
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hit {
    pub title: String,
    pub detail: String,
    /// The feed
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    Feed(u64, String, Known),
    /// What is at an address that someone has typed. The number says which search it is.
    Find(u64, String),
    /// Podcasts with these words
    Search(u64, String),
    /// Free audiobooks with this title or author
    FindBooks(u64, String),
    /// The chapters of a free audiobook, which are a feed
    FreeBook(Hit),
    /// Make a cover of a picture.
    Cover(u64, String, PathBuf),
    Chapters(Id, String),
    /// With its type
    Transcript(Id, String, String),
    Scan {
        folder: PathBuf,
        others: Vec<PathBuf>,
        covers: PathBuf,
    },
}

#[derive(Debug, PartialEq)]
pub enum News {
    Feed(u64, Result<Answer, Problem>),
    Find(u64, Result<Found, Problem>),
    /// From either of the two servers
    Hits(u64, Result<Vec<Hit>, String>),
    FreeBook(Hit, Result<Answer, Problem>),
    /// The address that it was made of, if that worked
    Cover(u64, Option<String>),
    Chapters(Id, Result<Vec<Chapter>, Problem>),
    Transcript(Id, Result<Vec<Line>, Problem>),
    Scan(Vec<Book>),
}

pub trait Online {
    /// Do it in the background.
    fn ask(&mut self, job: Job);
}

pub struct Workers(Sender<Job>);

impl Workers {
    pub fn new(tell: impl Fn(News) + Clone + Send + 'static) -> Self {
        let (sender, jobs) = mpsc::channel::<Job>();
        let jobs = Arc::new(Mutex::new(jobs));
        for _ in 0..THREADS {
            let (jobs, tell) = (jobs.clone(), tell.clone());
            std::thread::spawn(move || {
                loop {
                    let job = jobs.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(job) = job else { break };
                    tell(answer(job, &Curl));
                }
            });
        }
        Self(sender)
    }
}

impl Online for Workers {
    fn ask(&mut self, job: Job) {
        // They run as long as we do.
        let _ = self.0.send(job);
    }
}

pub fn answer(job: Job, web: &dyn Fetch) -> News {
    let ask = Ask::new(AGENT);
    let small = Ask {
        largest: LARGEST,
        ..ask.clone()
    };
    match job {
        Job::Feed(number, url, known) => News::Feed(number, fetch::get(web, &url, &known, &ask)),
        Job::Find(number, typed) => News::Find(number, fetch::find(web, &typed, &ask)),
        Job::Search(number, text) => News::Hits(number, search(web, &text)),
        Job::FindBooks(number, text) => News::Hits(number, find_books(web, &text)),
        Job::FreeBook(hit) => {
            let request = Request {
                largest: LARGEST,
                ..Request::new(&hit.url, AGENT)
            };
            let news = free_book(web.get(&request));
            News::FreeBook(hit, news)
        }
        Job::Cover(number, url, path) => {
            let picture = fetch::file(web, &url, &small).ok();
            let is_kept = picture.is_some_and(|(data, _)| books::keep_cover(&data, &path));
            News::Cover(number, is_kept.then_some(url))
        }
        Job::Chapters(id, url) => {
            let file = fetch::file(web, &url, &small);
            News::Chapters(id, file.map(|(data, _)| chapters::parse(&data, &url)))
        }
        Job::Transcript(id, url, mime) => {
            let file = fetch::file(web, &url, &small);
            let lines = file.map(|(data, kind)| {
                // Many servers say that everything is plain text.
                let is_vague =
                    kind.is_empty() || kind.starts_with("text/plain") || kind.contains("octet");
                transcript::parse(&data, if is_vague { &mime } else { &kind })
            });
            News::Transcript(id, lines)
        }
        Job::Scan {
            folder,
            others,
            covers,
        } => News::Scan(books::scan(&folder, &others, &covers)),
    }
}

/// It stays with this server, as people have only agreed to that.
fn request(url: String) -> Request {
    Request {
        time: Duration::from_secs(40),
        ..Request::new(url, AGENT)
    }
}

/// What a server said, or a sentence about why it didn't
fn check(reply: Result<Reply, Trouble>, name: &str) -> Result<Reply, String> {
    match reply {
        Ok(reply) if reply.status == 200 => Ok(reply),
        Ok(reply) if reply.status == 429 => Err(tr!(
            "{name} received too many requests. Try again later.",
            name
        )),
        Ok(reply) => Err(tr!(
            "{name} couldn’t search (error {number}).",
            name,
            number = reply.status
        )),
        Err(Trouble::Slow) => Err(tr!("{name} took too long to answer.", name)),
        Err(_) => Err(tr!("{name} couldn’t be reached.", name)),
    }
}

// -- Podcast Index ----------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(default)]
struct Directory {
    results: Vec<Entry>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Entry {
    collection_name: Option<String>,
    artist_name: Option<String>,
    feed_url: Option<String>,
}

fn search(web: &dyn Fetch, text: &str) -> Result<Vec<Hit>, String> {
    let url = format!("https://{DIRECTORY}/search?term={}", encode_part(text));
    let reply = check(web.get(&request(url)), "Podcast Index")?;
    let all: Directory = serde_json::from_slice(&reply.body)
        .map_err(|_| tr!("The answer of Podcast Index couldn’t be read.").to_owned())?;
    let hits = all.results.into_iter().filter_map(|entry| {
        Some(Hit {
            title: markup::line(&entry.collection_name.unwrap_or_default()),
            detail: markup::line(&entry.artist_name.unwrap_or_default()),
            url: byo_feeds::address::typed(&entry.feed_url?)?,
        })
    });
    let hits = hits.filter(|h| !h.title.is_empty());
    Ok(hits.take(MOST_HITS).collect())
}

// -- LibriVox ---------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(default)]
struct Catalog {
    books: Vec<Volume>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Volume {
    title: Option<String>,
    language: Option<String>,
    totaltimesecs: Option<serde_json::Value>,
    url_rss: Option<String>,
    authors: Vec<Author>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Author {
    first_name: Option<String>,
    last_name: Option<String>,
}

fn find_books(web: &dyn Fetch, text: &str) -> Result<Vec<Hit>, String> {
    // Titles have to begin with it, and authors are only known by their last name.
    let title = text.trim();
    let last = title.rsplit(' ').next().unwrap_or_default();
    let mut found: Vec<Hit> = Vec::new();
    for (name, value) in [("title", format!("^{title}")), ("author", last.to_owned())] {
        let url = format!(
            "https://{LIBRIVOX}/api/feed/audiobooks/?format=json&limit={MOST_HITS}&{name}={}",
            encode_part(&value)
        );
        let reply = web.get(&request(url));
        // That is how it says that there are none.
        if reply.as_ref().is_ok_and(|r| r.status == 404) {
            continue;
        }
        let reply = check(reply, "LibriVox")?;
        let all: Catalog = serde_json::from_slice(&reply.body)
            .map_err(|_| tr!("The answer of LibriVox couldn’t be read.").to_owned())?;
        for hit in all.books.into_iter().filter_map(volume) {
            if found.iter().all(|h| h.url != hit.url) {
                found.push(hit);
            }
        }
    }
    found.truncate(MOST_HITS);
    Ok(found)
}

fn volume(volume: Volume) -> Option<Hit> {
    let authors = volume.authors.into_iter().map(|a| {
        let names = [a.first_name, a.last_name].map(Option::unwrap_or_default);
        names.join(" ").trim().to_owned()
    });
    let authors = authors.collect::<Vec<_>>().join(", ");
    let seconds = volume.totaltimesecs.and_then(|t| t.as_u64()).unwrap_or(0);
    let length = (seconds > 0).then(|| crate::words::length(seconds as f64));
    let details = [Some(authors), volume.language, length];
    let details = details.into_iter().flatten().filter(|d| !d.is_empty());
    let url = volume.url_rss?;
    let is_theirs = byo_kit::web::host(&url).is_some_and(|h| h == LIBRIVOX);
    is_theirs.then(|| Hit {
        title: markup::line(&volume.title.unwrap_or_default()),
        detail: details.collect::<Vec<_>>().join(" · "),
        url,
    })
}

fn free_book(reply: Result<Reply, Trouble>) -> Result<Answer, Problem> {
    let reply = reply.map_err(Problem::Web)?;
    if reply.status != 200 {
        return Err(Problem::Status(reply.status));
    }
    let kind = reply.header("content-type").unwrap_or_default();
    let feed = byo_feeds::parse(&reply.body, kind, &reply.url).ok_or(Problem::NoFeed)?;
    Ok(Answer::New(Box::new(fetch::News {
        feed,
        known: Known::default(),
        url: reply.url,
    })))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Says the same to all, and keeps what it was asked.
    struct Server(u16, &'static str, RefCell<Vec<Request>>);

    impl Fetch for Server {
        fn get(&self, request: &Request) -> Result<Reply, Trouble> {
            self.2.borrow_mut().push(request.clone());
            let mut reply = Reply::of(self.0, &[], self.1.as_bytes());
            reply.url = request.url.clone();
            Ok(reply)
        }
    }

    fn server(status: u16, body: &'static str) -> Server {
        Server(status, body, RefCell::default())
    }

    #[test]
    fn a_directory() {
        let web = server(
            200,
            r#"{"resultCount":3,"results":[
                {"collectionName":"Bat &amp; Man","artistName":"Ana","feedUrl":"http://a.org/feed"},
                {"collectionName":"No feed"},{"collectionName":null,"feedUrl":"https://b.org"}]}"#,
        );
        let hits = search(&web, "bat man").unwrap();
        let hit = Hit {
            title: "Bat & Man".into(),
            detail: "Ana".into(),
            url: "https://a.org/feed".into(),
        };
        assert_eq!(hits, [hit]);
        let asked = web.2.borrow();
        assert_eq!(
            asked[0].url,
            "https://api.podcastindex.org/search?term=bat%20man"
        );
        // Nobody has agreed to another server.
        assert_eq!(
            (asked[0].hosts, asked[0].moves),
            (byo_kit::web::Hosts::Same, 0)
        );
        assert!(
            search(&server(429, ""), "x")
                .unwrap_err()
                .contains("too many")
        );
        assert!(search(&server(200, "<html>"), "x").is_err());
    }

    #[test]
    fn free_books() {
        let web = server(
            200,
            r#"{"books":[{"id":"253","title":"Pride and Prejudice","language":"English","totaltimesecs":47204,
                "url_rss":"https:\/\/librivox.org\/rss\/253","authors":[{"first_name":"Jane","last_name":"Austen"}]},
                {"title":"Elsewhere","url_rss":"https://evil.org/rss"}]}"#,
        );
        let hits = find_books(&web, "Jane Austen").unwrap();
        assert_eq!(hits.len(), 1, "the same book for both questions");
        assert_eq!(hits[0].detail, "Jane Austen · English · 13 hr 7 min");
        let asked = web.2.borrow();
        assert!(
            asked[0].url.ends_with("&title=%5EJane%20Austen"),
            "{}",
            asked[0].url
        );
        assert!(asked[1].url.ends_with("&author=Austen"));
        assert_eq!(
            find_books(&server(404, "{\"error\":\"\"}"), "x"),
            Ok(Vec::new())
        );
    }

    #[test]
    fn files_of_an_episode() {
        let web = server(200, r#"{"chapters":[{"startTime":0,"title":"One"}]}"#);
        let news = answer(Job::Chapters("1/a".into(), "https://a.org/c".into()), &web);
        let News::Chapters(id, Ok(all)) = news else {
            panic!("{news:?}");
        };
        assert_eq!((&*id, &*all[0].title), ("1/a", "One"));
        let web = server(200, "WEBVTT\n\n00:01.000 --> 00:02.000\nHello\n");
        let job = Job::Transcript("1/a".into(), "https://a.org/t".into(), "text/vtt".into());
        let News::Transcript(_, Ok(lines)) = answer(job, &web) else {
            panic!("no transcript");
        };
        assert_eq!((lines[0].start, &*lines[0].text), (Some(1.0), "Hello"));
        assert_eq!(
            answer(Job::Cover(1, "https://a.org/i".into(), "/x".into()), &web),
            News::Cover(1, None)
        );
    }
}
