//! Asking `byo-devices` for streams from any thread, while the main loop is the only one that hears answers. This is all
//! that knows how that is done, for the programs about other computers and screens.

use std::collections::HashMap;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use byo::{Command, Prop};
use byo_kit::out::SharedOut;
use byo_kit::props::{get, has};
use byo_peers::{Backoff, Error, Incoming, LINK, Pass, Server, pass_props, serve_props};

/// How long an answer may take, which nobody has to be asked for
const PATIENCE: Duration = Duration::from_secs(20);

/// How long someone has to confirm this device, or to enter the passphrase. `byo-devices` asks for that by itself, and ends it.
const CONFIRMING: Duration = Duration::from_secs(330);

/// Answers without a question are there long before that.
const AT_ONCE: Duration = Duration::from_secs(2);

/// What `byo-devices` says if the other device hasn't confirmed this one
const UNCONFIRMED: &str = "unconfirmed";
const PASSPHRASE: &str = "unconfirmed, passphrase";

/// Whether the other device first has to know that this one is really ours, and whether the passphrase would do
pub fn unconfirmed(error: &Error) -> Option<bool> {
    match error {
        Error::Failed(why) if why == PASSPHRASE => Some(true),
        Error::Failed(why) if why == UNCONFIRMED => Some(false),
        _ => (error.word() == UNCONFIRMED).then_some(false),
    }
}

/// [`Error::text`], also for this
pub fn text_of(error: &Error, name: &str) -> String {
    match unconfirmed(error) {
        Some(true) => format!(
            "“{name}” hasn’t confirmed this device. Try again and enter the passphrase for remote access, or confirm this \
             device in Devices on “{name}”."
        ),
        Some(false) => format!(
            "“{name}” hasn’t confirmed this device. Confirm it in Devices on “{name}”, then try again."
        ),
        None => error.text(name),
    }
}

/// IDs of devices are in names of files and commands.
pub fn is_device(id: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    (1..=64).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(is_fine)
}

/// The ID of a device from that of its object, such as `devices:abc`
pub fn device_of(object: &str) -> Option<&str> {
    let id = object.rsplit(':').next()?;
    is_device(id).then_some(id)
}

#[derive(Default)]
struct Waiting {
    next: u64,
    all: HashMap<(bool, u64), Sender<Vec<Prop>>>,
}

#[derive(Clone)]
pub struct Peers {
    out: SharedOut,
    waiting: Arc<Mutex<Waiting>>,
}

impl Peers {
    pub fn new(out: SharedOut) -> Self {
        Self {
            out,
            waiting: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The main loop gives everything here that it hears. Returns whether it was an answer for one of the threads.
    pub fn hear(&self, command: &Command) -> bool {
        let Command::Response {
            kind, seq, props, ..
        } = command
        else {
            return false;
        };
        let is_pass = match kind.as_str() {
            "pass" => true,
            "serve" => false,
            _ => return false,
        };
        let asked = self.lock().all.remove(&(is_pass, *seq));
        if let Some(asked) = &asked {
            let _ = asked.send(props.clone());
        }
        asked.is_some()
    }

    /// `waiting` is called if there is no answer at once, as someone is asked then.
    fn ask(
        &self,
        is_pass: bool,
        props: &[Prop],
        waiting: impl FnOnce(),
    ) -> Result<Vec<Prop>, Error> {
        let (sender, answer) = channel();
        let seq = {
            let mut waiting = self.lock();
            waiting.next += 1;
            let seq = waiting.next;
            waiting.all.insert((is_pass, seq), sender);
            seq
        };
        let kind = if is_pass { "pass" } else { "serve" };
        self.out.batch(|em| em.request(kind, seq, LINK, props));
        let answer = match (
            is_pass,
            answer.recv_timeout(if is_pass { AT_ONCE } else { PATIENCE }),
        ) {
            (true, Err(RecvTimeoutError::Timeout)) => {
                waiting();
                answer.recv_timeout(CONFIRMING)
            }
            (_, answer) => answer,
        };
        self.lock().all.remove(&(is_pass, seq));
        answer.map_err(|_| Error::NotReady)
    }

    /// What opens a stream. Only in threads, never in the main loop, which would wait for itself.
    /// `waiting` is called if someone first has to confirm this device, which can take minutes.
    pub fn pass(
        &self,
        device: &str,
        feature: &str,
        service: &str,
        waiting: impl FnOnce(),
    ) -> Result<Pass, Error> {
        let answer = self.ask(true, &pass_props(device, feature, service), waiting)?;
        if get(&answer, "error") == Some(UNCONFIRMED) {
            let why = if has(&answer, "passphrase") {
                PASSPHRASE
            } else {
                UNCONFIRMED
            };
            return Err(Error::Failed(why.to_owned()));
        }
        Pass::parse(&answer)
    }

    /// Get all streams of a service in a thread, for as long as this program runs.
    /// Others can open them with one of these features.
    pub fn serve(
        &self,
        service: &'static str,
        features: &'static [&'static str],
        mut f: impl FnMut(Incoming) + Send + 'static,
    ) {
        let peers = self.clone();
        thread::spawn(move || {
            let mut backoff = Backoff::new();
            loop {
                thread::sleep(backoff.next_pause());
                let answer = peers.ask(false, &serve_props(service, features), || ());
                let mut server = match answer.and_then(|props| Server::parse(&props)) {
                    Ok(server) => server,
                    Err(e) => {
                        tracing::debug!("{service} can't be offered to other devices: {e}");
                        continue;
                    }
                };
                backoff.connected();
                while let Some(incoming) = server.next_stream() {
                    f(incoming);
                }
            }
        });
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use byo::ResponseKind;
    use byo_kit::out::test_out;
    use byo_peers::testing::{Daemon, own_peer};
    use std::io::{Read, Write};
    use std::time::Instant;

    /// Answers what is asked, as the orchestrator and `byo-devices` would.
    fn answer(peers: &Peers, daemon: &Daemon, take: &impl Fn() -> String, count: usize) {
        let end = Instant::now() + Duration::from_secs(10);
        let mut answered = 0;
        while answered < count {
            assert!(Instant::now() < end, "nothing was asked");
            for command in byo::parser::parse(&payload(&take())).unwrap() {
                let Command::Request {
                    kind, seq, props, ..
                } = command
                else {
                    continue;
                };
                let service = byo_kit::props::get(&props, "service").unwrap();
                let props = match kind.as_str() {
                    "serve" => daemon.serve(service),
                    _ => daemon.pass(service, &own_peer("Laptop")),
                };
                let answer = Command::Response {
                    kind: ResponseKind::from_wire(kind.as_str()),
                    seq,
                    props,
                    body: None,
                };
                assert!(peers.hear(&answer));
                assert!(!peers.hear(&answer));
                answered += 1;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// The commands without what is around them
    pub fn payload(out: &str) -> String {
        out.replace("\x1b_B", " ").replace("\x1b\\", " ")
    }

    #[test]
    fn a_stream_from_a_thread() {
        let (out, take) = test_out();
        let (peers, daemon) = (Peers::new(out), Daemon::new());
        peers.serve("echo", &["x"], |incoming| {
            let mut stream = incoming.accept().unwrap();
            let mut data = [0; 3];
            stream.read_exact(&mut data).unwrap();
            stream.write_all(&data).unwrap();
        });
        answer(&peers, &daemon, &take, 1);
        let asking = peers.clone();
        let opened = thread::spawn(move || {
            // The other thread may still be on its way to the socket.
            thread::sleep(Duration::from_millis(100));
            let mut stream = asking
                .pass("abc", "x", "echo", || ())
                .unwrap()
                .open()
                .unwrap();
            stream.write_all(b"abc").unwrap();
            let mut data = [0; 3];
            stream.read_exact(&mut data).unwrap();
            data
        });
        answer(&peers, &daemon, &take, 1);
        assert_eq!(&opened.join().unwrap(), b"abc");
    }

    /// Someone takes `pause` to answer the question whether this device may do that.
    fn refused(pause: Duration, answer: &str) -> (Error, bool) {
        let (out, take) = test_out();
        let peers = Peers::new(out);
        let asking = peers.clone();
        let opened = thread::spawn(move || {
            let mut has_waited = false;
            let pass = asking.pass("abc", "shell", "shell", || has_waited = true);
            (pass.unwrap_err(), has_waited)
        });
        let end = Instant::now() + Duration::from_secs(10);
        while !take().contains("?pass 1 devices:link") {
            assert!(Instant::now() < end, "nothing was asked");
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(pause);
        for command in byo::parser::parse(answer).unwrap() {
            assert!(peers.hear(&command));
        }
        opened.join().unwrap()
    }

    #[test]
    fn devices_that_are_not_confirmed() {
        let (error, has_waited) = refused(Duration::ZERO, ".pass 1 error=unconfirmed passphrase");
        assert_eq!((unconfirmed(&error), has_waited), (Some(true), false));
        assert!(!error.can_pass(), "nobody is asked again and again");
        assert!(text_of(&error, "Office").contains("enter the passphrase"));
        let pause = AT_ONCE + Duration::from_millis(300);
        let (error, has_waited) = refused(pause, ".pass 1 error=unconfirmed");
        assert_eq!((unconfirmed(&error), has_waited), (Some(false), true));
        assert!(text_of(&error, "Office").contains("in Devices on “Office”"));
        assert_eq!(unconfirmed(&Error::Denied), None);
        assert_eq!(
            text_of(&Error::Locked, "Office"),
            Error::Locked.text("Office")
        );
    }

    #[test]
    fn ids_of_devices() {
        assert_eq!(device_of("devices:a-B_1"), Some("a-B_1"));
        for wrong in ["", "devices:", "-oProxy", "a b", "a'b", "a%b", "../a"] {
            assert_eq!(device_of(wrong), None, "{wrong}");
        }
        assert!(!is_device(&"a".repeat(65)));
    }
}
