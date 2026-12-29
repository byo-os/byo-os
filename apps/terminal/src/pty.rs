//! A program with a terminal of its own.
//!
//! What it writes is read in a thread, but only as fast as someone can show it.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub use byo::pty::Size;
use byo::pty::{check, local_modes, open, set_size};

/// How much can be on its way to the screen
const MOST: usize = 512 * 1024;

/// Read at once
const PART: usize = 48 * 1024;

/// Programs write what belongs together in pieces, and systems pass on only so much at once. What
/// comes this soon after the last piece is shown together with it, so that nobody sees a line that
/// is erased and not written yet. In milliseconds.
const PAUSE: libc::c_int = 2;

/// But nothing waits longer than that, which is half a frame.
const LONGEST: Duration = Duration::from_millis(8);

/// How much is on its way, and what to do once some of it has arrived
type Flow = Arc<(Mutex<usize>, Condvar)>;

pub enum Output {
    Data(Vec<u8>),
    /// `None` if it can't be known
    Ended(Option<ExitStatus>),
}

/// What to run. Without a command, it is the shell of this person, or the one that is set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Program {
    pub command: Vec<String>,
    pub folder: Option<PathBuf>,
    /// Not a program of ours, but the console of one that runs already
    pub console: Option<Console>,
    /// Or a shell on another device
    pub there: Option<There>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Console {
    pub process: String,
    /// The `application` that it is, and what that is called
    pub app: String,
    pub name: String,
}

/// A device to have a shell on
#[derive(Debug, Clone, PartialEq)]
pub struct There {
    pub id: String,
    pub name: String,
    /// The names of its symbol
    pub icon: &'static str,
}

pub struct Pty {
    file: File,
    input: Sender<Vec<u8>>,
    flow: Flow,
    process: i32,
    /// Nobody shows what it writes any more. Then programs get an error for that instead of waiting.
    is_over: Arc<AtomicBool>,
}

/// The shell of whoever this is
fn shell() -> OsString {
    let shell = std::env::var_os("SHELL").filter(|s| !s.is_empty());
    shell.unwrap_or_else(|| "/bin/sh".into())
}

/// Wait for something, and read all that comes with it. Returns how much it is.
fn gather(reader: &mut File, buffer: &mut [u8]) -> io::Result<usize> {
    let mut count = reader.read(buffer)?;
    let start = Instant::now();
    while (1..buffer.len()).contains(&count) && start.elapsed() < LONGEST && has_more(reader) {
        // If that was the end, it is found again the next time.
        match reader.read(&mut buffer[count..]) {
            Ok(more @ 1..) => count += more,
            _ => break,
        }
    }
    Ok(count)
}

/// Whether there is something to read, now or in a moment
fn has_more(reader: &File) -> bool {
    let mut one = libc::pollfd {
        fd: reader.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: It gets one of these, which is there until it returns.
    let count = unsafe { libc::poll(&mut one, 1, PAUSE) };
    count > 0 && one.revents & libc::POLLIN != 0
}

impl Pty {
    /// `tell` gets what it writes. It returns whether anyone still wants it.
    pub fn start(
        program: &Program,
        size: Size,
        tell: impl Fn(Output) -> bool + Clone + Send + 'static,
    ) -> io::Result<Self> {
        let (file, theirs) = open(size)?;
        let mut command = match program.command.split_first() {
            Some((name, words)) => {
                let mut command = Command::new(name);
                command.args(words);
                command
            }
            None => Command::new(shell()),
        };
        let folder = program.folder.clone().filter(|f| f.is_dir());
        let folder = folder.unwrap_or_else(byo_kit::folders::home);
        command.current_dir(&folder).env("PWD", folder);
        command
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env("TERM_PROGRAM", "byo-terminal")
            .env_remove("BYO_CLIENT")
            .env_remove("COLUMNS")
            .env_remove("LINES")
            .stdin(Stdio::from(theirs.try_clone()?))
            .stdout(Stdio::from(theirs.try_clone()?))
            .stderr(Stdio::from(theirs));
        // SAFETY: All of them can be called between fork and exec.
        unsafe {
            command.pre_exec(|| {
                // Whoever has started the desktop with `nohup` doesn't mean the programs in terminals.
                libc::signal(libc::SIGHUP, libc::SIG_DFL);
                check(libc::setsid())?;
                check(libc::ioctl(0, libc::TIOCSCTTY as _, 0))?;
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        // It has our copies of its side otherwise.
        drop(command);
        let process = child.id() as i32;
        let flow = Flow::default();

        let mut reader = file.try_clone()?;
        let (reader_flow, tell_data) = (flow.clone(), tell.clone());
        let is_over = Arc::new(AtomicBool::new(false));
        let reader_is_over = is_over.clone();
        std::thread::spawn(move || {
            let mut buffer = vec![0; PART];
            // The end is an error here once nobody has the other side open.
            while let Ok(count @ 1..) = gather(&mut reader, &mut buffer) {
                let (used, changed) = &*reader_flow;
                let used = used.lock().expect("nobody panics with it");
                let mut used = changed
                    .wait_while(used, |used| *used >= MOST)
                    .expect("nobody panics with it");
                *used += count;
                drop(used);
                if reader_is_over.load(Ordering::SeqCst)
                    || !tell_data(Output::Data(buffer[..count].to_vec()))
                {
                    break;
                }
            }
        });
        // Others may still have the terminal open when it ends.
        std::thread::spawn(move || {
            let status = child.wait().ok();
            // What it wrote at the end comes first.
            std::thread::sleep(Duration::from_millis(50));
            tell(Output::Ended(status));
        });
        // Something that doesn't read what is typed shouldn't hold up anything else.
        let mut writer = file.try_clone()?;
        let (input, inputs) = mpsc::channel::<Vec<u8>>();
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
            flow,
            process,
            is_over,
        })
    }

    pub fn write(&self, data: impl Into<Vec<u8>>) {
        // It only fails if the program is gone.
        let _ = self.input.send(data.into());
    }

    /// Something that it wrote is on the screen.
    pub fn arrived(&self, count: usize) {
        let (used, changed) = &*self.flow;
        let mut used = used.lock().expect("nobody panics with it");
        *used = used.saturating_sub(count);
        changed.notify_one();
    }

    pub fn resize(&self, size: Size) {
        if let Err(e) = set_size(&self.file, size) {
            tracing::warn!("can't set the size: {e}");
        }
        // Also if it is the same, as someone who draws it anew has nothing yet.
        self.signal(libc::SIGWINCH);
    }

    fn signal(&self, signal: libc::c_int) {
        if let Some(group) = self.in_front() {
            // SAFETY: It only sends a signal.
            unsafe { libc::kill(-group, signal) };
        }
    }

    /// The group of processes that someone types to
    fn in_front(&self) -> Option<i32> {
        // SAFETY: It only reads from something that is open.
        let group = unsafe { libc::tcgetpgrp(self.file.as_raw_fd()) };
        (group > 1).then_some(group)
    }

    /// What runs in it, if that is something else than what it was started with
    pub fn busy_with(&self) -> Option<String> {
        let group = self.in_front().filter(|g| *g != self.process)?;
        let name = std::fs::read_to_string(format!("/proc/{group}/comm")).ok()?;
        Some(name.trim().to_owned())
    }

    /// Where it is
    pub fn folder(&self) -> Option<PathBuf> {
        let front = self.in_front().unwrap_or(self.process);
        let of = |process| std::fs::read_link(format!("/proc/{process}/cwd")).ok();
        of(front).or_else(|| of(self.process))
    }

    /// Whether it reads something that shouldn't be seen: whole lines, without showing them.
    /// Shells and editors don't show what is typed either, but read each key.
    pub fn is_secret(&self) -> bool {
        let modes = local_modes(&self.file);
        modes & libc::ICANON != 0 && modes & libc::ECHO == 0
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::SeqCst);
        self.signal(libc::SIGHUP);
        // SAFETY: As above. It has the ID of its group, which it leads.
        unsafe { libc::kill(-self.process, libc::SIGHUP) };
        // Whoever waits to give us more can go on, and find that nobody wants it.
        self.arrived(usize::MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    const SIZE: Size = Size {
        cols: 70,
        rows: 20,
        width: 700,
        height: 400,
    };

    fn start(script: &str) -> (Pty, Receiver<Output>) {
        let (sender, outputs) = mpsc::channel();
        let program = Program {
            command: vec!["sh".into(), "-c".into(), script.into()],
            folder: Some("/usr".into()),
            ..Program::default()
        };
        let pty = Pty::start(&program, SIZE, move |o| sender.send(o).is_ok()).unwrap();
        (pty, outputs)
    }

    fn read(pty: &Pty, outputs: &Receiver<Output>, until: &str) -> String {
        let mut text = String::new();
        while !text.contains(until) {
            match outputs.recv_timeout(Duration::from_secs(10)).unwrap() {
                Output::Data(data) => {
                    pty.arrived(data.len());
                    text += &String::from_utf8_lossy(&data);
                }
                Output::Ended(status) => {
                    return format!("{text} ended {:?}", status.unwrap().code());
                }
            }
        }
        text
    }

    #[test]
    fn programs() {
        let (pty, outputs) = start("stty size; pwd; read a; stty size; echo \"<$a>\"; exit 3");
        let text = read(&pty, &outputs, "/usr");
        assert!(text.contains("20 70"), "{text}");
        assert_eq!(pty.folder(), Some("/usr".into()));
        pty.resize(Size { rows: 9, ..SIZE });
        pty.write("x\r");
        let text = read(&pty, &outputs, "none");
        assert!(text.contains("9 70") && text.contains("<x>"), "{text}");
        assert!(text.ends_with("ended Some(3)"), "{text}");
    }

    #[test]
    fn passwords() {
        let (pty, outputs) =
            start("echo a; read x; stty -echo; echo b; read x; stty -icanon; echo c; read x");
        read(&pty, &outputs, "a");
        assert!(!pty.is_secret());
        pty.write("\r");
        read(&pty, &outputs, "b");
        assert!(pty.is_secret());
        pty.write("\r");
        read(&pty, &outputs, "c");
        assert!(!pty.is_secret());
    }

    /// What a program writes in pieces is one thing.
    #[test]
    fn pieces_are_put_together() {
        let (ours, mut theirs) = io::pipe().unwrap();
        let mut ours = File::from(std::os::fd::OwnedFd::from(ours));
        let mut buffer = [0; 8];
        theirs.write_all(b"ab").unwrap();
        theirs.write_all(b"cd").unwrap();
        assert_eq!(gather(&mut ours, &mut buffer[..3]).unwrap(), 3);
        assert_eq!(gather(&mut ours, &mut buffer).unwrap(), 1);
        theirs.write_all(b"e").unwrap();
        drop(theirs);
        assert_eq!(gather(&mut ours, &mut buffer).unwrap(), 1);
        assert_eq!(gather(&mut ours, &mut buffer).unwrap(), 0);
    }

    /// Someone who can't keep up isn't sent more and more.
    #[test]
    fn a_lot_of_output() {
        let (pty, outputs) = start("yes");
        std::thread::sleep(Duration::from_millis(300));
        let waiting = |outputs: &Receiver<Output>| -> usize {
            let size = |o| match o {
                Output::Data(data) => data.len(),
                Output::Ended(_) => 0,
            };
            outputs.try_iter().map(size).sum()
        };
        let count = waiting(&outputs);
        assert!((1..=MOST + PART).contains(&count), "{count}");
        pty.arrived(count);
        std::thread::sleep(Duration::from_millis(100));
        assert!(waiting(&outputs) > 0);
        // It ends together with its terminal.
        drop(pty);
        let ends = std::iter::from_fn(|| outputs.recv_timeout(Duration::from_secs(5)).ok());
        assert!(ends.into_iter().any(|o| matches!(o, Output::Ended(_))));
    }
}
