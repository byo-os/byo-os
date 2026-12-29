//! Keeps messages, and brings them to the devices of whoever they are for. See `MESSAGES.md`.

use std::io;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use byo_kit::out::SharedOut;
use byo_messages::core::{self, Core};
use byo_messages::desk::{Desk, Input};
use byo_messages::door::serve;
use byo_messages::store::Store;
use byo_messages::wire::{Answer, Packet};

/// Others are told about what comes by itself this often at most.
const PACE: Duration = Duration::from_millis(100);
/// How long a stream waits for its answer
const PATIENCE: Duration = Duration::from_secs(60);

fn now() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |n| n.as_millis() as i64)
}

fn open(folder: &Path) -> Result<Store, Box<dyn std::error::Error>> {
    byo_kit::folders::keep_private(folder)?;
    let path = folder.join("messages.db");
    // SQLite would make it with the usual rights, and gives those of it to the files next to it.
    let mut file = std::fs::OpenOptions::new();
    file.create(true).append(true).mode(0o600).open(&path)?;
    Ok(Store::open(&path)?)
}

/// Bring packets to the main loop, and wait for what it says.
fn taker(input: Sender<Input>) -> impl Fn(core::Sender, Packet) -> Option<Answer> + Send + Sync {
    let input = Mutex::new(input);
    move |from, packet| {
        let (sender, answer) = channel();
        let input = input.lock().ok()?.clone();
        input.send(Input::Packet(from, packet, sender)).ok()?;
        answer.recv_timeout(PATIENCE).ok()
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let folder = byo_kit::folders::data().join("byo-os/messages");
    let store = match open(&folder) {
        Ok(store) => store,
        Err(e) => {
            // Without it, messages would be lost, or sent twice.
            tracing::error!("the messages in {} can't be opened: {e}", folder.display());
            std::process::exit(1);
        }
    };
    let (sender, inputs) = mpsc::channel();
    let out = SharedOut::new(io::stdout());
    let (mut desk, asker) = Desk::with_threads(out, Core::new(store), sender.clone());
    desk.start(now());
    serve(&asker, Arc::new(taker(sender.clone())));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    loop {
        let wait = Duration::from_millis(desk.tick(now()).unsigned_abs());
        desk.tell(now());
        let started = Instant::now();
        let mut input = inputs.recv_timeout(wait);
        loop {
            match input {
                Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(input) => desk.take(input, now()),
                Err(RecvTimeoutError::Timeout) => break,
            }
            // More that has come meanwhile is told together with it.
            input = match started.elapsed() < PACE {
                true => inputs.recv_timeout(Duration::from_millis(5)),
                false => Err(RecvTimeoutError::Timeout),
            };
        }
    }
}
