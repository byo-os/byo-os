//! Streams to and from other devices. This is all that knows `byo-peers`. Threads ask for them, while the main loop is the only
//! one that hears the answers.

use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::out::SharedOut;
use byo_peers::{Backoff, Class, Incoming, LINK, Pass, Server, pass_props, serve_props};
use serde_json::Value;

pub use byo_peers::Error;

pub const SERVICE: &str = "store";
const FEATURE: &str = "store";

/// How long `byo-devices` may take to answer. People are asked later, when the stream is opened.
const PATIENCE: Duration = Duration::from_secs(20);

/// How long to try to reach a device each time
const WAIT: Duration = Duration::from_secs(30);

pub fn is_device(id: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    (1..=64).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(is_fine)
}

#[derive(Default)]
struct Waiting {
    next: u64,
    all: HashMap<(&'static str, u64), Sender<Vec<Prop>>>,
}

#[derive(Clone)]
pub struct Link {
    out: SharedOut,
    waiting: Arc<Mutex<Waiting>>,
}

impl Link {
    pub fn new(out: SharedOut) -> Self {
        Self {
            out,
            waiting: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns whether it was an answer for one of the threads.
    pub fn hear(&self, command: &Command) -> bool {
        let Command::Response {
            kind, seq, props, ..
        } = command
        else {
            return false;
        };
        let kinds = ["pass", "serve", "seal", "unseal"];
        let Some(kind) = kinds.into_iter().find(|k| *k == kind.as_str()) else {
            return false;
        };
        let asked = self.lock().all.remove(&(kind, *seq));
        if let Some(asked) = &asked {
            let _ = asked.send(props.clone());
        }
        asked.is_some()
    }

    fn ask(&self, kind: &'static str, props: &[Prop]) -> Result<Vec<Prop>, Error> {
        let (sender, answer) = channel();
        let seq = {
            let mut waiting = self.lock();
            waiting.next += 1;
            let seq = waiting.next;
            waiting.all.insert((kind, seq), sender);
            seq
        };
        self.out.batch(|em| em.request(kind, seq, LINK, props));
        let answer = answer.recv_timeout(PATIENCE);
        self.lock().all.remove(&(kind, seq));
        answer.map_err(|_| Error::NotReady)
    }

    /// Open a stream to the store of another device. Only in threads, as the main loop would wait for itself.
    pub fn open(
        &self,
        device: &str,
        args: Value,
        asking: impl FnOnce(),
    ) -> Result<UnixStream, Error> {
        let answer = self.ask("pass", &pass_props(device, FEATURE, SERVICE))?;
        let pass = Pass::parse(&answer)?
            .class(Class::Bulk)
            .args(args)
            .wait(WAIT);
        Ok(pass.open_asking(asking)?.into_socket())
    }

    /// Encrypt something so that only the devices of the account can read it, and whoever gets back in to it. `None` if there
    /// is no account.
    pub fn seal(&self, text: &str) -> Option<String> {
        self.sealing("seal", "text", text, "sealed")
    }

    pub fn unseal(&self, sealed: &str) -> Option<String> {
        self.sealing("unseal", "sealed", sealed, "text")
    }

    fn sealing(
        &self,
        kind: &'static str,
        name: &'static str,
        value: &str,
        answer: &str,
    ) -> Option<String> {
        let props = [
            Prop::val("purpose", "backup"),
            Prop::val(name, value.to_owned()),
        ];
        let props = self.ask(kind, &props).ok()?;
        byo_kit::props::get(&props, answer).map(str::to_owned)
    }

    /// Get all streams of others that want to store something here, for as long as this program runs. `is_wanted` says whether
    /// anything is offered at all.
    pub fn serve(
        &self,
        is_wanted: impl Fn() -> bool + Send + 'static,
        mut f: impl FnMut(Incoming) + Send + 'static,
    ) {
        let link = self.clone();
        thread::spawn(move || {
            let mut backoff = Backoff::new();
            loop {
                if !is_wanted() {
                    thread::sleep(Duration::from_secs(1));
                    continue;
                }
                let answer = link.ask("serve", &serve_props(SERVICE, &[FEATURE]));
                let mut server = match answer.and_then(|props| Server::parse(&props)) {
                    Ok(server) => server,
                    Err(e) => {
                        tracing::debug!("storage can't be offered to other devices: {e}");
                        thread::sleep(backoff.ended(Duration::ZERO));
                        continue;
                    }
                };
                let began = Instant::now();
                while let Some(incoming) = server.next_stream() {
                    f(incoming);
                }
                thread::sleep(backoff.ended(began.elapsed()));
            }
        });
    }
}

#[cfg(test)]
pub mod tests {
    use std::io::{Read as _, Write as _};

    use byo::ResponseKind;
    use byo_kit::out::test_out;
    use byo_peers::testing::{Daemon, own_peer};

    use super::*;

    /// The commands without what is around them
    pub fn payload(out: &str) -> String {
        out.replace("\x1b_B", " ").replace("\x1b\\", " ")
    }

    /// Answers what is asked, as `byo-devices` would.
    fn answer(link: &Link, daemon: &Daemon, take: &impl Fn() -> String) {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            assert!(Instant::now() < end, "nothing was asked");
            for command in byo::parser::parse(&payload(&take())).unwrap() {
                let Command::Request { kind, seq, .. } = command else {
                    continue;
                };
                let props = match kind.as_str() {
                    "serve" => daemon.serve(SERVICE),
                    _ => daemon.pass(SERVICE, &own_peer("Laptop")),
                };
                let kind = ResponseKind::from_wire(kind.as_str());
                let answer = Command::Response {
                    kind,
                    seq,
                    props,
                    body: None,
                };
                assert!(link.hear(&answer));
                assert!(!link.hear(&answer));
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_stream_from_a_thread() {
        let (out, take) = test_out();
        let (link, daemon) = (Link::new(out), Daemon::new());
        link.serve(
            || true,
            |incoming| {
                assert_eq!(incoming.args()["want"], "files");
                incoming.accept().unwrap().write_all(b"abc").unwrap();
            },
        );
        answer(&link, &daemon, &take);
        let asking = link.clone();
        let opened = thread::spawn(move || {
            // The other thread may still be on its way to the socket.
            thread::sleep(Duration::from_millis(100));
            let args = serde_json::json!({ "want": "files" });
            let mut stream = asking.open("abc", args, || {}).unwrap();
            let mut text = String::new();
            stream.read_to_string(&mut text).unwrap();
            text
        });
        answer(&link, &daemon, &take);
        assert_eq!(opened.join().unwrap(), "abc");
        assert!(is_device("a-B_1") && !is_device("-a") && !is_device("a/b"));
    }
}
