//! Running programs, here or on another computer, for something that takes long: someone can stop it, and can read later what
//! they have written.

use std::cell::RefCell;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use byo_remote_helper::system;

use crate::target::Target;
use byo_kit::tr;

/// How much of what programs write is kept. The end says more about what went wrong than the beginning.
const KEPT: usize = 64 * 1024;

/// How often to see whether it should stop
const BEAT: Duration = Duration::from_millis(100);

/// Something that a program has started may still have its output open after it has ended.
const REST: Duration = Duration::from_secs(1);

/// What it is at now
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Looking,
    /// How many bytes of the helper are there, and how many it has
    Copying(u64, u64),
    /// Rust gets what it needs for another system.
    Adding(&'static Target),
    Building(&'static Target),
    BuildingThere,
}

impl Step {
    /// For people
    pub fn text(self) -> String {
        match self {
            Self::Looking => tr!("Preparing…").into(),
            Self::Copying(..) => tr!("Copying…").into(),
            Self::Adding(target) => {
                tr!(
                    "Downloading the Rust target for {system}…",
                    system = target.shown()
                )
            }
            Self::Building(target) => tr!("Building for {system}…", system = target.shown()),
            Self::BuildingThere => tr!("Building on the other computer…").into(),
        }
    }

    /// It always takes long.
    pub fn is_long(self) -> bool {
        !matches!(self, Self::Looking | Self::Copying(..))
    }
}

/// Set once someone has had enough
#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn set(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Something that only people may decide
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Whether `rustup` may get what Rust needs for this system
    AddTarget(&'static Target),
    /// Whether to build it on the other computer, and why not here
    BuildThere(String),
}

/// Why it doesn't go on
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    Stopped,
    Ask(Ask),
    /// For people
    Failed(String),
}

/// What a program gets as its input
pub enum Input {
    Nothing,
    /// All of this. How far that is is told as [`Step::Copying`].
    Data(Vec<u8>),
    /// Nothing, but it stays open until the program ends, or someone stops it.
    Open,
}

/// How a program has ended, and what it has written to stdout
#[derive(Debug, PartialEq)]
pub struct Said {
    pub code: Option<i32>,
    pub text: String,
}

impl Said {
    pub fn is_fine(&self) -> bool {
        self.code == Some(0)
    }
}

enum News {
    Out(Vec<u8>),
    Error(Vec<u8>),
    Wrote(u64),
}

pub struct Work<'a> {
    pub stop: Stop,
    tell: &'a dyn Fn(Step),
    log: RefCell<Vec<u8>>,
}

impl<'a> Work<'a> {
    pub fn new(stop: Stop, tell: &'a dyn Fn(Step)) -> Self {
        Self {
            stop,
            tell,
            log: RefCell::default(),
        }
    }

    pub fn step(&self, step: Step) {
        (self.tell)(step);
    }

    /// A line of our own between those of programs
    pub fn note(&self, line: &str) {
        self.keep(format!("{line}\n").as_bytes());
    }

    fn keep(&self, data: &[u8]) {
        let mut log = self.log.borrow_mut();
        log.extend_from_slice(data);
        let more = log.len().saturating_sub(KEPT);
        log.drain(..more);
    }

    /// What was written until now, without anything that only means something to a terminal
    pub fn log(&self) -> String {
        let log = String::from_utf8_lossy(&self.log.borrow()).into_owned();
        byo_kit::out::clean(&log, KEPT)
    }

    /// Run something until it ends. It is ended if someone stops the work, or if it takes longer than `limit`.
    pub fn run(&self, command: Command, input: Input, limit: Duration) -> Result<Said, End> {
        match self.stop.is_set() {
            true => Err(End::Stopped),
            false => self.follow(command, input, limit, true),
        }
    }

    /// The same for what has to be done although someone has stopped the rest
    pub fn clean_up(&self, command: Command) {
        let _ = self.follow(command, Input::Nothing, Duration::from_secs(20), false);
    }

    fn follow(
        &self,
        mut command: Command,
        input: Input,
        limit: Duration,
        can_stop: bool,
    ) -> Result<Said, End> {
        let child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // All that it starts ends with it.
            .process_group(0)
            .spawn();
        let mut child = child.map_err(|e| {
            let name = command.get_program().to_string_lossy();
            End::Failed(tr!(
                "“{name}” couldn’t be started: {error}.",
                name,
                error = e
            ))
        })?;
        let (sender, news) = channel();
        let (mut open, mut total) = (child.stdin.take(), 0);
        match input {
            Input::Open => {}
            Input::Nothing => open = None,
            Input::Data(data) => {
                total = data.len() as u64;
                if let Some(stdin) = open.take() {
                    give(stdin, data, sender.clone());
                }
            }
        }
        listen(child.stdout.take(), sender.clone(), News::Out);
        listen(child.stderr.take(), sender, News::Error);
        let start = Instant::now();
        let mut text = Vec::new();
        let mut ended: Option<(Option<i32>, Instant)> = None;
        loop {
            let mut is_silent = false;
            match news.recv_timeout(BEAT) {
                Ok(News::Out(data)) => {
                    self.keep(&data);
                    let space = KEPT.saturating_sub(text.len());
                    text.extend_from_slice(&data[..data.len().min(space)]);
                }
                Ok(News::Error(data)) => self.keep(&data),
                Ok(News::Wrote(done)) => self.step(Step::Copying(done, total)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    is_silent = true;
                    if ended.is_none() {
                        thread::sleep(BEAT / 10);
                    }
                }
            }
            if ended.is_none() {
                match child.try_wait() {
                    Ok(Some(status)) => ended = Some((status.code(), Instant::now())),
                    Ok(None) => {}
                    Err(_) => ended = Some((None, Instant::now())),
                }
            }
            if let Some((code, since)) = ended {
                if is_silent || since.elapsed() > REST {
                    drop(open);
                    let text = String::from_utf8_lossy(&text).into_owned();
                    return Ok(Said { code, text });
                }
                continue;
            }
            if can_stop && self.stop.is_set() {
                end(&mut child);
                return Err(End::Stopped);
            }
            if start.elapsed() > limit {
                end(&mut child);
                self.note("It took too long, and was ended.");
                return Ok(Said {
                    code: None,
                    text: String::from_utf8_lossy(&text).into_owned(),
                });
            }
        }
    }
}

fn end(child: &mut Child) {
    system::signal_group(child.id(), system::KILL);
    let _ = child.wait();
}

fn listen(from: Option<impl Read + Send + 'static>, to: Sender<News>, kind: fn(Vec<u8>) -> News) {
    let Some(mut from) = from else { return };
    thread::spawn(move || {
        let mut buffer = vec![0; 8 * 1024];
        loop {
            match from.read(&mut buffer) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Ok(count) if count > 0 && to.send(kind(buffer[..count].to_vec())).is_ok() => {}
                _ => return,
            }
        }
    });
}

fn give(mut to: impl Write + Send + 'static, data: Vec<u8>, tell: Sender<News>) {
    thread::spawn(move || {
        let mut done = 0;
        for part in data.chunks(64 * 1024) {
            if to.write_all(part).and_then(|()| to.flush()).is_err() {
                return;
            }
            done += part.len() as u64;
            let _ = tell.send(News::Wrote(done));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn what_a_program_says() {
        let steps = RefCell::new(Vec::new());
        let tell = |step| steps.borrow_mut().push(step);
        let work = Work::new(Stop::default(), &tell);
        let said = work.run(
            shell("cat; echo no >&2; exit 3"),
            Input::Data(b"abc\n".to_vec()),
            LONG,
        );
        let said = said.unwrap();
        assert_eq!((said.code, &*said.text), (Some(3), "abc\n"));
        assert_eq!(*steps.borrow(), [Step::Copying(4, 4)]);
        let log = work.log();
        assert!(log.contains("abc\n") && log.contains("no\n"), "{log}");
        let missing = Command::new("/byo-nothing");
        assert!(matches!(
            work.run(missing, Input::Nothing, LONG),
            Err(End::Failed(_))
        ));
    }

    #[test]
    fn it_can_be_stopped() {
        let stop = Stop::default();
        let work = Work::new(stop.clone(), &|_| ());
        let start = Instant::now();
        let slow = work.run(shell("sleep 30"), Input::Nothing, BEAT);
        assert_eq!(slow.unwrap().code, None);
        thread::spawn(move || {
            thread::sleep(BEAT);
            stop.set();
        });
        // What it starts ends, too, or this would wait for that.
        let stopped = work.run(shell("sleep 30 & cat"), Input::Open, LONG);
        assert_eq!(stopped, Err(End::Stopped));
        let next = work.run(shell("true"), Input::Nothing, LONG);
        assert_eq!(next, Err(End::Stopped));
        assert!(start.elapsed() < LONG);
    }

    #[test]
    fn only_the_end_is_kept() {
        let work = Work::new(Stop::default(), &|_| ());
        for i in 0..20_000 {
            work.note(&format!("line {i}"));
        }
        let log = work.log();
        assert!(log.len() <= KEPT && log.ends_with("line 19999\n"));
    }
}
