//! `byo-together` has things of a person's other devices here, and the other way around. See `TOGETHER.md`.

use std::io;
use std::process::ExitCode;
use std::sync::mpsc::{RecvTimeoutError, channel, sync_channel};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use byo_kit::out::SharedOut;
use byo_together::cx::Work;
use byo_together::disk::Disk;
use byo_together::service::{Input, Service};
use byo_together::streams::{Streams, explain};
use rustix::time::{ClockId, clock_gettime};

/// What waits for the main loop. Whoever has more waits, too.
const WAITING: usize = 256;

/// Milliseconds that go on while the computer sleeps
fn now() -> u64 {
    // On a Mac, this one does that.
    #[cfg(target_os = "macos")]
    let time = clock_gettime(ClockId::Monotonic);
    #[cfg(not(target_os = "macos"))]
    let time = clock_gettime(ClockId::Boottime);
    time.tv_sec as u64 * 1000 + time.tv_nsec as u64 / 1_000_000
}

fn clock() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |d| d.as_millis() as i64)
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let out = SharedOut::new(io::stdout());
    byo_kit::formats::observe(&out);
    let disk = Disk::ours();
    let saved = match disk.load() {
        Ok(saved) => saved,
        Err(e) => {
            tracing::error!("there is no folder for what has to be kept: {e}");
            return ExitCode::FAILURE;
        }
    };
    let (sender, inputs) = sync_channel(WAITING);
    let (work, works) = channel();
    {
        let sender = sender.clone();
        thread::spawn(move || disk.run(&works, &sender));
    }
    {
        let sender = sender.clone();
        thread::spawn(move || {
            byo_kit::input::read(|commands| drop(sender.send(Input::Here(commands))));
            let _ = sender.send(Input::End);
        });
    }
    #[cfg(target_os = "linux")]
    let may_sleep = {
        let sender = sender.clone();
        byo_together::sleep::start(move || drop(sender.send(Input::Sleep)))
    };
    let mut streams = Streams::new(sender);
    let mut service = Service::new("together", saved);
    let mut input = None;
    loop {
        service.hear(input.take(), now(), clock());
        let commands = service.cx.take_here();
        if !commands.is_empty() {
            out.lock().send(&commands);
        }
        for (link, commands) in service.cx.take_there() {
            streams.send(&link, &commands);
        }
        for one in std::mem::take(&mut service.cx.work) {
            match one {
                Work::Open(link, number, props) => streams.open(link, number, props),
                Work::Close(link, number) => streams.close(&link, number),
                #[cfg(target_os = "linux")]
                Work::MaySleep => drop(may_sleep.send(())),
                other => drop(work.send(other)),
            }
        }
        input = match inputs.recv_timeout(Duration::from_millis(service.rest())) {
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return ExitCode::SUCCESS,
            Ok(input) => {
                if let Input::Closed(link, _, error) = &input {
                    explain(link, error.as_ref());
                }
                Some(input)
            }
            Err(RecvTimeoutError::Timeout) => None,
        };
    }
}
