//! Keeps the backups of one person's devices in a folder, and nothing else. See “The store” in `BACKUP.md`.
//!
//! `byo-store <folder> <socket> <bytes>` is started by `byo-backup`, which checks who a stream is from. The first line of each
//! connection says that, as JSON. What people decide comes over stdin, a line for each, and how it is goes to stdout.

use std::collections::HashMap;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

use byo_backup::hosting::{Order, Said};
use byo_backup::store::serve::serve;
use byo_backup::store::shelf::{Shelf, Who, space};

/// restic uses five at once.
const MOST_OF_ONE: usize = 8;
const MOST: usize = 32;

/// Whoever says nothing for so long has gone.
const SILENCE: Duration = Duration::from_secs(300);

const MINUTE: Duration = Duration::from_secs(60);
const LONGEST_LINE: u64 = 4096;

fn now() -> u64 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.map_or(0, |n| n.as_secs())
}

fn say(said: &Said) {
    let Ok(text) = serde_json::to_string(said) else {
        return;
    };
    let mut out = io::stdout().lock();
    if writeln!(out, "{text}").and_then(|()| out.flush()).is_err() {
        // Nobody is there any more.
        std::process::exit(0);
    }
}

fn report(shelf: &Shelf) {
    let (used, quota) = shelf.usage();
    say(&Said::Status {
        used,
        quota,
        devices: shelf.reports(),
    });
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let words: Vec<_> = std::env::args_os().skip(1).collect();
    let [folder, socket, quota] = &words[..] else {
        eprintln!("byo-store <folder> <socket> <bytes>");
        return ExitCode::FAILURE;
    };
    let Some(quota) = quota.to_str().and_then(|q| q.parse().ok()) else {
        eprintln!("the last argument has to be a number of bytes");
        return ExitCode::FAILURE;
    };
    let shelf = Shelf::open(&PathBuf::from(folder), quota, now(), Box::new(space));
    let shelf = match shelf {
        Ok(shelf) => Arc::new(shelf),
        Err(e) => {
            tracing::error!("can't use {}: {e}", folder.display());
            return ExitCode::FAILURE;
        }
    };
    let socket = PathBuf::from(socket);
    // One that was left by a crash
    let _ = std::fs::remove_file(&socket);
    let listener = match UnixListener::bind(&socket) {
        Ok(listener) => listener,
        Err(e) => {
            tracing::error!("can't listen at {}: {e}", socket.display());
            return ExitCode::FAILURE;
        }
    };
    report(&shelf);
    {
        let shelf = shelf.clone();
        thread::spawn(move || accept(&shelf, &listener));
    }
    {
        let shelf = shelf.clone();
        thread::spawn(move || {
            // Also right after the start, as a computer may never be on for a whole day.
            loop {
                let is_new = shelf.look(now());
                if is_new {
                    shelf.scrub(&AtomicBool::new(false), thread::sleep);
                }
                report(&shelf);
                thread::sleep(MINUTE);
            }
        });
    }
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let order: Order = match serde_json::from_str(&line) {
            Ok(order) => order,
            Err(e) => {
                tracing::warn!("can't read an order: {e}");
                continue;
            }
        };
        let result = match order {
            Order::Quota { bytes } => {
                shelf.set_quota(bytes);
                Ok(())
            }
            Order::Undo { device, day } => shelf.undo(&device, day).map(drop),
            Order::Forget { device } => shelf.forget(&device),
        };
        if let Err(e) = result {
            tracing::error!("can't do that: {e}");
            say(&Said::Failed {
                message: e.to_string(),
            });
        }
        report(&shelf);
    }
    // Whoever has started this has ended.
    let _ = std::fs::remove_file(&socket);
    ExitCode::SUCCESS
}

type Counts = Arc<Mutex<HashMap<String, usize>>>;

fn accept(shelf: &Arc<Shelf>, listener: &UnixListener) {
    let counts = Counts::default();
    let count = Arc::new(Mutex::new(0_usize));
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        {
            let mut count = count.lock().expect("nobody panics with it");
            if *count >= MOST {
                continue;
            }
            *count += 1;
        }
        let (shelf, counts, count) = (shelf.clone(), counts.clone(), count.clone());
        thread::spawn(move || {
            if let Err(e) = talk(&shelf, &counts, stream) {
                tracing::debug!("a connection has ended: {e}");
            }
            *count.lock().expect("nobody panics with it") -= 1;
        });
    }
}

fn talk(shelf: &Shelf, counts: &Counts, mut stream: UnixStream) -> io::Result<()> {
    stream.set_read_timeout(Some(SILENCE))?;
    stream.set_write_timeout(Some(SILENCE))?;
    let who = first_line(&mut stream)?;
    let lock = || counts.lock().expect("nobody panics with it");
    {
        let mut counts = lock();
        let count = counts.entry(who.device.clone()).or_default();
        if *count >= MOST_OF_ONE {
            return Ok(());
        }
        *count += 1;
    }
    let result = serve(shelf, &who, stream);
    let mut counts = lock();
    if let Some(count) = counts.get_mut(&who.device) {
        *count = count.saturating_sub(1);
        if *count == 0 {
            counts.remove(&who.device);
        }
    }
    let is_done = !counts.contains_key(&who.device);
    drop(counts);
    // Nobody should read that there are no backups just after the first one.
    if is_done {
        report(shelf);
    }
    result
}

/// Read byte by byte, as what comes after it belongs to someone else.
fn first_line(stream: &mut UnixStream) -> io::Result<Who> {
    let mut line = Vec::new();
    let mut reader = BufReader::with_capacity(1, stream.take(LONGEST_LINE));
    reader.read_until(b'\n', &mut line)?;
    serde_json::from_slice(&line).map_err(io::Error::from)
}
