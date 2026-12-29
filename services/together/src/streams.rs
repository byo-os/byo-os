//! The streams to other devices. Each has a thread that reads and one that writes, so a slow device only holds up itself.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::Shutdown;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, SyncSender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use byo::parser::parse;
use byo::scanner::{Handler, Scanner};
use byo::{Command, Prop};
use byo_peers::{Class, Error, Pass, Stream};

use crate::cx::Link;
use crate::service::Input;

/// What may wait to be sent. A device that takes less than comes for it is gone, or wants to do harm.
const MOST_WAITING: usize = 64 * 1024 * 1024;

/// What a device may say at once. `byo-devices` has the same limits, but there it is the other device that keeps them.
const LARGEST: usize = 4 * 1024 * 1024;
const MOST_COMMANDS: usize = 10_000;

const PATIENCE: Duration = Duration::from_secs(30);

/// The stream, once there is one, and whether nobody wants it any more
#[derive(Default)]
struct Held {
    stream: Option<Stream>,
    is_over: bool,
}

struct One {
    number: u64,
    held: Arc<Mutex<Held>>,
    sender: Sender<Vec<u8>>,
    waiting: Arc<AtomicUsize>,
}

pub struct Streams {
    inputs: SyncSender<Input>,
    all: HashMap<Link, One>,
}

struct Reader<'a> {
    link: &'a Link,
    number: u64,
    inputs: &'a SyncSender<Input>,
    is_over: bool,
}

impl Handler for Reader<'_> {
    fn on_byo(&mut self, payload: &[u8]) {
        if self.is_over {
            return;
        }
        let text = std::str::from_utf8(payload)
            .ok()
            .filter(|p| p.len() <= LARGEST);
        let commands: Option<Vec<Command>> = text.and_then(|p| parse(p).ok());
        let Some(commands) = commands.filter(|c| c.len() <= MOST_COMMANDS) else {
            tracing::warn!("{} says something that makes no sense", self.link.0);
            self.is_over = true;
            return;
        };
        let input = Input::There(self.link.clone(), self.number, commands);
        // This waits if we are busy, and then the other device waits, too.
        self.is_over = self.inputs.send(input).is_err();
    }
}

fn read(mut stream: Stream, mut reader: Reader) {
    let mut scanner = Scanner::new();
    let mut buffer = vec![0; 65536];
    while !reader.is_over {
        match stream.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) => scanner.feed(&buffer[..count], &mut reader),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

fn close(held: &Mutex<Held>) {
    let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
    held.is_over = true;
    if let Some(stream) = held.stream.take() {
        let _ = stream.shutdown(Shutdown::Both);
    }
}

impl Streams {
    pub fn new(inputs: SyncSender<Input>) -> Self {
        Self {
            inputs,
            all: HashMap::new(),
        }
    }

    pub fn open(&mut self, link: Link, number: u64, props: Vec<Prop>) {
        let (sender, commands) = channel::<Vec<u8>>();
        let one = One {
            number,
            held: Arc::default(),
            sender,
            waiting: Arc::default(),
        };
        let (held, waiting) = (one.held.clone(), one.waiting.clone());
        let inputs = self.inputs.clone();
        if let Some(old) = self.all.insert(link.clone(), one) {
            close(&old.held);
        }
        thread::spawn(move || {
            let pass = Pass::parse(&props);
            let open = pass.and_then(|p| p.class(Class::Normal).wait(PATIENCE).open_asking(|| ()));
            let end = |error| drop(inputs.send(Input::Closed(link.clone(), number, error)));
            let (reading, writing) =
                match open.and_then(|s| Ok((s.try_clone()?, s.try_clone()?, s))) {
                    Err(error) => return end(Some(error)),
                    Ok((reading, writing, stream)) => {
                        let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
                        if held.is_over {
                            let _ = stream.shutdown(Shutdown::Both);
                            drop(held);
                            return end(None);
                        }
                        held.stream = Some(stream);
                        (reading, writing)
                    }
                };
            if inputs.send(Input::Opened(link.clone(), number)).is_err() {
                return;
            }
            let of_writer = held.clone();
            thread::spawn(move || {
                let mut writing = writing;
                for data in commands {
                    let is_sent = writing.write_all(&data).and_then(|()| writing.flush());
                    waiting.fetch_sub(data.len(), Ordering::Relaxed);
                    if is_sent.is_err() {
                        break;
                    }
                }
                close(&of_writer);
            });
            let reader = Reader {
                link: &link,
                number,
                inputs: &inputs,
                is_over: false,
            };
            read(reading, reader);
            close(&held);
            end(None);
        });
    }

    pub fn close(&mut self, link: &Link, number: u64) {
        if self.all.get(link).is_some_and(|one| one.number == number)
            && let Some(one) = self.all.remove(link)
        {
            close(&one.held);
        }
    }

    /// Send commands as one batch.
    pub fn send(&mut self, link: &Link, commands: &[u8]) {
        let Some(one) = self.all.get(link) else {
            return;
        };
        let mut data = b"\x1b_B".to_vec();
        data.extend(commands);
        data.extend(b"\n\x1b\\");
        let size = data.len();
        let waiting = one.waiting.fetch_add(size, Ordering::Relaxed) + size;
        if waiting > MOST_WAITING || one.sender.send(data).is_err() {
            // The thread that reads says that it is closed.
            close(&one.held);
        }
    }
}

/// Why nothing can be reached, for the log
pub fn explain(link: &Link, error: Option<&Error>) {
    if let Some(error) = error {
        tracing::info!("no {} with {}: {error}", link.1.name(), link.0);
    }
}
