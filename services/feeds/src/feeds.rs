//! Runs a [`Side`] in a thread of `byo-remote-run`, with a connection for the pictures that is only made once an app has a
//! `buffer`.

use std::io::{self, Read as _};
use std::process::Child;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use byo::{ByteStr, Command, Prop};
use byo_kit::props::has;
use byo_remote_frames::feed::Near;
use byo_remote_frames::ffmpeg::Ffmpeg;
use byo_remote_frames::link::Link;
use byo_remote_frames::messages::{Message as _, wait_for};
use byo_remote_frames::wire::{GREETING, ToNear};

use crate::near::{Batches, Side};

/// So much can wait for the thread, and then whoever has it waits, too.
const WAITING: usize = 64;

/// How long to wait before another connection is made
const PAUSE: Duration = Duration::from_millis(500);
const LONGEST_PAUSE: Duration = Duration::from_secs(30);

/// If a connection was there for so long, the next one is made at once.
const LONG: Duration = Duration::from_secs(10);

/// Writes to the orchestrator.
type Say = Arc<dyn Fn(&[Command]) + Send + Sync>;

/// Starts something whose stdin and stdout are connected to [`serve::join`](crate::serve::join) on the other computer.
type Open = Arc<dyn Fn() -> io::Result<Child> + Send + Sync>;

enum Event {
    App(Vec<Command>),
    Released(ByteStr, Vec<Prop>),
    Greeted(u64),
    Message(u64, ToNear),
    Ended(u64),
    /// The other computer can be reached again.
    Retry,
    /// Something may be decoded.
    Wake,
}

pub struct Feeds {
    say: Say,
    open: Open,
    /// Once there is something to do
    events: OnceLock<SyncSender<Event>>,
}

impl Feeds {
    pub fn new(
        say: impl Fn(&[Command]) + Send + Sync + 'static,
        open: impl Fn() -> io::Result<Child> + Send + Sync + 'static,
    ) -> Self {
        Self {
            say: Arc::new(say),
            open: Arc::new(open),
            events: OnceLock::new(),
        }
    }

    /// Pass on what the app has written, now or in a moment, in the same order. Nothing may have paths or names of memory in it.
    pub fn from_app(&self, commands: Vec<Command>) {
        let has_feed = |c: &Command| match c {
            Command::Upsert { kind, props, .. } => &**kind == "buffer" && has(props, "feed"),
            _ => false,
        };
        let events = match self.events.get() {
            Some(events) => events,
            // Most apps have none.
            None if !commands.iter().any(has_feed) => return (self.say)(&commands),
            None => self.events.get_or_init(|| start(&self.say, &self.open)),
        };
        // The thread never ends.
        let _ = events.send(Event::App(commands));
    }

    /// What the orchestrator says to the app, without what is for us
    pub fn to_app(&self, commands: Vec<Command>) -> Vec<Command> {
        let Some(events) = self.events.get() else {
            return commands;
        };
        let mut rest = Vec::with_capacity(commands.len());
        for command in commands {
            match command {
                Command::Message {
                    kind,
                    target,
                    props,
                    ..
                } if kind.as_str() == "release" => {
                    let _ = events.send(Event::Released(target, props));
                }
                command => rest.push(command),
            }
        }
        rest
    }

    /// There is a connection to the other computer again, so one for the pictures can be made, too.
    pub fn retry(&self) {
        if let Some(events) = self.events.get() {
            let _ = events.send(Event::Retry);
        }
    }
}

fn start(say: &Say, open: &Open) -> SyncSender<Event> {
    let (sender, events) = sync_channel(WAITING);
    let worker = Worker {
        say: say.clone(),
        open: open.clone(),
        sender: sender.clone(),
        began: Instant::now(),
        connection: None,
        number: 0,
        try_at: Some(Instant::now()),
        pause: PAUSE,
    };
    thread::spawn(move || worker.run(&events));
    sender
}

struct Connection {
    child: Child,
    link: Link,
    since: Instant,
    is_greeted: bool,
}

struct Worker {
    say: Say,
    open: Open,
    sender: SyncSender<Event>,
    began: Instant,
    connection: Option<Connection>,
    /// Counts connections, so that nothing of an older one is taken for something of this one.
    number: u64,
    try_at: Option<Instant>,
    pause: Duration,
}

impl Worker {
    fn now(&self) -> u64 {
        // 0 means never in some places.
        self.began.elapsed().as_millis() as u64 + 1_000
    }

    fn say(&self, batches: Batches) {
        for batch in batches {
            (self.say)(&batch);
        }
    }

    fn run(mut self, events: &Receiver<Event>) {
        let sender = self.sender.clone();
        let ffmpeg = Ffmpeg::new(move || {
            // If there is no space, it is awake anyway.
            let _ = sender.try_send(Event::Wake);
        });
        let can_decode = ffmpeg.can_decode();
        let mut side = Side::new(Near::new(Box::new(ffmpeg), can_decode));
        loop {
            if self.try_at.is_some_and(|at| at <= Instant::now()) {
                self.connect();
            }
            let until = self.try_at.map(|at| at.duration_since(Instant::now()));
            let wait = side.wait(self.now()).map(Duration::from_millis);
            let wait = wait.into_iter().chain(until).min();
            let event = events.recv_timeout(wait.unwrap_or(LONGEST_PAUSE));
            match event {
                Ok(event) => self.handle(event, &mut side),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let batches = side.poll(self.now());
            self.say(batches);
            let messages = side.say();
            if let Some(connection) = self.connection.as_ref().filter(|c| c.is_greeted) {
                messages.iter().for_each(|m| connection.link.send(m));
            }
        }
    }

    fn handle(&mut self, event: Event, side: &mut Side) {
        let now = self.now();
        match event {
            Event::App(commands) => self.say(side.from_app(commands, now)),
            Event::Released(target, props) => self.say(side.released(&target, &props, now)),
            Event::Greeted(number) if number == self.number => {
                if let Some(connection) = &mut self.connection {
                    connection.is_greeted = true;
                    connection.link.send(&side.connected());
                }
            }
            Event::Message(number, message) if number == self.number => {
                if let Err(e) = side.hear(message, now) {
                    tracing::warn!("what the other computer sends of a picture is wrong: {e}");
                    self.disconnect(side);
                }
            }
            Event::Ended(number) if number == self.number => self.disconnect(side),
            Event::Retry if self.connection.is_none() => {
                self.try_at = Some(Instant::now());
                self.pause = PAUSE;
            }
            Event::Greeted(_) | Event::Message(..) | Event::Ended(_) => {}
            Event::Retry | Event::Wake => {}
        }
    }

    fn connect(&mut self) {
        self.try_at = None;
        let mut child = match (self.open)() {
            Ok(child) => child,
            Err(e) => {
                tracing::debug!("no connection for pictures: {e}");
                return self.try_later();
            }
        };
        let pipes = (child.stdin.take(), child.stdout.take());
        if let Some(mut stderr) = child.stderr.take() {
            // It would wait if nobody read that.
            thread::spawn(move || {
                let mut buffer = [0; 4096];
                while let Ok(1..) = stderr.read(&mut buffer) {}
            });
        }
        self.number += 1;
        let number = self.number;
        let (Some(stdin), Some(mut stdout)) = pipes else {
            let _ = child.kill();
            let _ = child.wait();
            return self.try_later();
        };
        let sender = self.sender.clone();
        thread::spawn(move || {
            // The shell of the other computer may say something first.
            if wait_for(&mut stdout, GREETING).is_ok() {
                let _ = sender.send(Event::Greeted(number));
                while let Ok(Some(message)) = ToNear::receive(&mut stdout) {
                    if sender.send(Event::Message(number, message)).is_err() {
                        return;
                    }
                }
            }
            let _ = sender.send(Event::Ended(number));
        });
        self.connection = Some(Connection {
            child,
            // If it can't write any more, there is nothing to read either.
            link: Link::new(stdin, || {}),
            since: Instant::now(),
            is_greeted: false,
        });
    }

    fn disconnect(&mut self, side: &mut Side) {
        // Nothing that still comes from it counts.
        self.number += 1;
        side.disconnected();
        let Some(mut connection) = self.connection.take() else {
            return;
        };
        connection.link.close();
        let _ = connection.child.kill();
        let _ = connection.child.wait();
        if connection.is_greeted && connection.since.elapsed() > LONG {
            self.pause = PAUSE;
            self.try_at = Some(Instant::now());
        } else {
            self.try_later();
        }
    }

    fn try_later(&mut self) {
        self.try_at = Some(Instant::now() + self.pause);
        self.pause = (self.pause * 2).min(LONGEST_PAUSE);
    }
}
