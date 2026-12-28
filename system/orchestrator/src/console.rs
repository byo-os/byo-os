//! What programs that others have started write for people, and what someone types for them.
//!
//! Each of them has a terminal that nobody sees at first. `?output` gets what was written to it,
//! and waits if there is nothing new. See "Consoles" in `SESSION.md`.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::sync::mpsc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo::pty::{self, Size};
use tokio::sync::mpsc::Sender;

use crate::process::ProcessId;

/// How much of it is kept
const PAST: usize = 256 * 1024;

/// How long to wait for what a program that has ended wrote last
const REST: std::time::Duration = std::time::Duration::from_millis(300);

/// How much is in an answer
const PART: usize = 64 * 1024;

const SIZE: Size = Size {
    cols: 100,
    rows: 30,
    width: 0,
    height: 0,
};

/// The side of the program
pub type Terminal = OwnedFd;

/// What there is to say about a console
#[derive(Debug)]
pub enum News {
    Written(Vec<u8>),
    /// Where it crashed was written, if anyone knows that.
    Traced,
    /// Nothing more is read.
    Closed,
}

/// Which process it is about, and what there is to say
pub type Told = (ProcessId, News);

pub struct Console {
    file: File,
    /// The ID that the system has for the process, and for the group that it leads
    group: Option<u32>,
    input: Option<mpsc::Sender<Vec<u8>>>,
    /// Its input isn't for people, but for the protocol.
    is_read_only: bool,
    past: VecDeque<u8>,
    /// How much was forgotten
    start: u64,
    /// Requests for what comes after that much
    waiting: Vec<(u64, u64)>,
    /// How it ended
    ended: Option<String>,
    /// There may still come where it crashed.
    is_tracing: bool,
    /// There may be more to read.
    is_open: bool,
}

impl Console {
    /// Also returns the side of the program.
    pub fn open(is_read_only: bool) -> io::Result<(Self, Terminal)> {
        let (file, theirs) = pty::open(SIZE)?;
        let console = Self {
            file,
            group: None,
            input: None,
            is_read_only,
            past: VecDeque::new(),
            start: 0,
            waiting: Vec::new(),
            ended: None,
            is_tracing: false,
            is_open: false,
        };
        Ok((console, theirs))
    }

    /// Begin to read once the program runs.
    pub fn run(&mut self, id: ProcessId, group: Option<u32>, tell: Sender<Told>) {
        self.group = group;
        let mut file = match self.file.try_clone() {
            Ok(file) => file,
            Err(e) => return tracing::warn!("can't read what a program writes: {e}"),
        };
        std::thread::spawn(move || {
            let mut buffer = vec![0; 16384];
            let mut plain = Plain::default();
            let mut is_wanted = true;
            // The end is an error here once nobody has the other side open. What the program has
            // started may still write something after it has ended itself.
            while let Ok(count @ 1..) = file.read(&mut buffer) {
                let data = &buffer[..count];
                let _ = io::stderr().write_all(&plain.filter(data));
                is_wanted = is_wanted
                    && tell
                        .blocking_send((id, News::Written(data.to_vec())))
                        .is_ok();
            }
            tell.blocking_send((id, News::Closed)).unwrap_or_default();
        });
        self.is_open = true;
    }

    pub fn add(&mut self, news: News) {
        let data = match news {
            News::Written(data) => data,
            News::Closed => {
                self.is_open = false;
                return;
            }
            News::Traced => {
                self.is_tracing = false;
                return;
            }
        };
        self.past.extend(data);
        let more = self.past.len().saturating_sub(PAST);
        self.past.drain(..more);
        self.start += more as u64;
    }

    pub fn end(&mut self, how: String) {
        self.ended = Some(how);
    }

    /// What it wrote last may not have been read yet, so that comes before saying how it ended. What
    /// it has started can have it open for longer.
    pub fn wait_for_rest(&self, id: ProcessId, tell: Sender<Told>) {
        if self.is_open {
            std::thread::spawn(move || {
                std::thread::sleep(REST);
                tell.blocking_send((id, News::Closed)).unwrap_or_default();
            });
        }
    }

    /// Add where it crashed, before saying how it ended.
    pub fn trace(&mut self, id: ProcessId, tell: Sender<Told>) {
        let Some(pid) = self.group else {
            return;
        };
        self.is_tracing = true;
        std::thread::spawn(move || {
            let write = |text: String| {
                let data = text.replace('\n', "\r\n").into_bytes();
                tell.blocking_send((id, News::Written(data)))
                    .unwrap_or_default();
            };
            let wait = || write("\n[Collecting crash information…]\n".into());
            if let Some(stack) = crate::trace::of_process(pid, wait) {
                // The names in it are those that the program has.
                let stack = Plain::default().filter(stack.as_bytes());
                let stack = String::from_utf8_lossy(&stack).into_owned();
                write(format!(
                    "\nCrash location:\n{stack}\n\nFor more details, run: coredumpctl info {pid}\n"
                ));
            }
            tell.blocking_send((id, News::Traced)).unwrap_or_default();
        });
    }

    pub fn wait(&mut self, seq: u64, from: u64) {
        self.waiting.push((seq, from));
    }

    /// The answers that there are by now
    pub fn answers(&mut self) -> Vec<(u64, Vec<Prop>)> {
        let mut answers = Vec::new();
        let end = self.start + self.past.len() as u64;
        self.waiting.retain(|&(seq, from)| {
            let mut props = Vec::new();
            if from < end {
                let mut at = (from.max(self.start) - self.start) as usize;
                if from < self.start {
                    // Not in the middle of something
                    let line = self.past.iter().position(|b| *b == b'\n');
                    at = line.map_or(0, |i| i + 1).min(self.past.len() - 1);
                }
                let data: Vec<u8> = self.past.iter().skip(at).take(PART).copied().collect();
                let next = self.start + (at + data.len()) as u64;
                props.push(Prop::val("data", BASE64.encode(data)));
                props.push(Prop::val("next", next.to_string()));
            } else if let Some(how) = self
                .ended
                .as_ref()
                .filter(|_| !self.is_tracing && !self.is_open)
            {
                props.push(Prop::val("ended", how.clone()));
            } else {
                return true;
            }
            props.extend(self.is_read_only.then(|| Prop::flag("read-only")));
            answers.push((seq, props));
            false
        });
        answers
    }

    pub fn type_in(&mut self, data: Vec<u8>) {
        if self.is_read_only || self.ended.is_some() {
            return;
        }
        // It isn't the terminal that controls the program, as closing that would end everything
        // that the program has started. So these keys are up to us.
        if pty::local_modes(&self.file) & libc::ISIG != 0 {
            for (key, signal) in [(0x03, libc::SIGINT), (0x1c, libc::SIGQUIT)] {
                if data.contains(&key) {
                    self.signal(signal);
                }
            }
        }
        let input = self.input.get_or_insert_with(|| {
            // Something that doesn't read it shouldn't hold up anyone.
            let (input, inputs) = mpsc::channel::<Vec<u8>>();
            if let Ok(mut file) = self.file.try_clone() {
                std::thread::spawn(move || {
                    while let Ok(data) = inputs.recv() {
                        if file.write_all(&data).is_err() {
                            break;
                        }
                    }
                });
            }
            input
        });
        let _ = input.send(data);
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let size = Size { cols, rows, ..SIZE };
        if let Err(e) = pty::set_size(&self.file, size) {
            tracing::warn!("can't set the size of a console: {e}");
        }
        self.signal(libc::SIGWINCH);
    }

    fn signal(&self, signal: libc::c_int) {
        if let (Some(group), None) = (self.group, &self.ended) {
            // SAFETY: It only sends a signal. The process is still ours, as we haven't heard of
            // its end.
            unsafe { libc::killpg(group as libc::pid_t, signal) };
        }
    }
}

/// Only text, for the log. It is read in terminals, too, and by other programs.
#[derive(Default)]
struct Plain(Part);

#[derive(Default, Clone, Copy, PartialEq)]
enum Part {
    #[default]
    Text,
    Escape,
    /// Until a letter
    Sequence,
    /// Until BEL or ST
    String,
    StringEscape,
}

impl Plain {
    fn filter(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        for &byte in data {
            self.0 = match (self.0, byte) {
                (Part::StringEscape, b'\\') | (Part::String, 0x07) => Part::Text,
                (Part::String | Part::StringEscape, 0x1b) => Part::StringEscape,
                (Part::String | Part::StringEscape, _) => Part::String,
                (_, 0x1b) => Part::Escape,
                (Part::Escape, b'[') => Part::Sequence,
                (Part::Escape, b']' | b'P' | b'_' | b'^' | b'X') => Part::String,
                // Such as `ESC ( B`
                (Part::Escape, 0x20..=0x2f) => Part::Escape,
                (Part::Escape, _) | (Part::Sequence, 0x40..=0x7e) => Part::Text,
                (Part::Sequence, _) => Part::Sequence,
                (Part::Text, _) => {
                    if byte >= 0x20 && byte != 0x7f || matches!(byte, b'\n' | b'\t') {
                        out.push(byte);
                    }
                    Part::Text
                }
            };
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(props: &[Prop], name: &str) -> String {
        let found = props.iter().find_map(|p| match p {
            Prop::Value { key, value } if *key == name => Some(value.to_string()),
            _ => None,
        });
        found.unwrap_or_default()
    }

    #[test]
    fn answers() {
        let (mut console, _theirs) = Console::open(false).unwrap();
        console.wait(0, 0);
        assert!(console.answers().is_empty());
        console.add(News::Written(b"ab\n".to_vec()));
        let (seq, props) = console.answers().remove(0);
        assert_eq!((seq, text(&props, "next").as_str()), (0, "3"));
        assert_eq!(BASE64.decode(text(&props, "data")).unwrap(), b"ab\n");
        console.wait(1, 3);
        assert!(console.answers().is_empty());
        console.is_tracing = true;
        console.end("done".into());
        assert!(console.answers().is_empty());
        console.add(News::Traced);
        assert_eq!(text(&console.answers()[0].1, "ended"), "done");

        // Only the last lines are kept, and it says where it goes on.
        let line = [&[b'x'; 99][..], b"\n"].concat();
        console.add(News::Written(line.repeat(4000)));
        console.wait(2, 1);
        let props = console.answers().remove(0).1;
        let data = BASE64.decode(text(&props, "data")).unwrap();
        assert!(data.starts_with(&line) && data.len() == PART);
        let next: u64 = text(&props, "next").parse().unwrap();
        console.wait(3, next);
        let props = console.answers().remove(0).1;
        assert_eq!(text(&props, "next"), (next + PART as u64).to_string());
    }

    #[test]
    fn what_it_has_started_can_keep_the_terminal_open() {
        let (mut console, theirs) = Console::open(false).unwrap();
        let end = || std::process::Stdio::from(theirs.try_clone().unwrap());
        // `sleep` has the terminal for a lot longer than the program runs.
        let mut program = std::process::Command::new("sh")
            .args(["-c", "sleep 5 & echo last; exit 0"])
            .stdin(end())
            .stdout(end())
            .stderr(end())
            .spawn()
            .unwrap();
        drop(theirs);
        let (tell, mut told) = tokio::sync::mpsc::channel(16);
        let id = ProcessId(1);
        // It has ended before anyone reads what it wrote.
        program.wait().unwrap();
        let began = std::time::Instant::now();
        console.run(id, None, tell.clone());
        console.end("done".into());
        console.wait_for_rest(id, tell);
        console.wait(0, 0);
        let (mut written, mut seq) = (Vec::new(), 0);
        loop {
            let Some((_, props)) = console.answers().pop() else {
                console.add(told.blocking_recv().unwrap().1);
                continue;
            };
            if text(&props, "ended") == "done" {
                break;
            }
            written.extend(BASE64.decode(text(&props, "data")).unwrap());
            seq += 1;
            console.wait(seq, text(&props, "next").parse().unwrap());
        }
        assert_eq!(String::from_utf8(written).unwrap(), "last\r\n");
        // Nobody has to wait for `sleep`.
        assert!(began.elapsed() < std::time::Duration::from_secs(4));
    }

    #[test]
    fn the_log_has_only_text() {
        let mut plain = Plain::default();
        let data = "a\x1b[31mb\x1b[0m\r\n\x1b]0;title\x07c\x1b_B+view x\x1b\\d\x1b(Bé\x08\x1b";
        let out: Vec<u8> = data.bytes().flat_map(|b| plain.filter(&[b])).collect();
        assert_eq!(String::from_utf8(out).unwrap(), "ab\ncdé");
    }
}
