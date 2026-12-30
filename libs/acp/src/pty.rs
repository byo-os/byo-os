//! Programs in terminals of their own: commands that an agent runs, and signing in to one.
//!
//! What they write is only given to the emulator. Its answers to questions of the program, and what the program
//! wants to copy, go nowhere if it is an agent's: it could type for the person, or change the clipboard.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Write};
#[cfg(not(target_os = "wasi"))]
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use byo::Prop;
#[cfg(target_os = "wasi")]
use byo::pty::Size;
#[cfg(not(target_os = "wasi"))]
use byo::pty::{Size, check, open, set_size};
use byo_kit::props::{get, has};
use serde::{Deserialize, Serialize};

use crate::rpc::Launch;

/// Read at once
const PART: usize = 32 * 1024;

/// So much can be on its way to us. After that, the program has to wait.
const HELD: usize = 512 * 1024;

/// What is kept at most, whatever an agent wants
pub const MOST_KEPT: usize = 1 << 20;

pub const SIZE: Size = Size {
    cols: 100,
    rows: 24,
    width: 0,
    height: 0,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    Data(Vec<u8>),
    Ended(Exit),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exit {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

#[cfg(not(target_os = "wasi"))]
impl From<ExitStatus> for Exit {
    fn from(status: ExitStatus) -> Self {
        Self {
            code: status.code(),
            signal: status.signal(),
        }
    }
}

/// How much was read that nobody has dealt with yet, and whether anyone will
#[derive(Default)]
struct Flow {
    count: Mutex<(usize, bool)>,
    changed: Condvar,
}

impl Flow {
    /// Returns whether to go on.
    fn wait(&self, more: usize) -> bool {
        let count = self.count.lock().expect("nobody panics with it");
        let is_full = |c: &mut (usize, bool)| c.0 > HELD && !c.1;
        let count = self.changed.wait_while(count, is_full);
        let mut count = count.expect("nobody panics with it");
        count.0 += more;
        !count.1
    }

    fn change(&self, f: impl FnOnce(&mut (usize, bool))) {
        f(&mut self.count.lock().expect("nobody panics with it"));
        self.changed.notify_all();
    }
}

/// A program that runs in one. It ends when this is dropped.
#[cfg(target_os = "wasi")]
pub enum Pty {}

#[cfg(not(target_os = "wasi"))]
pub struct Pty {
    file: File,
    input: SyncSender<Vec<u8>>,
    process: i32,
    has_ended: Arc<AtomicBool>,
    flow: Arc<Flow>,
}

#[cfg(not(target_os = "wasi"))]
impl Pty {
    /// `tell` gets what it writes. It returns whether anyone still wants it.
    pub fn start(
        launch: &Launch,
        size: Size,
        tell: impl Fn(Output) -> bool + Clone + Send + 'static,
    ) -> io::Result<Self> {
        let (file, theirs) = open(size)?;
        let mut command = launch.command();
        command
            .env("TERM", "xterm-256color")
            .env_remove("COLUMNS")
            .env_remove("LINES")
            .stdin(Stdio::from(theirs.try_clone()?))
            .stdout(Stdio::from(theirs.try_clone()?))
            .stderr(Stdio::from(theirs));
        // SAFETY: Both can be called between fork and exec.
        unsafe {
            command.pre_exec(|| {
                check(libc::setsid())?;
                check(libc::ioctl(0, libc::TIOCSCTTY as _, 0))?;
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        // It has our copies of its side otherwise.
        drop(command);
        let process = child.id() as i32;

        let mut reader = file.try_clone()?;
        let tell_data = tell.clone();
        let flow = Arc::new(Flow::default());
        let held = flow.clone();
        let (done, is_done) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let mut buffer = vec![0; PART];
            // The end is an error here once nobody has the other side open.
            while let Ok(count @ 1..) = reader.read(&mut buffer) {
                if !held.wait(count) || !tell_data(Output::Data(buffer[..count].to_vec())) {
                    break;
                }
            }
            drop(done);
        });
        let has_ended = Arc::new(AtomicBool::new(false));
        let ended = has_ended.clone();
        std::thread::spawn(move || {
            let status = child.wait();
            ended.store(true, Ordering::Release);
            // What it wrote at the end comes first, but others may still have the terminal open.
            let _ = is_done.recv_timeout(Duration::from_millis(200));
            tell(Output::Ended(status.map(Exit::from).unwrap_or_default()));
        });
        // Something that doesn't read what is typed shouldn't hold up anything else.
        let mut writer = file.try_clone()?;
        let (input, inputs) = mpsc::sync_channel::<Vec<u8>>(64);
        std::thread::spawn(move || {
            while let Ok(data) = inputs.recv() {
                if writer.write_all(&data).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            file,
            input,
            process,
            has_ended,
            flow,
        })
    }

    /// So much of what it wrote was dealt with.
    pub fn arrived(&self, count: usize) {
        self.flow.change(|c| c.0 = c.0.saturating_sub(count));
    }

    pub fn write(&self, data: Vec<u8>) {
        // It only fails if the program is gone, or hasn't read anything for a long time.
        let _ = self.input.try_send(data);
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let size = Size { cols, rows, ..SIZE };
        if let Err(e) = set_size(&self.file, size) {
            tracing::warn!("can't set the size: {e}");
        }
    }

    pub fn kill(&self) {
        if !self.has_ended.load(Ordering::Acquire) {
            // SAFETY: It only sends a signal. It leads its group.
            unsafe { libc::kill(-self.process, libc::SIGKILL) };
        }
    }
}

#[cfg(not(target_os = "wasi"))]
impl Drop for Pty {
    fn drop(&mut self) {
        self.kill();
        self.flow.change(|c| c.1 = true);
    }
}

#[cfg(target_os = "wasi")]
impl Pty {
    pub fn start(
        _: &Launch,
        _: Size,
        _: impl Fn(Output) -> bool + Clone + Send + 'static,
    ) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Agent terminals need a BYO host.",
        ))
    }
    pub fn write(&self, _: Vec<u8>) {
        match *self {}
    }
    pub fn arrived(&self, _: usize) {
        match *self {}
    }
    pub fn resize(&self, _: u16, _: u16) {
        match *self {}
    }
    pub fn kill(&self) {
        match *self {}
    }
}

/// The end of what a program has written, up to some limit
#[derive(Debug, Default)]
pub struct Tail {
    data: VecDeque<u8>,
    limit: usize,
    is_cut: bool,
}

impl Tail {
    pub fn new(limit: Option<u64>) -> Self {
        let limit = limit.and_then(|l| usize::try_from(l).ok());
        Self {
            limit: limit.unwrap_or(MOST_KEPT).min(MOST_KEPT),
            ..Self::default()
        }
    }

    pub fn push(&mut self, data: &[u8]) {
        self.data.extend(data);
        if let Some(more @ 1..) = self.data.len().checked_sub(self.limit) {
            self.data.drain(..more);
            self.is_cut = true;
        }
    }

    /// The last ones, or `None` if so many aren't there any more
    pub fn last(&self, count: u64) -> Option<Vec<u8>> {
        let from = self.data.len().checked_sub(usize::try_from(count).ok()?)?;
        Some(self.data.range(from..).copied().collect())
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.data.iter().copied().collect()
    }

    /// As text, without what is only for terminals. The flag says whether there was more.
    pub fn text(&self) -> (String, bool) {
        let mut data = self.bytes();
        if self.is_cut {
            // Characters have up to three bytes after their first one.
            let is_rest = |b: &&u8| **b & 0xc0 == 0x80;
            let rest = data.iter().take(3).take_while(is_rest).count();
            data.drain(..rest);
        }
        (without_codes(&String::from_utf8_lossy(&data)), self.is_cut)
    }
}

/// Text without escape sequences, and with lines that end as in files
pub fn without_codes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    // Up to its last letter
                    chars.by_ref().find(|c| ('\x40'..='\x7e').contains(c));
                }
                Some(']' | 'P' | '_' | '^' | 'X') => {
                    // Up to the bell, or `ESC \`
                    while let Some(c) = chars.next() {
                        if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                Some(' '..='/') => drop(chars.next()),
                _ => {}
            },
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' => {
                // The line is written again, as progress bars do.
                let start = out.rfind('\n').map_or(0, |i| i + 1);
                out.truncate(start);
            }
            '\x08' => {
                if !out.ends_with('\n') {
                    out.pop();
                }
            }
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// What a program gets for a key. `None` for those that insert text.
pub fn key(props: &[Prop], has_app_cursor: bool) -> Option<Vec<u8>> {
    if has(props, "mod-meta") {
        return None;
    }
    let key = get(props, "key")?;
    let arrow = |letter: char| {
        let start = if has_app_cursor { "\x1bO" } else { "\x1b[" };
        Some(format!("{start}{letter}").into_bytes())
    };
    match key {
        "Enter" => Some(b"\r".to_vec()),
        "Escape" => Some(b"\x1b".to_vec()),
        "Backspace" => Some(b"\x7f".to_vec()),
        "Tab" if has(props, "mod-shift") => Some(b"\x1b[Z".to_vec()),
        "Tab" => Some(b"\t".to_vec()),
        "Delete" => Some(b"\x1b[3~".to_vec()),
        "ArrowUp" => arrow('A'),
        "ArrowDown" => arrow('B'),
        "ArrowRight" => arrow('C'),
        "ArrowLeft" => arrow('D'),
        "Home" => arrow('H'),
        "End" => arrow('F'),
        key if has(props, "mod-ctrl") => {
            let letter = key.chars().next().filter(char::is_ascii_alphabetic);
            let letter = letter.filter(|_| key.len() == 1)?;
            Some(vec![letter as u8 & 0x1f])
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs() {
        let launch = Launch {
            program: "/bin/sh".into(),
            words: vec![
                "-c".into(),
                "stty size; read a; echo \"<$a>\"; exit 3".into(),
            ],
            ..Launch::default()
        };
        let (sender, outputs) = mpsc::channel();
        let pty = Pty::start(&launch, SIZE, move |o| sender.send(o).is_ok()).unwrap();
        pty.write(b"x\r".to_vec());
        let mut tail = Tail::new(None);
        let exit = loop {
            match outputs.recv_timeout(Duration::from_secs(10)).unwrap() {
                Output::Data(data) => tail.push(&data),
                Output::Ended(exit) => break exit,
            }
        };
        assert_eq!(exit.code, Some(3));
        let (text, is_cut) = tail.text();
        assert!(
            text.contains("24 100") && text.contains("<x>") && !is_cut,
            "{text}"
        );
    }

    #[test]
    fn it_ends_with_us() {
        let launch = Launch {
            program: "/bin/sleep".into(),
            words: vec!["60".into()],
            ..Launch::default()
        };
        let (sender, outputs) = mpsc::channel();
        let pty = Pty::start(&launch, SIZE, move |o| sender.send(o).is_ok()).unwrap();
        drop(pty);
        let end = outputs.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(
            matches!(
                end,
                Output::Ended(Exit {
                    signal: Some(9),
                    ..
                })
            ),
            "{end:?}"
        );
    }

    #[test]
    fn only_the_end_is_kept() {
        let mut tail = Tail::new(Some(5));
        tail.push("aéé".as_bytes());
        assert_eq!(tail.text(), ("aéé".into(), false));
        tail.push(b"bc");
        // Never a half of a character
        assert_eq!(tail.text(), ("ébc".into(), true));
        tail.push(b"d");
        assert_eq!(tail.text(), ("ébcd".into(), true));
    }

    #[test]
    fn codes() {
        let text =
            "\x1b[1;31mred\x1b[0m\r\n\x1b]0;title\x07a\x1b]8;;x\x1b\\b\r1%\r2%\r\nab\x08c\x1b(B";
        assert_eq!(without_codes(text), "red\n2%\nac");
        assert_eq!(without_codes("\x1b"), "");
        assert_eq!(without_codes("\x1b]never ends"), "");
    }

    #[test]
    fn keys() {
        let press = |text: &str| {
            let all = byo::parser::parse(&format!("!keydown 0 x {text}")).unwrap();
            match all.into_iter().next() {
                Some(byo::Command::Event { props, .. }) => key(&props, false),
                _ => panic!("not an event"),
            }
        };
        assert_eq!(press("key=c mod-ctrl"), Some(vec![3]));
        assert_eq!(press("key=ArrowUp"), Some(b"\x1b[A".to_vec()));
        assert_eq!(press("key=c"), None);
        assert_eq!(press("key=v mod-meta"), None);
    }
}
