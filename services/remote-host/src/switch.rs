//! The compositor of a session, as far as the orchestrator knows. In fact, it passes everything on to one that draws: that of whoever
//! is connected, or one here, if they can only show pictures. If nobody is there, nothing is drawn at all. See `REMOTE-OBJECTS.md`.

use std::collections::VecDeque;
use std::io::{self, Read, Write as _};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use byo_remote_frames::ffmpeg::Ffmpeg;
use byo_remote_frames::link::Link;
use byo_remote_frames::messages::{Message as _, ToViewer};
use byo_remote_objects::far::{Far, Reply};
use byo_remote_objects::keeper::Keeper;
use byo_remote_objects::near;
use byo_remote_objects::parts::{Part, Reader, written};
use byo_remote_objects::wire::{Raw, ToFar};

use crate::places;

/// How long it takes until the other process of ours has started, at most
const STARTING: Duration = Duration::from_secs(20);

/// If the compositor here ends more often than that within a minute, there is no point in going on.
const MOST_CRASHES: usize = 5;

/// What whoever is connected wants to have
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wants {
    Pictures,
    Objects,
}

impl Wants {
    fn byte(self) -> u8 {
        match self {
            Self::Pictures => b'p',
            Self::Objects => b'o',
        }
    }

    fn read(stream: &mut UnixStream) -> io::Result<Self> {
        let mut byte = [0];
        stream.read_exact(&mut byte)?;
        match byte[0] {
            b'p' => Ok(Self::Pictures),
            b'o' => Ok(Self::Objects),
            _ => Err(io::Error::other("it doesn't say what it wants")),
        }
    }
}

/// The connection of a viewer to the compositor of the session. It draws for them until this is dropped.
pub struct Relay(Sender<Raw>);

impl Relay {
    /// If objects can't be shown any more, the link is closed.
    pub fn start(folder: PathBuf, wants: Wants, link: Link) -> Self {
        let (sender, messages) = mpsc::channel();
        thread::spawn(move || {
            if let Err(e) = relay(&folder, wants, &link, &messages) {
                tracing::error!("there is no compositor for the session: {e}");
                link.close();
            }
        });
        Self(sender)
    }

    /// Something that the compositor of the viewer has said
    pub fn pass(&self, data: Vec<u8>) {
        let _ = self.0.send(Raw(data));
    }
}

fn relay(
    folder: &std::path::Path,
    wants: Wants,
    link: &Link,
    messages: &Receiver<Raw>,
) -> io::Result<()> {
    let end = Instant::now() + STARTING;
    let mut stream = loop {
        match UnixStream::connect(places::compositor(folder)) {
            Ok(stream) => break stream,
            Err(e) if Instant::now() > end => return Err(e),
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    };
    stream.write_all(&[wants.byte()])?;
    let mut reader = stream.try_clone()?;
    let link = link.clone();
    thread::spawn(move || {
        while let Ok(Some(raw)) = Raw::receive(&mut reader) {
            let can_wait = raw.can_wait();
            let message = ToViewer::Objects(raw.0);
            match can_wait {
                true => link.send_later(&message),
                false => link.send(&message),
            }
        }
        // It ends with the viewer, or for them.
        link.close();
    });
    for raw in messages {
        stream.write_all(&raw.to_bytes())?;
    }
    stream.shutdown(Shutdown::Both)
}

// -- The process -------------------------------------------------------------------------

enum Event {
    FromOrchestrator(Vec<Part>),
    Connected(UnixStream, Wants),
    /// These have the number of the connection or the compositor.
    Said(u64, Raw),
    Gone(u64),
    Drawn(u64, Vec<Part>),
    Ended(u64),
    /// Something may be encoded.
    Wake,
    /// The orchestrator has ended.
    End,
}

/// What draws now
enum Face {
    Nobody,
    Here(Local),
    There(Link, Box<Far>),
}

struct Local {
    child: Child,
    input: Sender<Vec<u8>>,
}

impl Drop for Local {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Switch {
    events: Sender<Event>,
    keeper: Keeper,
    face: Face,
    /// The number of the connection now, and what it wants
    viewer: Option<(u64, UnixStream)>,
    /// The number of the compositor here
    local: u64,
    next: u64,
    began: Instant,
    crashes: VecDeque<Instant>,
}

pub fn run() -> io::Result<()> {
    let folder = places::folder()?;
    let listener = places::listen(&places::compositor(&folder))?;
    let (events, received) = mpsc::channel();
    let connected = events.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(mut stream) => {
                    let connected = connected.clone();
                    thread::spawn(move || match Wants::read(&mut stream) {
                        Ok(wants) => drop(connected.send(Event::Connected(stream, wants))),
                        Err(e) => tracing::warn!("someone has connected for nothing: {e}"),
                    });
                }
                Err(e) => {
                    tracing::warn!("nobody can connect: {e}");
                    thread::sleep(Duration::from_secs(1));
                }
            }
        }
    });
    read(
        io::stdin(),
        events.clone(),
        Event::FromOrchestrator,
        Event::End,
    );
    let mut switch = Switch {
        events,
        keeper: Keeper::default(),
        face: Face::Nobody,
        viewer: None,
        local: 0,
        next: 0,
        began: Instant::now(),
        crashes: VecDeque::new(),
    };
    let result = switch.run(&received);
    let _ = std::fs::remove_file(places::compositor(&folder));
    result
}

/// Read in a thread until it ends.
fn read(
    mut input: impl Read + Send + 'static,
    events: Sender<Event>,
    event: impl Fn(Vec<Part>) -> Event + Send + 'static,
    end: Event,
) {
    thread::spawn(move || {
        let mut reader = Reader::default();
        let mut buffer = vec![0; 1 << 16];
        loop {
            match input.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    let parts = reader.read(&buffer[..count]);
                    if !parts.is_empty() && events.send(event(parts)).is_err() {
                        return;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = events.send(end);
    });
}

impl Switch {
    fn now(&self) -> u64 {
        // 0 means never in some places.
        self.began.elapsed().as_millis() as u64 + 1_000
    }

    fn run(&mut self, events: &Receiver<Event>) -> io::Result<()> {
        loop {
            let wait = match &self.face {
                Face::There(_, far) => far.wait(self.now()),
                _ => None,
            };
            let wait = Duration::from_millis(wait.unwrap_or(60_000));
            match events.recv_timeout(wait) {
                Ok(Event::End) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Ok(event) => self.event(event)?,
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = self.now();
            if let Face::There(_, far) = &mut self.face {
                let reply = far.tick(now);
                self.reply(reply)?;
            }
        }
    }

    fn event(&mut self, event: Event) -> io::Result<()> {
        let now = self.now();
        match event {
            Event::FromOrchestrator(parts) => {
                let reply = self.keeper.from_orchestrator(parts);
                say(&reply.back)?;
                self.draw(reply.on)
            }
            Event::Connected(stream, wants) => self.connected(stream, wants),
            Event::Said(number, raw) if self.is_viewer(number) => {
                let Face::There(_, far) = &mut self.face else {
                    return Ok(());
                };
                let message = byo_remote_objects::wire::unwrap::<ToFar>(&raw.0);
                match message.and_then(|m| far.hear(m, now)) {
                    Ok(reply) => self.reply(reply),
                    Err(e) => {
                        tracing::error!("what the other compositor says makes no sense: {e}");
                        self.leave()
                    }
                }
            }
            Event::Gone(number) if self.is_viewer(number) => self.leave(),
            Event::Drawn(number, parts) if number == self.local => {
                let parts = self.keeper.from_compositor(parts);
                say(&parts)
            }
            Event::Ended(number) if number == self.local => self.crashed(),
            _ => Ok(()),
        }
    }

    fn is_viewer(&self, number: u64) -> bool {
        self.viewer.as_ref().is_some_and(|(n, _)| *n == number)
    }

    /// Give something to the compositor.
    fn draw(&mut self, parts: Vec<Part>) -> io::Result<()> {
        if parts.is_empty() {
            return Ok(());
        }
        let now = self.now();
        match &mut self.face {
            Face::Nobody => Ok(()),
            Face::Here(local) => {
                // If it has ended, that is heard as well.
                let _ = local.input.send(written(&parts));
                Ok(())
            }
            Face::There(_, far) => {
                let reply = far.from_orchestrator(parts, now);
                self.reply(reply)
            }
        }
    }

    fn reply(&mut self, reply: Reply) -> io::Result<()> {
        if let Face::There(link, _) = &self.face {
            reply.near.iter().for_each(|m| link.send(m));
            reply.later.iter().for_each(|m| link.send_later(m));
        }
        let parts = self.keeper.from_compositor(reply.back);
        say(&parts)
    }

    /// Whoever comes later has it.
    fn connected(&mut self, stream: UnixStream, wants: Wants) -> io::Result<()> {
        self.leave()?;
        self.next += 1;
        let number = self.next;
        let (mut reader, writer) = match stream
            .try_clone()
            .and_then(|a| Ok((a, stream.try_clone()?)))
        {
            Ok(streams) => streams,
            Err(e) => {
                tracing::error!("can't use a connection: {e}");
                return Ok(());
            }
        };
        self.viewer = Some((number, stream));
        let events = self.events.clone();
        thread::spawn(move || {
            while let Ok(Some(raw)) = Raw::receive(&mut reader) {
                if events.send(Event::Said(number, raw)).is_err() {
                    return;
                }
            }
            let _ = events.send(Event::Gone(number));
        });
        match wants {
            Wants::Pictures => self.start_here(),
            Wants::Objects => {
                let events = self.events.clone();
                let ffmpeg = Ffmpeg::new(move || drop(events.send(Event::Wake)));
                ffmpeg.look_for_encoder();
                let far = Far::new(Box::new(ffmpeg), self.now());
                self.face = Face::There(Link::new(writer, || ()), Box::new(far));
                say(&self.keeper.enter())
            }
        }
    }

    fn start_here(&mut self) -> io::Result<()> {
        let program =
            near::compositor().ok_or_else(|| io::Error::other("there is no compositor"))?;
        let mut child = Command::new(program)
            .arg("--headless")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("the compositor has no stdin"));
        };
        self.next += 1;
        let number = self.next;
        self.local = number;
        read(
            stdout,
            self.events.clone(),
            move |parts| Event::Drawn(number, parts),
            Event::Ended(number),
        );
        let (input, all) = mpsc::channel::<Vec<u8>>();
        thread::spawn(move || {
            for data in all {
                if stdin.write_all(&data).and_then(|()| stdin.flush()).is_err() {
                    return;
                }
            }
        });
        self.face = Face::Here(Local { child, input });
        say(&self.keeper.enter())
    }

    fn crashed(&mut self) -> io::Result<()> {
        self.stop()?;
        let now = Instant::now();
        self.crashes.push_back(now);
        let is_old = |at: &mut Instant| now.duration_since(*at) > Duration::from_secs(60);
        while self.crashes.pop_front_if(is_old).is_some() {}
        if self.crashes.len() > MOST_CRASHES {
            return Err(io::Error::other("the compositor ends again and again"));
        }
        tracing::error!("the compositor has ended, and starts again");
        self.start_here()
    }

    /// Nobody draws any more.
    fn stop(&mut self) -> io::Result<()> {
        self.local = 0;
        if let Face::There(link, _) = std::mem::replace(&mut self.face, Face::Nobody) {
            link.close();
        }
        say(&self.keeper.leave())
    }

    fn leave(&mut self) -> io::Result<()> {
        if let Some((_, stream)) = self.viewer.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        self.stop()
    }
}

fn say(parts: &[Part]) -> io::Result<()> {
    if parts.is_empty() {
        return Ok(());
    }
    let mut out = io::stdout().lock();
    out.write_all(&written(parts))?;
    out.flush()
}
