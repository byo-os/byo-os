//! The streams to other devices, which `byo-devices` has. All that we need of `byo-peers` is here.
//!
//! Each device has a lane: a thread that takes one packet after the other to it, and keeps the stream for a while. If a
//! device can't be reached, `byo-devices` seals a packet and puts it into its mailbox as a letter. Those of others are
//! `mail-item` objects, which stay until we have taken them.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use byo::Prop;
use byo_kit::out::{SharedOut, base64, val};
use byo_kit::props::get;
use byo_peers::{
    Backoff, Class, Error, Incoming, LINK, Pass, Server, Stream, pass_props, serve_props,
};

use crate::core;
use crate::wire::{Answer, FEATURE, LONGEST, Packet, SERVICE};

/// How long our own daemons may take to answer
const PATIENCE: Duration = Duration::from_secs(20);
/// The same for other devices
const TAKING: Duration = Duration::from_secs(30);
/// So long, a stream stays open after the last packet. It costs almost nothing.
const KEPT: Duration = Duration::from_secs(60);
/// How many streams others can have here, and each device of them
const STREAMS: usize = 64;
const STREAMS_EACH: usize = 4;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("nobody panics with it")
}

/// What is asked of our own daemons by threads that wait for the answer
pub struct Doors {
    out: SharedOut,
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, Sender<Vec<Prop>>>>,
}

impl Doors {
    pub fn new(out: SharedOut) -> Self {
        Self {
            out,
            next: AtomicU64::new(1),
            waiting: Mutex::default(),
        }
    }

    /// Ask, and wait for the answer. Never call this from the main loop, which has to pass it on.
    fn ask(&self, kind: &str, to: &str, props: &[Prop]) -> Result<Vec<Prop>, Error> {
        let seq = self.next.fetch_add(1, Ordering::Relaxed);
        let (sender, answer) = channel();
        lock(&self.waiting).insert(seq, sender);
        self.out.batch(|em| em.request(kind, seq, to, props));
        let answer = answer.recv_timeout(PATIENCE);
        lock(&self.waiting).remove(&seq);
        answer.map_err(|_| Error::NotReady)
    }

    /// Ask for something without caring for the answer.
    pub fn say(&self, kind: &str, to: &str, props: &[Prop]) {
        let seq = self.next.fetch_add(1, Ordering::Relaxed);
        self.out.batch(|em| em.request(kind, seq, to, props));
    }

    /// Get what is in a letter. It is nothing if that makes no sense.
    fn letter(&self, id: &str) -> Result<Option<Packet>, Error> {
        let answer = self.ask("mail", LINK, &[val("id", id)])?;
        if let Some(word) = get(&answer, "error") {
            return Err(Error::of(word));
        }
        let data = get(&answer, "data").filter(|d| d.len() <= LONGEST * 2);
        let data = data.and_then(|d| STANDARD.decode(d).ok());
        Ok(data.and_then(|d| serde_json::from_slice(&d).ok()))
    }

    /// Have a letter thrown away.
    pub fn letter_done(&self, id: &str) {
        self.out
            .batch(|em| em.message("mail-done", LINK, &[val("id", id)]));
    }

    /// An answer has come, in the main loop.
    pub fn answer(&self, seq: u64, props: Vec<Prop>) {
        if let Some(sender) = lock(&self.waiting).remove(&seq) {
            let _ = sender.send(props);
        }
    }
}

/// The way to other devices
pub trait Dial: Send + Sync {
    fn open(&self, device: &str) -> Result<Stream, Error>;
    /// Put something into the mailbox of a device. It is there once this returns.
    fn post(&self, device: &str, data: &[u8]) -> Result<(), Error>;
}

impl Dial for Doors {
    fn open(&self, device: &str) -> Result<Stream, Error> {
        let props = self.ask("pass", LINK, &pass_props(device, FEATURE, SERVICE))?;
        Pass::parse(&props)?.class(Class::Normal).open()
    }

    fn post(&self, device: &str, data: &[u8]) -> Result<(), Error> {
        let props = [
            val("device", device),
            val("service", SERVICE),
            val("data", base64(data)),
        ];
        let answer = self.ask("post", LINK, &props)?;
        get(&answer, "error").map_or(Ok(()), |word| Err(Error::of(word)))
    }
}

/// What a lane should take to its device
pub struct Job {
    pub packet: Packet,
    pub is_letter: bool,
}

/// What has become of it
#[derive(Debug)]
pub enum Trip {
    Answered(Answer),
    /// It is in the mailbox.
    Posted,
    Failed(Error),
}

fn trouble(e: &io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Error::Unanswered,
        _ => Error::Lost,
    }
}

fn exchange(stream: &mut Stream, packet: &Packet) -> io::Result<Answer> {
    byo_peers::write_message(stream, packet)?;
    let answer = byo_peers::read_message(stream, LONGEST)?;
    answer.ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
}

fn open(dial: &dyn Dial, device: &str) -> Result<Stream, Error> {
    let stream = dial.open(device)?;
    let times = stream
        .set_read_timeout(Some(TAKING))
        .and_then(|()| stream.set_write_timeout(Some(TAKING)));
    times.map_err(|e| trouble(&e))?;
    Ok(stream)
}

fn travel(dial: &dyn Dial, device: &str, job: &Job, kept: &mut Option<Stream>) -> Trip {
    if job.is_letter {
        *kept = None;
        // There is nothing in it that couldn't be written.
        let data = serde_json::to_vec(&job.packet).unwrap_or_default();
        return match dial.post(device, &data) {
            Ok(()) => Trip::Posted,
            Err(e) => Trip::Failed(e),
        };
    }
    // One that was kept may have ended meanwhile. Everything can be sent twice, so it is fine to try again.
    if let Some(mut stream) = kept.take()
        && let Ok(answer) = exchange(&mut stream, &job.packet)
    {
        *kept = Some(stream);
        return Trip::Answered(answer);
    }
    let mut stream = match open(dial, device) {
        Ok(stream) => stream,
        Err(e) => return Trip::Failed(e),
    };
    match exchange(&mut stream, &job.packet) {
        Ok(answer) => {
            *kept = Some(stream);
            Trip::Answered(answer)
        }
        Err(e) => Trip::Failed(trouble(&e)),
    }
}

/// Take all jobs to a device, until nobody can send any more.
pub fn lane(
    dial: Arc<dyn Dial>,
    device: String,
    jobs: Receiver<Job>,
    done: impl Fn(&str, Job, Trip) + Send + 'static,
) {
    thread::spawn(move || {
        let mut kept = None;
        loop {
            match jobs.recv_timeout(KEPT) {
                Ok(job) => {
                    let trip = travel(&*dial, &device, &job, &mut kept);
                    done(&device, job, trip);
                }
                Err(RecvTimeoutError::Timeout) => kept = None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
}

/// Get all letters whose IDs come, one after the other.
pub fn fetch(
    doors: Arc<Doors>,
    letters: Receiver<String>,
    take: impl Fn(String, Result<Option<Packet>, Error>) + Send + 'static,
) {
    thread::spawn(move || {
        for id in letters {
            let letter = doors.letter(&id);
            take(id, letter);
        }
    });
}

/// What does something with a packet from others, and finds the answer
pub type Take = dyn Fn(core::Sender, Packet) -> Option<Answer> + Send + Sync;

/// Take the streams of others, for as long as we run. Each has a thread.
pub fn serve(doors: Arc<Doors>, take: Arc<Take>) {
    thread::spawn(move || {
        let mut backoff = Backoff::new();
        let open: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
        loop {
            let props = doors.ask("serve", LINK, &serve_props(SERVICE, &[FEATURE]));
            match props.and_then(|p| Server::parse(&p)) {
                Ok(mut server) => {
                    backoff.connected();
                    while let Some(incoming) = server.next_stream() {
                        welcome(incoming, &open, &take);
                    }
                }
                Err(e) => tracing::debug!("no streams for {SERVICE}: {e}"),
            }
            // It has to try again also if nobody has set up devices yet.
            thread::sleep(backoff.next_pause().max(Duration::from_secs(1)));
        }
    });
}

fn welcome(incoming: Incoming, open: &Arc<Mutex<HashMap<String, usize>>>, take: &Arc<Take>) {
    let peer = incoming.peer().clone();
    if peer.feature != FEATURE || peer.own != peer.person.is_empty() {
        incoming.refuse(Error::Denied);
        return;
    }
    let has_room = {
        let mut open = lock(open);
        let all: usize = open.values().sum();
        let count = open.entry(peer.device.clone()).or_default();
        let has_room = all < STREAMS && *count < STREAMS_EACH;
        *count += usize::from(has_room);
        has_room
    };
    if !has_room {
        incoming.refuse(Error::Busy);
        return;
    }
    let (open, take) = (open.clone(), take.clone());
    thread::spawn(move || {
        if let Ok(mut stream) = incoming.accept() {
            let from = core::Sender {
                device: peer.device.clone(),
                person: peer.person.clone(),
            };
            if let Err(e) = answer_all(&mut stream, &from, &*take) {
                tracing::debug!("a stream has ended: {e}");
            }
        }
        let mut open = lock(&open);
        if let Some(count) = open.get_mut(&peer.device) {
            *count -= 1;
            if *count == 0 {
                open.remove(&peer.device);
            }
        }
    });
}

fn answer_all(stream: &mut Stream, from: &core::Sender, take: &Take) -> io::Result<()> {
    stream.set_write_timeout(Some(TAKING))?;
    // Whoever has opened it closes it first.
    stream.set_read_timeout(Some(KEPT + TAKING))?;
    while let Some(packet) = byo_peers::read_message(stream, LONGEST)? {
        let Some(answer) = take(from.clone(), packet) else {
            break;
        };
        byo_peers::write_message(stream, &answer)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use byo_peers::testing::{Daemon, own_peer};

    use super::*;

    /// A `byo-devices` that only knows this process, where one device can be reached
    struct Other(Daemon);

    impl Dial for Other {
        fn open(&self, device: &str) -> Result<Stream, Error> {
            if device != "dphone" {
                return Err(Error::Offline);
            }
            let props = self.0.pass(SERVICE, &own_peer("dme"));
            Pass::parse(&props)?.open()
        }

        fn post(&self, _: &str, data: &[u8]) -> Result<(), Error> {
            let packet: Result<Packet, _> = serde_json::from_slice(data);
            packet.map(|_| ()).map_err(|_| Error::Denied)
        }
    }

    #[test]
    fn packets_and_answers() {
        let daemon = Daemon::new();
        let mut server = daemon.server(SERVICE);
        thread::spawn(move || {
            let answer = |_: core::Sender, packet: Packet| {
                let taken = packet.got;
                Some(Answer {
                    taken,
                    ..Answer::default()
                })
            };
            while let Some(incoming) = server.next_stream() {
                let mut stream = incoming.accept().unwrap();
                let from = core::Sender {
                    device: "dme".into(),
                    person: String::new(),
                };
                let _ = answer_all(&mut stream, &from, &answer);
            }
        });
        let dial: Arc<dyn Dial> = Arc::new(Other(daemon));
        let trip = |device: &str, count: usize, is_letter: bool| {
            let (jobs, receiver) = channel();
            let (sender, trips) = channel();
            lane(dial.clone(), device.into(), receiver, move |_, _, trip| {
                let _ = sender.send(trip);
            });
            for i in 0..count {
                let packet = Packet {
                    got: vec![format!("dme-{}", i + 1)],
                    ..Packet::default()
                };
                jobs.send(Job { packet, is_letter }).unwrap();
            }
            let trips = (0..count).map(|_| trips.recv_timeout(Duration::from_secs(20)).unwrap());
            trips.collect::<Vec<_>>()
        };
        for (i, trip) in trip("dphone", 3, false).into_iter().enumerate() {
            let Trip::Answered(answer) = trip else {
                panic!("{trip:?}");
            };
            assert_eq!(answer.taken, [format!("dme-{}", i + 1)]);
        }
        assert!(matches!(
            trip("daway", 1, false)[0],
            Trip::Failed(Error::Offline)
        ));
        assert!(matches!(trip("daway", 1, true)[0], Trip::Posted));
    }
}
