//! The program around an app: all that the app says and hears goes through it, and whoever [`join`]s gets the pictures.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{ChildStdin, Command as Program, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use byo::Command;
use byo::scanner::{Handler, Scanner};
use byo_remote_frames::feed::Far;
use byo_remote_frames::ffmpeg::Ffmpeg;
use byo_remote_frames::lanes::Lanes;
use byo_remote_frames::link::Link;
use byo_remote_frames::messages::Message as _;
use byo_remote_frames::wire::{GREETING, ToFar};
use byo_remote_helper::{folder, is_token};

use crate::far::{Reply, Side};
use crate::written;

const WAITING: usize = 64;

/// An app that doesn't read so much doesn't read at all any more.
const KEPT: usize = 32 << 20;

/// What the app has written last may still be on its way when it has ended.
const GOODBYE: Duration = Duration::from_millis(300);

/// What someone says who isn't there any more, and doesn't read
const GREETING_TIME: Duration = Duration::from_secs(5);

fn socket(token: &str) -> io::Result<PathBuf> {
    match is_token(token) {
        true => Ok(folder::private("byo-feeds")?.join(token)),
        false => Err(io::Error::other("this isn't the name of an app")),
    }
}

/// Connect stdin and stdout with the pictures of an app that runs, until either ends.
pub fn join(token: &str) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket(token)?)?;
    let mut to_app = stream.try_clone()?;
    thread::spawn(move || {
        copy(&mut io::stdin(), &mut to_app);
        let _ = to_app.shutdown(Shutdown::Both);
    });
    copy(&mut stream, &mut io::stdout());
    Ok(())
}

/// `io::copy` could wait until there is more to write.
fn copy(from: &mut impl Read, to: &mut impl Write) {
    read(from, |data| {
        to.write_all(data).and_then(|()| to.flush()).is_ok()
    });
}

/// Read until the end, or until `f` has had enough.
fn read(from: &mut impl Read, mut f: impl FnMut(&[u8]) -> bool) {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) if f(&buffer[..count]) => {}
            Ok(_) => return,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

/// Something that was read, in the order in which it was there
enum Part {
    Commands(Vec<Command>),
    /// Images, text, and what can't be parsed
    Raw(Vec<u8>),
}

enum Event {
    FromApp(Part),
    ToApp(Part),
    /// Nobody will say anything to the app any more.
    Over,
    Ended(i32),
    /// Someone wants the pictures.
    Joined(UnixStream),
    Message(u64, ToFar),
    Lost(u64),
    /// Something may be encoded.
    Wake,
}

/// Runs a command, and returns with its status. With `is_wayland`, it is an app for Wayland or X11, which gets a `byo-wayland` of
/// its own.
pub fn far(token: &str, is_wayland: bool, command: &[&str]) -> io::Result<i32> {
    let path = socket(token)?;
    // Nobody else has this name, so it can only be left over.
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    let result = serve(listener, program(token, is_wayland, command)?, is_wayland);
    let _ = std::fs::remove_file(&path);
    result
}

fn program(token: &str, is_wayland: bool, command: &[&str]) -> io::Result<Program> {
    let (name, args) = command
        .split_first()
        .ok_or_else(|| io::Error::other("there is no command"))?;
    if !is_wayland {
        let mut program = Program::new(name);
        program.args(args);
        return Ok(program);
    }
    let mut program = Program::new("byo-wayland");
    program.arg(format!("byo-{}", &token[..12]));
    program.args(["--", name]).args(args);
    if std::env::var_os("XDG_RUNTIME_DIR").is_none_or(|f| f.is_empty()) {
        // Not every server has one for those who come over SSH.
        program.env("XDG_RUNTIME_DIR", folder::private("byo-feeds")?);
    }
    Ok(program)
}

fn serve(listener: UnixListener, mut program: Program, is_wayland: bool) -> io::Result<i32> {
    // It stays in our group of processes, which ends as a whole.
    let mut child = program
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let pipes = (child.stdin.take(), child.stdout.take());
    let (Some(stdin), Some(mut stdout)) = pipes else {
        return Err(io::Error::other("the app has no stdin"));
    };
    let (sender, events) = sync_channel(WAITING);
    {
        let sender = sender.clone();
        thread::spawn(move || parse(&mut stdout, &sender, Event::FromApp));
    }
    {
        let sender = sender.clone();
        thread::spawn(move || {
            parse(&mut io::stdin(), &sender, Event::ToApp);
            let _ = sender.send(Event::Over);
        });
    }
    {
        let sender = sender.clone();
        thread::spawn(move || {
            let status = child.wait().ok().and_then(|s| s.code()).unwrap_or(1);
            thread::sleep(GOODBYE);
            let _ = sender.send(Event::Ended(status));
        });
    }
    {
        let sender = sender.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if sender.send(Event::Joined(stream)).is_err() {
                    return;
                }
            }
        });
    }
    let began = Instant::now();
    let wake = sender.clone();
    let ffmpeg = Ffmpeg::new(move || {
        // If there is no space, it is awake anyway.
        let _ = wake.try_send(Event::Wake);
    });
    ffmpeg.look_for_encoder();
    let server = Server {
        side: Side::new(Far::new(Box::new(ffmpeg)), is_wayland, FIRST_TIME),
        app: Some(Input::new(stdin)),
        viewer: None,
        number: 0,
        began,
        sender,
    };
    server.run(&events)
}

/// 0 means never in some places.
const FIRST_TIME: u64 = 1_000;

/// Find commands in what someone writes.
fn parse(from: &mut impl Read, sender: &SyncSender<Event>, event: fn(Part) -> Event) {
    struct Parts(Vec<Part>);
    impl Handler for Parts {
        fn on_byo(&mut self, payload: &[u8]) {
            let text = std::str::from_utf8(payload).ok();
            self.0
                .push(match text.and_then(|t| byo::parser::parse(t).ok()) {
                    Some(commands) => Part::Commands(commands),
                    None => Part::Raw([&b"\x1b_B"[..], payload, b"\x1b\\"].concat()),
                });
        }

        fn on_kitty_gfx(&mut self, payload: &[u8]) {
            self.0
                .push(Part::Raw([&b"\x1b_G"[..], payload, b"\x1b\\"].concat()));
        }

        fn on_passthrough(&mut self, data: &[u8]) {
            self.0.push(Part::Raw(data.to_vec()));
        }
    }
    let mut scanner = Scanner::new();
    let mut parts = Parts(Vec::new());
    read(from, |data| {
        scanner.feed(data, &mut parts);
        parts.0.drain(..).all(|p| sender.send(event(p)).is_ok())
    });
}

/// The stdin of the app. If it doesn't read right now, nobody else has to wait for that. Otherwise, it could wait for us at the
/// same time.
struct Input {
    data: Sender<Vec<u8>>,
    waiting: Arc<AtomicUsize>,
}

impl Input {
    fn new(mut stdin: ChildStdin) -> Self {
        let (data, all) = mpsc::channel::<Vec<u8>>();
        let waiting = Arc::new(AtomicUsize::new(0));
        let count = waiting.clone();
        thread::spawn(move || {
            for data in all {
                if stdin.write_all(&data).and_then(|()| stdin.flush()).is_err() {
                    return;
                }
                count.fetch_sub(data.len(), Ordering::Relaxed);
            }
        });
        Self { data, waiting }
    }

    /// Returns `false` if the app reads nothing any more.
    fn send(&self, data: Vec<u8>) -> bool {
        if data.is_empty() {
            return true;
        }
        let before = self.waiting.fetch_add(data.len(), Ordering::Relaxed);
        // It is about to end if it has closed its stdin, and we hear about that.
        let _ = self.data.send(data);
        before < KEPT
    }
}

struct Viewer {
    stream: UnixStream,
    lanes: Lanes,
}

struct Server {
    side: Side,
    /// `None` once it should end
    app: Option<Input>,
    viewer: Option<Viewer>,
    /// Counts viewers
    number: u64,
    began: Instant,
    sender: SyncSender<Event>,
}

impl Server {
    fn now(&self) -> u64 {
        self.began.elapsed().as_millis() as u64 + FIRST_TIME
    }

    fn run(mut self, events: &Receiver<Event>) -> io::Result<i32> {
        loop {
            let wait = self.side.wait(self.now());
            let wait = wait.map_or(Duration::from_secs(60), Duration::from_millis);
            match events.recv_timeout(wait) {
                Ok(Event::Ended(status)) => return Ok(status),
                Ok(event) => self.handle(event)?,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(0),
            }
            let reply = self.side.tick(self.now());
            self.reply(reply)?;
            if self.side.is_over(self.now()) {
                // Without its stdin, it ends by itself.
                self.app = None;
            }
        }
    }

    fn handle(&mut self, event: Event) -> io::Result<()> {
        let now = self.now();
        match event {
            Event::FromApp(Part::Commands(commands)) => {
                let reply = self.side.from_app(commands, now);
                self.reply(reply)?;
            }
            Event::FromApp(Part::Raw(data)) => say(&data)?,
            Event::ToApp(Part::Commands(commands)) => {
                let commands = self.side.to_app(commands);
                self.tell_app(written(&commands))?;
            }
            Event::ToApp(Part::Raw(data)) => self.tell_app(data)?,
            Event::Over => self.app = None,
            Event::Joined(stream) => {
                if let Err(e) = self.join(stream) {
                    tracing::warn!("nobody gets the pictures: {e}");
                }
            }
            Event::Message(number, message) if number == self.number => {
                if let Err(e) = self.side.hear(message, now) {
                    tracing::warn!("what was said about the pictures is wrong: {e}");
                    self.leave();
                }
            }
            Event::Lost(number) if number == self.number => self.leave(),
            Event::Message(..) | Event::Lost(_) | Event::Wake | Event::Ended(_) => {}
        }
        Ok(())
    }

    fn reply(&mut self, reply: Reply) -> io::Result<()> {
        if let Some(viewer) = &mut self.viewer {
            viewer.lanes.send(reply.out);
        }
        say(&written(&reply.on))?;
        self.tell_app(written(&reply.back))
    }

    /// The error is that it doesn't listen.
    fn tell_app(&mut self, data: Vec<u8>) -> io::Result<()> {
        match self.app.as_ref().is_none_or(|app| app.send(data)) {
            true => Ok(()),
            false => Err(io::Error::other("the app doesn't read what it is told")),
        }
    }

    /// Someone wants the pictures. Whoever had them before doesn't get them any more.
    fn join(&mut self, mut stream: UnixStream) -> io::Result<()> {
        self.leave();
        stream.set_write_timeout(Some(GREETING_TIME))?;
        stream.write_all(GREETING)?;
        stream.set_write_timeout(None)?;
        let (mut from, to) = (stream.try_clone()?, stream.try_clone()?);
        let (number, sender) = (self.number, self.sender.clone());
        thread::spawn(move || {
            while let Ok(Some(message)) = ToFar::receive(&mut from) {
                if sender.send(Event::Message(number, message)).is_err() {
                    return;
                }
            }
            let _ = sender.send(Event::Lost(number));
        });
        let ended = stream.try_clone()?;
        let lanes = Lanes::One(Link::new(to, move || {
            // So the thread that reads ends, too.
            let _ = ended.shutdown(Shutdown::Both);
        }));
        self.viewer = Some(Viewer { stream, lanes });
        self.side.connected();
        Ok(())
    }

    fn leave(&mut self) {
        // Nothing that still comes from there counts.
        self.number += 1;
        self.side.disconnected();
        if let Some(mut viewer) = self.viewer.take() {
            let _ = viewer.stream.shutdown(Shutdown::Both);
            viewer.lanes.close();
        }
    }
}

/// Write to whoever shows the app. The error is that there is nobody any more.
fn say(data: &[u8]) -> io::Result<()> {
    if data.is_empty() {
        return Ok(());
    }
    let mut out = io::stdout().lock();
    out.write_all(data)?;
    out.flush()
}
