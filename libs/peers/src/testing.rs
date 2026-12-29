//! For tests of what uses streams: two connected ends in one process, and a `byo-devices` that only knows this process.
//!
//! ```
//! use std::io::{Read, Write};
//! use byo_peers::testing::{Way, pair};
//!
//! let (mut here, mut there, cable) = pair(&Way::default());
//! here.write_all(b"abc").unwrap();
//! let mut data = [0; 3];
//! there.read_exact(&mut data).unwrap();
//! cable.cut();
//! assert_eq!(there.read(&mut data).unwrap(), 0);
//! ```

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use byo::{Command, Prop, ResponseKind};

use crate::asker::Asker;
use crate::error::Error;
use crate::framed::{DATAGRAM, INFO, Info, Splitter, encode};
use crate::pass::{Pass, get};
use crate::server::Server;
use crate::stream::Stream;
use crate::wire::{Answer, Hello, LONGEST, Offer, Peer, Refusal, read_message, write_message};

/// How the way between two ends is
#[derive(Debug, Clone, Default)]
pub struct Way {
    /// In one direction
    pub latency: Duration,
    /// Which part of the datagrams is lost, from 0 to 1. All else arrives.
    pub loss: f64,
    /// How many bytes there is room for in a second, or any number
    pub rate: Option<u64>,
}

/// What is between the two ends
#[derive(Clone)]
pub struct Cable {
    ends: Arc<[UnixStream; 2]>,
    way: Arc<Mutex<Way>>,
}

impl Cable {
    /// Both sides find that the stream has ended, wherever they were.
    pub fn cut(&self) {
        for end in &*self.ends {
            let _ = end.shutdown(Shutdown::Both);
        }
    }

    /// What is on its way already isn't changed by it.
    pub fn change(&self, way: Way) {
        *lock(&self.way) = way;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("nobody panics with it")
}

/// Two ends of a stream. The first one has opened it, and belongs to another device of the same person.
pub fn pair(way: &Way) -> (Stream, Stream, Cable) {
    new_pair(way, false)
}

/// The same with datagrams, for [`Stream::framed`]
pub fn framed_pair(way: &Way) -> (Stream, Stream, Cable) {
    new_pair(way, true)
}

/// Whoever it is, their device is one's own.
pub fn own_peer(name: &str) -> Peer {
    Peer {
        device: name.to_lowercase(),
        name: name.to_owned(),
        group: "own".into(),
        own: true,
        ..Peer::default()
    }
}

fn new_pair(way: &Way, is_framed: bool) -> (Stream, Stream, Cable) {
    let make = || -> io::Result<_> {
        let ((here, a), (there, b)) = (UnixStream::pair()?, UnixStream::pair()?);
        let cable = join(a, b, way, is_framed)?;
        let here = Stream::new(here, own_peer("There"))?;
        Ok((here, Stream::new(there, own_peer("Here"))?, cable))
    };
    make().expect("there are sockets")
}

/// Pass on what comes from either one to the other.
fn join(a: UnixStream, b: UnixStream, way: &Way, is_framed: bool) -> io::Result<Cable> {
    let cable = Cable {
        ends: Arc::new([a, b]),
        way: Arc::new(Mutex::new(way.clone())),
    };
    let [a, b] = &*cable.ends;
    for (from, to) in [(a, b), (b, a)] {
        if is_framed {
            let info = Info {
                rtt: way.latency.as_secs_f64() * 2000.0,
                loss: way.loss,
                rate: way.rate.unwrap_or_default() as f64 * 8.0,
                ..Info::default()
            };
            let info = encode(INFO, &serde_json::to_vec(&info)?)?;
            (&mut &*to).write_all(&info)?;
        }
        pump(from.try_clone()?, to.try_clone()?, &cable, is_framed);
    }
    Ok(cable)
}

fn pump(mut from: UnixStream, mut to: UnixStream, cable: &Cable, is_framed: bool) {
    let (sender, parts) = sync_channel::<(Instant, Vec<u8>)>(256);
    let way = cable.way.clone();
    thread::spawn(move || {
        let mut splitter = Splitter::default();
        // Always the same, so that tests are, too
        let mut dice = 1u64;
        let mut part = vec![0; 16 * 1024];
        while let Ok(count @ 1..) = from.read(&mut part) {
            let way = lock(&way).clone();
            let due = Instant::now() + way.latency;
            if !is_framed {
                if sender.send((due, part[..count].to_vec())).is_err() {
                    return;
                }
                continue;
            }
            splitter.feed(&part[..count]);
            while let Ok(Some((kind, data))) = splitter.take() {
                dice = dice
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let is_lost = (dice >> 33) as f64 / f64::from(1u32 << 31) < way.loss
                    || data.len() > Info::default().largest;
                if kind == DATAGRAM && is_lost {
                    continue;
                }
                let frame = encode(kind, &data).expect("it was read like that");
                if sender.send((due, frame)).is_err() {
                    return;
                }
            }
        }
    });
    let way = cable.way.clone();
    thread::spawn(move || {
        for (due, data) in parts {
            thread::sleep(due.saturating_duration_since(Instant::now()));
            let rate = lock(&way).rate;
            if let Some(rate) = rate {
                thread::sleep(Duration::from_secs_f64(
                    data.len() as f64 / rate.max(1) as f64,
                ));
            }
            if to.write_all(&data).is_err() {
                return;
            }
        }
        let _ = to.shutdown(Shutdown::Write);
    });
}

// -- byo-devices ---------------------------------------------------------------------------------

/// Stands for `byo-devices`, for tests of a program that uses both [`Pass`] and [`Server`]. Both are really used then, over
/// sockets.
pub struct Daemon {
    folder: PathBuf,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    next: u32,
    way: Way,
    /// What is opened with a token: the service, and who the other side sees
    passes: HashMap<String, (String, Peer)>,
    serves: HashMap<String, String>,
    servers: HashMap<String, UnixStream>,
    waiting: HashMap<String, (UnixStream, bool)>,
    /// Whether to say first that someone is being asked
    is_asking: bool,
    refusal: Option<Error>,
    cables: Vec<Cable>,
}

impl State {
    fn token(&mut self) -> String {
        self.next += 1;
        format!("t{}", self.next)
    }
}

impl Default for Daemon {
    fn default() -> Self {
        Self::new()
    }
}

impl Daemon {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        // The names of sockets can't be long, and the folder for temporary files on a Mac is.
        let folder = PathBuf::from(format!("/tmp/byo-peers-{}-{next}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700).create(&folder).expect("there is /tmp");
        let listener = UnixListener::bind(folder.join("door")).expect("the folder is new");
        let state = Arc::new(Mutex::new(State::default()));
        let heard = state.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let state = heard.clone();
                thread::spawn(move || {
                    let _ = hear(stream, &state);
                });
            }
        });
        Self { folder, state }
    }

    fn props(&self, token: &str) -> Vec<Prop> {
        let socket = self.folder.join("door").display().to_string();
        vec![
            Prop::val("socket", socket),
            Prop::val("token", token.to_owned()),
        ]
    }

    /// The props of the answer to `?serve`
    pub fn serve(&self, service: &str) -> Vec<Prop> {
        let mut state = lock(&self.state);
        let token = state.token();
        state.serves.insert(token.clone(), service.into());
        self.props(&token)
    }

    pub fn server(&self, service: &str) -> Server {
        Server::parse(&self.serve(service)).expect("it is there")
    }

    /// The props of the answer to `?pass`. `from` is who the one that serves gets to see.
    pub fn pass(&self, service: &str, from: &Peer) -> Vec<Prop> {
        let mut state = lock(&self.state);
        let token = state.token();
        let pass = (service.to_owned(), from.clone());
        state.passes.insert(token.clone(), pass);
        self.props(&token)
    }

    pub fn open(&self, service: &str, from: &Peer) -> Result<Stream, Error> {
        Pass::parse(&self.pass(service, from))?.open()
    }

    /// An [`Asker`] whose `?pass` and `?serve` are answered here. `from` is who opens streams with it, always with the feature that
    /// it has asked for. All else is `unhandled`.
    pub fn asker(self: &Arc<Self>, from: Peer) -> Asker {
        let (sender, asked) = channel::<(String, u64, Vec<Prop>)>();
        let asker = Asker::new(move |kind, seq, _, props| {
            let _ = sender.send((kind.to_owned(), seq, props.to_vec()));
        });
        let (daemon, heard) = (Arc::downgrade(self), asker.clone());
        thread::spawn(move || {
            for (kind, seq, props) in asked {
                let Some(daemon) = daemon.upgrade() else {
                    return;
                };
                let of = |name| get(&props, name).unwrap_or_default();
                let props = match &*kind {
                    "serve" => daemon.serve(of("service")),
                    "pass" => {
                        let peer = Peer {
                            feature: of("feature").into(),
                            ..from.clone()
                        };
                        daemon.pass(of("service"), &peer)
                    }
                    _ => vec![Prop::val("error", "unhandled")],
                };
                heard.hear(&Command::Response {
                    kind: ResponseKind::from_wire(kind),
                    seq,
                    props,
                    body: None,
                });
            }
        });
        asker
    }

    /// For all streams from now on
    pub fn set_way(&self, way: Way) {
        lock(&self.state).way = way;
    }

    /// Say first that someone is being asked.
    pub fn set_asking(&self, is_asking: bool) {
        lock(&self.state).is_asking = is_asking;
    }

    /// Refuse all streams from now on, or none.
    pub fn set_refusal(&self, error: Option<Error>) {
        lock(&self.state).refusal = error;
    }

    /// End all streams that there are, as if the network was gone.
    pub fn cut(&self) {
        for cable in lock(&self.state).cables.drain(..) {
            cable.cut();
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.cut();
        for server in lock(&self.state).servers.values() {
            let _ = server.shutdown(Shutdown::Both);
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn hear(mut socket: UnixStream, state: &Mutex<State>) -> io::Result<()> {
    let Some(hello) = read_message::<Hello>(&mut socket, LONGEST)? else {
        return Ok(());
    };
    let mut all = lock(state);
    if let Some(service) = all.serves.remove(&hello.token) {
        write_message(&mut socket, &Answer::ok(None))?;
        let old = all.servers.insert(service, socket.try_clone()?);
        if let Some(old) = old {
            let _ = old.shutdown(Shutdown::Both);
        }
        drop(all);
        while let Some(refusal) = read_message::<Refusal>(&mut socket, LONGEST)? {
            let waiting = lock(state).waiting.remove(&refusal.refuse);
            if let Some((mut waiting, _)) = waiting {
                let answer = Answer::error(&Error::of(&refusal.error));
                let _ = write_message(&mut waiting, &answer);
            }
        }
        return Ok(());
    }
    if let Some((service, peer)) = all.passes.remove(&hello.token) {
        if all.is_asking {
            write_message(&mut socket, &Answer::asking())?;
        }
        if let Some(error) = &all.refusal {
            return write_message(&mut socket, &Answer::error(error));
        }
        let token = all.token();
        let offer = Offer {
            stream: token.clone(),
            peer,
            class: hello.class,
            args: hello.args,
            datagrams: hello.datagrams,
        };
        let server = all.servers.get_mut(&service);
        let is_sent = server.is_some_and(|s| write_message(s, &offer).is_ok());
        if !is_sent {
            return write_message(&mut socket, &Answer::error(&Error::Unknown));
        }
        all.waiting.insert(token, (socket, hello.datagrams));
        return Ok(());
    }
    if let Some((mut opener, is_framed)) = all.waiting.remove(&hello.token) {
        write_message(&mut opener, &Answer::ok(Some(own_peer("There"))))?;
        write_message(&mut socket, &Answer::ok(None))?;
        let cable = join(opener, socket, &all.way, is_framed)?;
        all.cables.push(cable);
        return Ok(());
    }
    write_message(&mut socket, &Answer::error(&Error::NotAllowed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framed::Frame;
    use crate::wire::Class;

    #[test]
    fn both_ends_can_finish_by_themselves() {
        let way = Way {
            latency: Duration::from_millis(10),
            ..Way::default()
        };
        let (mut here, mut there, _cable) = pair(&way);
        let data = vec![7; 300_000];
        let sent = data.clone();
        let writer = thread::spawn(move || {
            here.write_all(&sent).unwrap();
            here.shutdown(Shutdown::Write).unwrap();
            let mut answer = String::new();
            here.read_to_string(&mut answer).unwrap();
            answer
        });
        let mut got = Vec::new();
        there.read_to_end(&mut got).unwrap();
        assert!(got == data);
        there.write_all(b"done").unwrap();
        drop(there);
        assert_eq!(writer.join().unwrap(), "done");
    }

    #[test]
    fn only_datagrams_are_lost() {
        let way = Way {
            loss: 0.5,
            ..Way::default()
        };
        let (here, there, _cable) = framed_pair(&way);
        let (mut reader, _keep) = there.framed().unwrap();
        let (_, mut writer) = here.framed().unwrap();
        for number in 0..100u8 {
            writer.send(&[number]).unwrap();
            writer.send_datagram(&[number]).unwrap();
        }
        writer.send_datagram(&[0; 5000]).unwrap();
        writer.stream().shutdown(Shutdown::Write).unwrap();
        let (mut data, mut datagrams, mut infos) = (Vec::new(), 0, 0);
        while let Some(frame) = reader.next_frame().unwrap() {
            match frame {
                Frame::Data(d) => data.extend(d),
                Frame::Datagram(d) => {
                    assert_eq!(d.len(), 1);
                    datagrams += 1;
                }
                Frame::Info(info) => {
                    assert_eq!(info.loss, 0.5);
                    infos += 1;
                }
            }
        }
        assert_eq!(data, (0..100).collect::<Vec<u8>>());
        assert!((20..80).contains(&datagrams), "{datagrams}");
        assert_eq!(infos, 1);
    }

    #[test]
    fn a_program_that_opens_and_one_that_serves() {
        let daemon = Daemon::new();
        let from = own_peer("Laptop");
        assert_eq!(daemon.open("files", &from).unwrap_err(), Error::Unknown);
        let mut server = daemon.server("files");
        let serving = thread::spawn(move || {
            let first = server.next_stream().unwrap();
            assert_eq!(first.peer().name, "Laptop");
            assert_eq!(first.args()["path"], "a");
            assert_eq!(first.class(), Class::Bulk);
            let mut stream = first.accept().unwrap();
            stream.write_all(b"hello").unwrap();
            drop(stream);
            server.next_stream().unwrap().refuse(Error::Locked);
            drop(server.next_stream().unwrap());
            // Another one has taken over.
            assert!(server.next_stream().is_none());
        });
        let pass = Pass::parse(&daemon.pass("files", &from)).unwrap();
        let args = serde_json::json!({ "path": "a" });
        let mut stream = pass.class(Class::Bulk).args(args).open().unwrap();
        assert!(stream.peer().own);
        let mut data = String::new();
        stream.read_to_string(&mut data).unwrap();
        assert_eq!(data, "hello");
        assert_eq!(daemon.open("files", &from).unwrap_err(), Error::Locked);
        assert_eq!(daemon.open("files", &from).unwrap_err(), Error::Busy);
        let mut other = daemon.server("files");
        serving.join().unwrap();
        let closer = other.closer();
        closer.close();
        assert!(other.next_stream().is_none());
    }

    #[test]
    fn questions_and_refusals() {
        let daemon = Daemon::new();
        daemon.set_asking(true);
        daemon.set_refusal(Some(Error::Denied));
        let pass = Pass::parse(&daemon.pass("files", &own_peer("a"))).unwrap();
        let mut is_asked = false;
        let result = pass.open_asking(|| is_asked = true);
        assert_eq!(result.unwrap_err(), Error::Denied);
        assert!(is_asked);
        // Each token is for once.
        let props = daemon.pass("files", &own_peer("a"));
        let _ = Pass::parse(&props).unwrap().open();
        let again = Pass::parse(&props).unwrap().open();
        assert_eq!(again.unwrap_err(), Error::NotAllowed);
    }

    #[test]
    fn a_cut_ends_both() {
        let daemon = Daemon::new();
        let mut server = daemon.server("x");
        let serving = thread::spawn(move || {
            let mut stream = server.next_stream().unwrap().accept().unwrap();
            stream.write_all(b"1").unwrap();
            let mut rest = Vec::new();
            let _ = stream.read_to_end(&mut rest);
        });
        let mut stream = daemon.open("x", &own_peer("a")).unwrap();
        stream.read_exact(&mut [0]).unwrap();
        daemon.cut();
        assert_eq!(stream.read(&mut [0]).unwrap_or(0), 0);
        serving.join().unwrap();
    }
}
