//! Asking `byo-devices` from threads that wait for the answer, while the main loop is the only one that hears it, and taking the
//! streams of others.

use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use byo::{Command, Prop};

use crate::backoff::Backoff;
use crate::error::Error;
use crate::pass::{LINK, Pass, pass_props, serve_props};
use crate::server::{Incoming, Server};
use crate::wire::Peer;

/// How long our own daemons may take to answer. Nobody is asked for a pass: that is when the stream is opened.
const PATIENCE: Duration = Duration::from_secs(20);

/// How often to ask for the streams of a service at most
const PACE: Duration = Duration::from_secs(1);

/// How many streams of others there can be at once
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Of each device
    pub each: usize,
    /// Of all of them. A quarter of these is only for one's own devices, so that others can't take all.
    pub all: usize,
}

type Request = dyn Fn(&str, u64, &str, &[Prop]) + Send + Sync;

#[derive(Default)]
struct Waiting {
    last: u64,
    all: HashMap<(String, u64), Sender<Vec<Prop>>>,
}

/// Asks from any thread but the one that reads what comes, which would wait for itself.
#[derive(Clone)]
pub struct Asker {
    send: Arc<Request>,
    waiting: Arc<Mutex<Waiting>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing is half done if someone panics with one of ours.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Asker {
    /// `send` writes a request: its kind, number, target and props.
    pub fn new(send: impl Fn(&str, u64, &str, &[Prop]) + Send + Sync + 'static) -> Self {
        Self {
            send: Arc::new(send),
            waiting: Arc::default(),
        }
    }

    /// Whoever reads what comes gives everything here. Returns whether it was an answer for one of the threads.
    pub fn hear(&self, command: &Command) -> bool {
        let Command::Response {
            kind, seq, props, ..
        } = command
        else {
            return false;
        };
        let asked = lock(&self.waiting)
            .all
            .remove(&(kind.as_str().to_owned(), *seq));
        if let Some(asked) = &asked {
            let _ = asked.send(props.clone());
        }
        asked.is_some()
    }

    /// Ask something, and wait for the answer, which can have an `error`.
    pub fn ask(&self, kind: &str, to: &str, props: &[Prop]) -> Result<Vec<Prop>, Error> {
        self.ask_within(PATIENCE, kind, to, props)
    }

    fn ask_within(
        &self,
        patience: Duration,
        kind: &str,
        to: &str,
        props: &[Prop],
    ) -> Result<Vec<Prop>, Error> {
        let (sender, answer) = channel();
        let key = {
            let mut waiting = lock(&self.waiting);
            waiting.last += 1;
            let key = (kind.to_owned(), waiting.last);
            waiting.all.insert(key.clone(), sender);
            key
        };
        (self.send)(kind, key.1, to, props);
        let answer = answer.recv_timeout(patience);
        lock(&self.waiting).all.remove(&key);
        answer.map_err(|_| Error::NotReady)
    }

    /// Ask for something without caring for the answer. This doesn't wait.
    pub fn say(&self, kind: &str, to: &str, props: &[Prop]) {
        let seq = {
            let mut waiting = lock(&self.waiting);
            waiting.last += 1;
            waiting.last
        };
        (self.send)(kind, seq, to, props);
    }

    /// What opens a stream to a device
    pub fn pass(&self, device: &str, feature: &str, service: &str) -> Result<Pass, Error> {
        Pass::parse(&self.ask("pass", LINK, &pass_props(device, feature, service))?)
    }

    /// Take all streams of a service that others open with one of these features, for as long as this program runs. All others are
    /// refused here. Each has a thread, and counts for the limits until `f` returns, so that has to stay until the stream isn't used
    /// any more.
    pub fn serve(
        &self,
        service: &'static str,
        features: &[&'static str],
        limits: Limits,
        f: impl Fn(Incoming) + Send + Sync + 'static,
    ) {
        let (asker, features, f) = (self.clone(), features.to_vec(), Arc::new(f));
        thread::spawn(move || {
            let mut backoff = Backoff::new();
            let seats = Arc::default();
            loop {
                let props = asker.ask("serve", LINK, &serve_props(service, &features));
                let lasted = match props.and_then(|p| Server::parse(&p)) {
                    Ok(mut server) => {
                        let began = Instant::now();
                        while let Some(incoming) = server.next_stream() {
                            welcome(incoming, &features, limits, &seats, &f);
                        }
                        began.elapsed()
                    }
                    Err(e) => {
                        tracing::debug!("no streams for {service}: {e}");
                        Duration::ZERO
                    }
                };
                // It has to try again also if nobody has set up devices yet.
                thread::sleep(backoff.ended(lasted).max(PACE));
            }
        });
    }
}

fn welcome(
    incoming: Incoming,
    features: &[&str],
    limits: Limits,
    seats: &Arc<Seats>,
    f: &Arc<impl Fn(Incoming) + Send + Sync + 'static>,
) {
    // This is what was allowed, whatever the service is called.
    if !features.contains(&incoming.peer().feature.as_str()) {
        return incoming.refuse(Error::Denied);
    }
    let Some(seat) = Seats::take(seats, incoming.peer(), limits) else {
        return incoming.refuse(Error::Busy);
    };
    let f = f.clone();
    // Without a thread, the stream is dropped, which refuses it.
    let started = thread::Builder::new().spawn(move || {
        let _seat = seat;
        f(incoming);
    });
    if let Err(e) = started {
        tracing::warn!("there is no thread for a stream: {e}");
    }
}

/// How many streams each device has
#[derive(Default)]
struct Seats(Mutex<HashMap<String, usize>>);

/// Counts one stream until it is dropped.
struct Seat {
    seats: Arc<Seats>,
    device: String,
}

impl Seats {
    fn take(seats: &Arc<Self>, peer: &Peer, limits: Limits) -> Option<Seat> {
        let most = match peer.own {
            true => limits.all,
            false => limits.all - limits.all / 4,
        };
        let mut counts = lock(&seats.0);
        let its = counts.get(&peer.device).copied().unwrap_or_default();
        if its >= limits.each || counts.values().sum::<usize>() >= most {
            return None;
        }
        counts.insert(peer.device.clone(), its + 1);
        Some(Seat {
            seats: seats.clone(),
            device: peer.device.clone(),
        })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut counts = lock(&self.seats.0);
        match counts.get_mut(&self.device) {
            Some(count) if *count > 1 => *count -= 1,
            _ => drop(counts.remove(&self.device)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};

    use byo::ResponseKind;

    use super::*;
    use crate::stream::Stream;
    use crate::testing::{Daemon, own_peer};

    fn answer(kind: &'static str, seq: u64, word: &'static str) -> Command {
        Command::Response {
            kind: ResponseKind::from_wire(kind),
            seq,
            props: vec![Prop::val("error", word)],
            body: None,
        }
    }

    fn with_feature(name: &str, feature: &str) -> Peer {
        Peer {
            feature: feature.into(),
            ..own_peer(name)
        }
    }

    /// Try until the service is there, and there is room.
    fn open(daemon: &Daemon, service: &str, from: &Peer) -> Stream {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            match daemon.open(service, from) {
                Ok(stream) => return stream,
                Err(e @ (Error::Unknown | Error::Busy)) => {
                    assert!(Instant::now() < end, "{e}");
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("{e}"),
            }
        }
    }

    #[test]
    fn answers_find_who_asked() {
        let (sender, asked) = channel();
        let asker = Asker::new(move |kind, seq, to, _| {
            let _ = sender.send(format!("{kind} {seq} {to}"));
        });
        let ask = |kind: &'static str| {
            let asker = asker.clone();
            let thread = thread::spawn(move || asker.pass("abc", kind, "x").map(|_| ()));
            assert!(asked.recv().unwrap().starts_with("pass "));
            thread
        };
        // Both wait at the same time, so neither holds what the other one needs.
        let (first, second) = (ask("a"), ask("b"));
        asker.say("used", LINK, &[]);
        assert_eq!(asked.recv().unwrap(), "used 3 devices:link");
        // Others have numbers of their own.
        assert!(!asker.hear(&answer("grants", 1, "locked")));
        assert!(!asker.hear(&answer("pass", 7, "locked")));
        assert!(!asker.hear(&answer("used", 3, "locked")));
        assert!(asker.hear(&answer("pass", 2, "offline")));
        assert!(asker.hear(&answer("pass", 1, "denied")));
        assert!(!asker.hear(&answer("pass", 1, "denied")), "only once");
        assert_eq!(first.join().unwrap(), Err(Error::Denied));
        assert_eq!(second.join().unwrap(), Err(Error::Offline));
    }

    #[test]
    fn nobody_answers() {
        let asker = Asker::new(|_, _, _, _| ());
        let result = asker.ask_within(Duration::from_millis(10), "pass", LINK, &[]);
        assert_eq!(result.unwrap_err(), Error::NotReady);
        assert!(!asker.hear(&answer("pass", 1, "offline")), "it is too late");
        assert!(lock(&asker.waiting).all.is_empty());
    }

    #[test]
    fn a_stream_from_a_thread() {
        let daemon = Arc::new(Daemon::new());
        let asker = daemon.asker(own_peer("Laptop"));
        let limits = Limits { each: 4, all: 4 };
        asker.serve("echo", &["x"], limits, |incoming| {
            let mut stream = incoming.accept().unwrap();
            let mut data = [0; 3];
            // The first one only looks whether anyone is there.
            if stream.read_exact(&mut data).is_ok() {
                stream.write_all(&data).unwrap();
            }
        });
        drop(open(&daemon, "echo", &with_feature("Laptop", "x")));
        let mut stream = asker.pass("abc", "x", "echo").unwrap().open().unwrap();
        stream.write_all(b"abc").unwrap();
        let mut data = [0; 3];
        stream.read_exact(&mut data).unwrap();
        assert_eq!(&data, b"abc");
        // The service has something else, but this was only allowed for `y`.
        let other = asker.pass("abc", "y", "echo").unwrap().open();
        assert_eq!(other.unwrap_err(), Error::Denied);
    }

    #[test]
    fn there_is_room_for_some() {
        let daemon = Arc::new(Daemon::new());
        let asker = daemon.asker(own_peer("Laptop"));
        let limits = Limits { each: 1, all: 2 };
        asker.serve("wait", &["x"], limits, |incoming| {
            let mut stream = incoming.accept().unwrap();
            let _ = stream.read(&mut [0]);
        });
        let (laptop, phone) = (with_feature("Laptop", "x"), with_feature("Phone", "x"));
        let first = open(&daemon, "wait", &laptop);
        assert_eq!(daemon.open("wait", &laptop).unwrap_err(), Error::Busy);
        let second = open(&daemon, "wait", &phone);
        let tablet = with_feature("Tablet", "x");
        assert_eq!(daemon.open("wait", &tablet).unwrap_err(), Error::Busy);
        drop(first);
        // Once one has ended, there is room.
        let _third = open(&daemon, "wait", &tablet);
        drop(second);
    }

    #[test]
    fn others_cant_take_all() {
        let seats = Arc::default();
        let limits = Limits { each: 100, all: 8 };
        let mut friend = own_peer("Friend");
        friend.own = false;
        let taken: Vec<_> = std::iter::from_fn(|| Seats::take(&seats, &friend, limits)).collect();
        assert_eq!(taken.len(), 6);
        let own = own_peer("Laptop");
        let ours: Vec<_> = std::iter::from_fn(|| Seats::take(&seats, &own, limits)).collect();
        assert_eq!(ours.len(), 2);
        drop(taken);
        assert!(Seats::take(&seats, &friend, limits).is_some());
        drop(ours);
        assert!(lock(&seats.0).is_empty());
    }
}
