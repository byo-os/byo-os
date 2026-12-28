//! The connection to one computer, in threads of its own. All apps, files and questions about it go through this one, so
//! people are asked for a password once.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::entries::Listed;
use crate::hosts::Computer;
use crate::sftp::Sftp;
use crate::ssh::{self, Why};

/// Has the computer and whether someone asked for it, for `ssh` to give to us when it has a question
pub const ASK: &str = "BYO_REMOTE_ASK";

/// How often to see whether it is still there, and how long that takes
const BEAT: Duration = Duration::from_secs(5);

/// More than that, nobody has to say.
const LONGEST: u64 = 4 * 1024 * 1024;

/// What there is to use while it is connected
#[derive(Clone)]
pub struct Line {
    pub address: String,
    /// The socket of `ssh`
    pub control: PathBuf,
    pub home: String,
    /// The server may not have it.
    pub sftp: Option<Arc<Sftp>>,
}

pub enum Change {
    Up(Line),
    /// How long an answer takes, in milliseconds
    Latency(u32),
    Apps(Helper),
    Down(Why),
}

/// What we know about the helper there
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Helper {
    #[default]
    Unknown,
    Missing,
    /// It is another version, which doesn't fit.
    Old,
    There(Listed),
}

pub struct Connection {
    child: Arc<Mutex<Option<Child>>>,
}

impl Connection {
    /// Begin to connect. `tell` hears how it goes, and at last always [`Change::Down`].
    pub fn start(
        computer: &Computer,
        control: PathBuf,
        by_hand: bool,
        tell: impl Fn(Change) + Send + Sync + 'static,
    ) -> Self {
        let mut command = ssh::master(computer, &control);
        let how = if by_hand { "hand" } else { "auto" };
        command
            .env(ASK, format!("{} {how}", computer.id))
            .env("SSH_ASKPASS_REQUIRE", "force")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // ⌃C in our terminal isn't meant for it.
            .process_group(0);
        if let Ok(own) = std::env::current_exe() {
            command.env("SSH_ASKPASS", own);
        }
        // Old versions only ask if there is a screen.
        if std::env::var_os("DISPLAY").is_none() {
            command.env("DISPLAY", ":0");
        }
        let child = Arc::new(Mutex::new(None));
        match command.spawn() {
            Ok(mut new) => {
                let pipes = (new.stdin.take(), new.stdout.take(), new.stderr.take());
                *child.lock().expect("nobody panics with it") = Some(new);
                let address = computer.address.clone();
                let known = child.clone();
                thread::spawn(move || follow(pipes, &known, address, control, tell));
            }
            Err(e) => {
                tracing::error!("can't start ssh: {e}");
                thread::spawn(move || tell(Change::Down(Why::NoSsh)));
            }
        }
        Self { child }
    }

    pub fn stop(&self) {
        if let Some(child) = &mut *self.child.lock().expect("nobody panics with it") {
            let _ = child.kill();
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.stop();
    }
}

type Pipes = (Option<ChildStdin>, Option<ChildStdout>, Option<ChildStderr>);

fn follow(
    pipes: Pipes,
    known: &Mutex<Option<Child>>,
    address: String,
    control: PathBuf,
    tell: impl Fn(Change) + Send + Sync + 'static,
) {
    let tell = Arc::new(tell);
    let (Some(mut stdin), Some(stdout), Some(stderr)) = pipes else {
        return tell(Change::Down(Why::Other));
    };
    let errors = thread::spawn(move || {
        let mut text = Vec::new();
        let mut stderr = stderr;
        let _ = (&mut stderr).take(64 * 1024).read_to_end(&mut text);
        // It must not wait for us to read the rest.
        let _ = std::io::copy(&mut stderr, &mut std::io::sink());
        String::from_utf8_lossy(&text).into_owned()
    });
    let sent = Arc::new(Mutex::new((0u64, Instant::now())));
    let beats = sent.clone();
    thread::spawn(move || {
        // It waits here until there is a connection, and ends with it. If we end, so does that.
        loop {
            let number = {
                let mut last = beats.lock().expect("nobody panics with it");
                *last = (last.0 + 1, Instant::now());
                last.0
            };
            if writeln!(stdin, "byo {number}")
                .and_then(|()| stdin.flush())
                .is_err()
            {
                return;
            }
            thread::sleep(if number == 1 { BEAT / 5 } else { BEAT });
        }
    });
    let mut is_up = false;
    let mut stdout = BufReader::new(stdout);
    loop {
        let mut line = Vec::new();
        // Whatever it sends, it can't fill our memory.
        match (&mut stdout).take(4096).read_until(b'\n', &mut line) {
            Ok(count) if count > 0 => {}
            _ => break,
        }
        let text = String::from_utf8_lossy(&line);
        // The shell there may say something of its own before that.
        let Some(number) = text
            .strip_prefix("byo ")
            .and_then(|n| n.trim().parse::<u64>().ok())
        else {
            continue;
        };
        if !is_up {
            is_up = true;
            let (tell, address, control) = (tell.clone(), address.clone(), control.clone());
            thread::spawn(move || {
                tell(Change::Up(line_of(&address, &control)));
                tell(Change::Apps(apps(&address, &control)));
            });
        }
        let last = *sent.lock().expect("nobody panics with it");
        // The first one has waited for the password.
        if number == last.0 && number > 1 {
            let time = last.1.elapsed().as_millis();
            tell(Change::Latency(time.try_into().unwrap_or(u32::MAX)));
        }
    }
    let child = known.lock().expect("nobody panics with it").take();
    if let Some(mut child) = child {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = std::fs::remove_file(&control);
    let errors = errors.join().unwrap_or_default();
    tracing::info!("ssh for {address} has ended: {}", errors.trim());
    tell(Change::Down(Why::read(&errors)));
}

fn line_of(address: &str, control: &Path) -> Line {
    let sftp = start_sftp(ssh::sftp(address, control));
    let home = sftp.as_ref().and_then(|s| s.real_path(".").ok());
    let home = home.or_else(|| {
        let text = output(ssh::run(address, control, "pwd"))?;
        text.lines().last().map(str::to_owned)
    });
    Line {
        address: address.to_owned(),
        control: control.to_owned(),
        home: home
            .and_then(|h| crate::place::clean(&h))
            .unwrap_or_else(|| "/".into()),
        sftp: sftp.map(Arc::new),
    }
}

fn start_sftp(mut command: Command) -> Option<Sftp> {
    let mut child = command.stderr(Stdio::null()).spawn().ok()?;
    let pipes = (child.stdout.take()?, child.stdin.take()?);
    let sftp = Sftp::start(BufReader::new(pipes.0), pipes.1);
    if let Err(e) = &sftp {
        tracing::warn!("can't see files there: {e}");
        let _ = child.kill();
    }
    // It ends with its input or the connection.
    thread::spawn(move || child.wait());
    sftp.ok()
}

/// What a command writes, if it ends well
pub fn output(mut command: Command) -> Option<String> {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = child.ok()?;
    let mut text = Vec::new();
    let read = child.stdout.take()?.take(LONGEST).read_to_end(&mut text);
    let status = child.wait().ok()?;
    let text = String::from_utf8_lossy(&text).into_owned();
    // It says so itself if there is no helper.
    (read.is_ok() && (status.success() || text.contains(ssh::NO_HELPER))).then_some(text)
}

/// Ask the helper which apps there are.
pub fn apps(address: &str, control: &Path) -> Helper {
    ask_helper(ssh::run(address, control, &ssh::helper(&["apps"])))
}

/// The same with a command that is there already
pub fn ask_helper(command: Command) -> Helper {
    output(command).map_or(Helper::Unknown, |t| helper_of(&t))
}

fn helper_of(text: &str) -> Helper {
    match Listed::read(text) {
        Some(listed) if listed.version == byo_remote_helper::VERSION => Helper::There(listed),
        Some(_) => Helper::Old,
        None if text.contains(ssh::NO_HELPER) => Helper::Missing,
        // It speaks so differently that nothing else of it can be read.
        None if text.lines().any(is_other_answer) => Helper::Old,
        None => Helper::Unknown,
    }
}

fn is_other_answer(line: &str) -> bool {
    line.starts_with(byo_remote_helper::ANSWER_START) && line != byo_remote_helper::ANSWER
}

/// How long to wait before the next try
pub fn pause(tries: u32) -> Duration {
    Duration::from_secs((1 << tries.min(5)).min(30))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longer_each_time() {
        let all: Vec<_> = (0..7).map(|n| pause(n).as_secs()).collect();
        assert_eq!(all, [1, 2, 4, 8, 16, 30, 30]);
    }

    #[test]
    fn which_helper() {
        assert_eq!(helper_of("hi\nbyo-remote-no-helper\n"), Helper::Missing);
        assert_eq!(helper_of("fish: what?\n"), Helper::Unknown);
        let answer = |version| format!("byo-remote-answer 1\nversion\t{version}\nend\n");
        let own = byo_remote_helper::VERSION;
        assert!(matches!(helper_of(&answer(own)), Helper::There(_)));
        assert_eq!(helper_of(&answer(own + 1)), Helper::Old);
        assert_eq!(helper_of("hi\nbyo-remote-answer 0\n?\n"), Helper::Old);
    }
}
