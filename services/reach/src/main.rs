//! Runs the service, see `REACH.md`.

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant, SystemTime};

use byo::Command;
use byo_kit::out::SharedOut;
use byo_reach::outside::Real;
use byo_reach::peers::News;
use byo_reach::service::Service;
use byo_reach::sound::run::{self, Event};

/// More than that has to wait at the sockets.
const MOST_WAITING: usize = 1024;

/// Look at the clocks at least that often, to notice that the computer has slept.
const LONGEST: Duration = Duration::from_secs(5);
const SLEPT: Duration = Duration::from_secs(2);

enum Input {
    Commands(Vec<Command>),
    News(News),
    Sound(Event),
    /// The orchestrator has ended.
    End,
}

/// One of the clocks goes on while the computer sleeps, and the other one doesn't.
struct Clocks {
    wall: SystemTime,
    own: Instant,
}

impl Clocks {
    fn now() -> Self {
        Self {
            wall: SystemTime::now(),
            own: Instant::now(),
        }
    }

    /// Whether it has slept since the last time
    fn has_slept(&mut self) -> bool {
        let before = std::mem::replace(self, Self::now());
        let wall = self.wall.duration_since(before.wall).unwrap_or_default();
        wall > self.own.duration_since(before.own) + SLEPT
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_max_level(tracing::Level::INFO)
        .init();
    let (sender, inputs) = sync_channel(MOST_WAITING);
    let (news, sound, commands) = (sender.clone(), sender.clone(), sender);
    let outside = Real {
        news: Arc::new(move |n| drop(news.send(Input::News(n)))),
        sound: Arc::new(move |e| drop(sound.send(Input::Sound(e)))),
    };
    let start = Instant::now();
    let now = || start.elapsed().as_millis() as u64;
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "reach".into());
    let out = SharedOut::new(io::stdout());
    byo_kit::formats::observe(&out);
    let mut service = Service::new(out, &client, Box::new(outside), now());
    std::thread::spawn(move || {
        byo_kit::input::read(|c| drop(commands.send(Input::Commands(c))));
        let _ = commands.send(Input::End);
    });
    let mut clocks = Clocks::now();
    service.tick(now());
    loop {
        let next = service.next().map(|next| next.saturating_sub(now()));
        let wait = next.map_or(LONGEST, |ms| Duration::from_millis(ms).min(LONGEST));
        let input = inputs.recv_timeout(wait);
        if clocks.has_slept() {
            service.woke(now());
        }
        match input {
            Ok(Input::Commands(commands)) => service.commands(&commands, now()),
            Ok(Input::News(news)) => service.news(news, now()),
            Ok(Input::Sound(event)) => service.sound(event, now()),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => service.tick(now()),
        }
    }
    service.end(now());
    drop(service);
    // The threads could wait for us to take what they have.
    std::thread::spawn(move || inputs.iter().for_each(drop));
    run::finish();
}
