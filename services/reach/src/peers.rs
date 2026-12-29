//! Streams to and from other devices. This is all that knows `byo_peers`.

use std::collections::HashSet;
use std::net::Shutdown;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{io, thread};

use byo::Prop;
use byo_peers::{Class, Frame, Pass, Peer, Server, Stream};
pub use byo_peers::{Error, Info, LINK, pass_props, serve_props};
use serde_json::{Value, json};

/// What waits to be sent. If a stream is so slow, nobody can use it.
const MOST_WAITING: usize = 256;
/// Streams that others have opened, of each service
const MOST_STREAMS: u32 = 16;
/// Of one device
const MOST_OF_ONE: usize = 3;
/// Without any news from the socket, a write doesn't wait longer.
const PATIENCE: Duration = Duration::from_secs(10);

/// How a stream begins, and what it is for
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    Input,
    Sound,
}

impl Service {
    pub const ALL: [Self; 2] = [Self::Input, Self::Sound];

    pub fn name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Sound => "sound",
        }
    }

    pub fn feature(self) -> &'static str {
        match self {
            Self::Input => "control",
            Self::Sound => "play",
        }
    }

    fn class(self) -> Class {
        match self {
            Self::Input => Class::Input,
            Self::Sound => Class::Live,
        }
    }
}

/// Streams have numbers, so that what comes late from an old one isn't taken for something else.
static NEXT: AtomicU64 = AtomicU64::new(1);

pub fn number() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Who is at the other end
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Who {
    pub device: String,
    pub name: String,
    pub person: String,
    pub is_own: bool,
}

impl From<&Peer> for Who {
    fn from(peer: &Peer) -> Self {
        Self {
            device: peer.device.clone(),
            name: byo_kit::out::clean(&peer.name.replace('\n', " "), 60),
            person: byo_kit::out::clean(&peer.person_name.replace('\n', " "), 60),
            is_own: peer.own,
        }
    }
}

/// What happens to streams
#[derive(Debug)]
pub enum News {
    /// Someone is asked there.
    Asking(u64),
    /// One that we wanted is there.
    Open(u64, Who, Link),
    /// Another device has opened one.
    Incoming(u64, Service, Who, Value, Link),
    Data(u64, Vec<u8>),
    Datagram(u64, Vec<u8>),
    Info(u64, Info),
    /// It has ended, or never began.
    Gone(u64, Option<Error>),
    /// Nobody gets us the streams of this service any more.
    Unserved(Service),
}

/// It waits if there is too much, so that nobody can fill the memory.
pub type Tell = Arc<dyn Fn(News) + Send + Sync>;

enum Out {
    Data(Vec<u8>),
    Datagram(Vec<u8>),
}

/// The end of a stream that can be written to. It ends when this is dropped.
#[derive(Debug)]
pub struct Link {
    out: Option<SyncSender<Out>>,
    stream: Option<Stream>,
}

impl Link {
    /// Both arrive in order. If there is no room, the stream is as good as gone.
    pub fn send(&self, data: Vec<u8>) {
        if let Some(out) = &self.out
            && out.try_send(Out::Data(data)).is_err()
        {
            self.end();
        }
    }

    /// Late ones are of no use, so they are left out if there is no room.
    pub fn send_datagram(&self, data: Vec<u8>) {
        if let Some(out) = &self.out {
            let _ = out.try_send(Out::Datagram(data));
        }
    }

    fn end(&self) {
        if let Some(stream) = &self.stream {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    /// For tests: what is written arrives there, with whether it is a datagram.
    #[cfg(test)]
    pub fn fake() -> (Self, impl Fn() -> Vec<(bool, Vec<u8>)>) {
        let (sender, receiver) = sync_channel(MOST_WAITING);
        let link = Self {
            out: Some(sender),
            stream: None,
        };
        let take = move || {
            let all = receiver.try_iter().map(|out| match out {
                Out::Data(data) => (false, data),
                Out::Datagram(data) => (true, data),
            });
            all.collect()
        };
        (link, take)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // The thread first writes what is still there, such as why it has ended, and then ends the stream.
        self.out = None;
    }
}

fn write(mut writer: byo_peers::FrameWriter, from: &Receiver<Out>) {
    while let Ok(out) = from.recv() {
        let result = match out {
            Out::Data(data) => writer.send(&data),
            Out::Datagram(data) => writer.send_datagram(&data),
        };
        if result.is_err() {
            break;
        }
    }
    let _ = writer.stream().shutdown(Shutdown::Both);
}

/// Take a stream apart in threads of its own. `begin` says that it is there, before anything that comes over it.
fn run(
    number: u64,
    stream: Stream,
    news: &Tell,
    begin: impl FnOnce(Link) -> News,
) -> io::Result<()> {
    stream.set_write_timeout(Some(PATIENCE))?;
    let own = stream.try_clone()?;
    let (mut reader, writer) = stream.framed()?;
    let (sender, receiver) = sync_channel(MOST_WAITING);
    let link = Link {
        out: Some(sender),
        stream: Some(own),
    };
    thread::spawn(move || write(writer, &receiver));
    news(begin(link));
    loop {
        let new = match reader.next_frame() {
            Ok(Some(Frame::Data(data))) => News::Data(number, data),
            Ok(Some(Frame::Datagram(data))) => News::Datagram(number, data),
            Ok(Some(Frame::Info(info))) => News::Info(number, info),
            Ok(None) => return Ok(()),
            Err(e) => return Err(e),
        };
        news(new);
    }
}

/// Open a stream with the answer to `?pass`. `args` is for the other side.
pub fn open(number: u64, service: Service, answer: Vec<Prop>, args: Value, news: Tell) {
    thread::spawn(move || {
        let result = (|| {
            let pass = Pass::parse(&answer)?;
            let pass = pass.class(service.class()).args(args).datagrams();
            let stream = pass.open_asking(|| news(News::Asking(number)))?;
            let who = Who::from(stream.peer());
            run(number, stream, &news, |link| News::Open(number, who, link)).map_err(Error::from)
        })();
        news(News::Gone(number, result.err()));
    });
}

/// Counts one stream of a device for as long as it is there.
struct Seat {
    count: Arc<AtomicU32>,
    devices: Arc<Mutex<Vec<String>>>,
    device: String,
}

impl Seat {
    fn take(
        count: &Arc<AtomicU32>,
        devices: &Arc<Mutex<Vec<String>>>,
        device: &str,
    ) -> Option<Self> {
        let mut all = devices.lock().ok()?;
        let of_it = all.iter().filter(|d| *d == device).count();
        if of_it >= MOST_OF_ONE || count.load(Ordering::Relaxed) >= MOST_STREAMS {
            return None;
        }
        all.push(device.to_owned());
        count.fetch_add(1, Ordering::Relaxed);
        Some(Self {
            count: count.clone(),
            devices: devices.clone(),
            device: device.to_owned(),
        })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.count.fetch_sub(1, Ordering::Relaxed);
        if let Ok(mut all) = self.devices.lock()
            && let Some(at) = all.iter().position(|d| *d == self.device)
        {
            all.swap_remove(at);
        }
    }
}

/// Take all streams of a service, with the answer to `?serve`.
pub fn serve(service: Service, answer: Vec<Prop>, news: Tell) {
    thread::spawn(move || {
        match Server::parse(&answer) {
            Ok(mut server) => take_all(service, &mut server, &news),
            Err(e) => tracing::info!("can't serve {}: {e}", service.name()),
        }
        news(News::Unserved(service));
    });
}

fn take_all(service: Service, server: &mut Server, news: &Tell) {
    let count = Arc::new(AtomicU32::new(0));
    let devices = Arc::new(Mutex::new(Vec::new()));
    while let Some(incoming) = server.next_stream() {
        let peer = incoming.peer();
        if peer.feature != service.feature() || !incoming.has_datagrams() {
            incoming.refuse(Error::Unknown);
            continue;
        }
        let Some(seat) = Seat::take(&count, &devices, &peer.device) else {
            incoming.refuse(Error::Busy);
            continue;
        };
        let (who, args) = (Who::from(peer), incoming.args().clone());
        let news = news.clone();
        thread::spawn(move || {
            let _seat = seat;
            let number = number();
            let result = incoming.accept().and_then(|stream| {
                run(number, stream, &news, |link| {
                    News::Incoming(number, service, who, args, link)
                })
            });
            news(News::Gone(number, result.err().map(Error::from)));
        });
    }
}

/// What the other side gets to see first
pub fn args(kind: &str) -> Value {
    json!({ "v": crate::messages::VERSION, "kind": kind })
}

/// The devices of `linked-device` objects have a prefix for those who observe them.
pub fn device_of(id: &str) -> &str {
    id.strip_prefix("devices:").unwrap_or(id)
}

/// Services that a device says it has
pub fn services(list: &str) -> HashSet<&str> {
    list.split([' ', ',']).filter(|s| !s.is_empty()).collect()
}
