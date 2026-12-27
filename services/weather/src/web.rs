//! Asking servers. This is the only place that does.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use byo_kit::web::{Curl as Program, Fetch, Hosts, Pace, Reply, Request};

/// Both services want programs to say what they are. There is nothing about the person or the computer in it.
const AGENT: &str = concat!(
    "byo-weather/",
    env!("CARGO_PKG_VERSION"),
    " github.com/byo-os/byo-os"
);

/// Nominatim allows one request per second.
const BETWEEN: Duration = Duration::from_millis(1100);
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
    /// It may only send us to these, as people have only agreed to them.
    pub hosts: Hosts,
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
    let mut pace = Pace::new(BETWEEN);
    while let Ok(question) = questions.recv() {
        pace.wait();
        let request = Request {
            hosts: question.hosts,
            moves: MOVES,
            since: question.since,
            ..Request::new(question.url, AGENT)
        };
        let reply = Program.get(&request).ok();
        pace.note();
        tell((question.about, reply));
    }
}
