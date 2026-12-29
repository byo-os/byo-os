//! Streams to and from other devices. This is all that knows `byo-peers`. Threads ask for them, while the main loop is the only
//! one that hears the answers.

use std::os::unix::net::UnixStream;
use std::time::Duration;

use byo::{Command, Prop};
use byo_kit::out::SharedOut;
use byo_peers::{Asker, Class, Incoming, LINK, Limits};
use serde_json::Value;

pub use byo_peers::Error;

pub const SERVICE: &str = "store";
const FEATURE: &str = "store";

/// restic has up to 16 for one backup, see [`crate::door`].
const LIMITS: Limits = Limits { each: 24, all: 128 };

/// How long to try to reach a device each time
const WAIT: Duration = Duration::from_secs(30);

pub fn is_device(id: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    (1..=64).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(is_fine)
}

#[derive(Clone)]
pub struct Link(Asker);

impl Link {
    pub fn new(out: SharedOut) -> Self {
        Self(Asker::new(move |kind, seq, to, props| {
            out.batch(|em| em.request(kind, seq, to, props));
        }))
    }

    /// Returns whether it was an answer for one of the threads.
    pub fn hear(&self, command: &Command) -> bool {
        self.0.hear(command)
    }

    /// Open a stream to the store of another device. Only in threads, as the main loop would wait for itself.
    pub fn open(
        &self,
        device: &str,
        args: Value,
        asking: impl FnOnce(),
    ) -> Result<UnixStream, Error> {
        let pass = self.0.pass(device, FEATURE, SERVICE)?;
        let pass = pass.class(Class::Bulk).args(args).wait(WAIT);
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
        let props = self.0.ask(kind, LINK, &props).ok()?;
        byo_kit::props::get(&props, answer).map(str::to_owned)
    }

    /// Get all streams of others that want to store something here, for as long as this program runs. `f` has to stay for as long as
    /// its stream is used.
    pub fn serve(&self, f: impl Fn(Incoming) + Send + Sync + 'static) {
        self.0.serve(SERVICE, &[FEATURE], LIMITS, f);
    }
}

#[cfg(test)]
pub mod tests {
    use std::io::{Read as _, Write as _};
    use std::sync::Arc;
    use std::thread;
    use std::time::Instant;

    use byo_kit::out::test_out;
    use byo_peers::testing::{Daemon, own_peer};

    use super::*;

    #[test]
    fn a_stream_from_a_thread() {
        let daemon = Arc::new(Daemon::new());
        let mut laptop = own_peer("Laptop");
        laptop.feature = FEATURE.into();
        let link = Link(daemon.asker(laptop));
        link.serve(|incoming| {
            assert_eq!(incoming.args()["want"], "files");
            incoming.accept().unwrap().write_all(b"abc").unwrap();
        });
        let end = Instant::now() + Duration::from_secs(10);
        let mut stream = loop {
            // The other thread may still be on its way to the socket.
            match link.open("abc", serde_json::json!({ "want": "files" }), || {}) {
                Ok(stream) => break stream,
                Err(e) => assert!(Instant::now() < end, "{e}"),
            }
            thread::sleep(Duration::from_millis(10));
        };
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        assert_eq!(text, "abc");
        assert!(is_device("a-B_1") && !is_device("-a") && !is_device("a/b"));
    }

    #[test]
    fn what_is_asked() {
        let (out, take) = test_out();
        let link = Link::new(out);
        let asking = link.clone();
        let sealed = thread::spawn(move || asking.seal("secret"));
        let end = Instant::now() + Duration::from_secs(10);
        while !take().contains("?seal 1 devices:link purpose=backup text=secret") {
            assert!(Instant::now() < end, "nothing was asked");
            thread::sleep(Duration::from_millis(5));
        }
        let answer = byo::parser::parse(".seal 1 sealed=\"eA==\"").unwrap();
        assert!(link.hear(&answer[0]) && !link.hear(&answer[0]));
        assert_eq!(sealed.join().unwrap().as_deref(), Some("eA=="));
    }
}
