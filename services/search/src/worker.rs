//! Reading files happens in another process, `byo-search --extract`, as a file can be made to break whatever reads it. It
//! gets files that are open already, and can only answer with text.

use std::fs::File;
use std::io::{self, IoSlice, IoSliceMut, Read as _, Seek as _, Write as _};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use rustix::process::{Pid, Signal, kill_process_group};

use crate::confine::{self, Support};
use crate::extract::{self, Extract};
use crate::kinds::Reader;

/// Then there is a new one, so that whatever one file did to it doesn't last.
const MOST_FILES: usize = 200;
const PATIENCE: Duration = Duration::from_secs(20);
/// With all the signs that JSON needs for text
const LONGEST: usize = 2 << 20;

/// What became of a file
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Found(Extract),
    /// It is damaged, or isn't what its name says.
    Unreadable(String),
    /// Whatever has read it has crashed, or took too long.
    Died,
    /// There is no way to do it safely here.
    NoSandbox,
    /// The program for it isn't installed.
    NoProgram,
}

/// Whoever reads files. Tests have others.
pub trait ReadFiles: Send {
    fn read(&mut self, reader: Reader, file: File) -> Outcome;

    /// Whether files of that kind can be read
    fn can_read(&self, reader: Reader) -> bool;

    /// Nothing will come for a while, so nothing has to stay in memory.
    fn rest(&mut self) {}
}

pub struct Workers {
    own: PathBuf,
    support: Support,
    worker: Option<Worker>,
    find: fn(&str) -> Option<PathBuf>,
    patience: Duration,
}

struct Worker {
    child: Child,
    socket: UnixStream,
    count: usize,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Our own program, also if a new version has replaced it already
pub fn own_program() -> PathBuf {
    match cfg!(target_os = "linux") {
        true => "/proc/self/exe".into(),
        false => std::env::current_exe().unwrap_or_else(|_| "byo-search".into()),
    }
}

impl Workers {
    /// `own` is the program that knows `--extract`.
    pub fn new(own: PathBuf) -> Self {
        Self {
            own,
            support: confine::support(),
            worker: None,
            find: byo_kit::component::program,
            patience: PATIENCE,
        }
    }

    fn start(&self) -> io::Result<Worker> {
        let (socket, other) = UnixStream::pair()?;
        let mut command = confine::worker(&self.own);
        // What it says about a crash could have parts of the file in it, which don't belong into a log.
        let command = command
            .arg("--extract")
            .stdin(OwnedFd::from(other))
            .stdout(Stdio::null());
        let child = command.stderr(Stdio::null()).spawn()?;
        Ok(Worker {
            child,
            socket,
            count: 0,
        })
    }

    fn ask(&mut self, reader: Reader, file: &File) -> Outcome {
        if self.worker.as_ref().is_some_and(|w| w.count >= MOST_FILES) {
            self.worker = None;
        }
        if self.worker.is_none() {
            match self.start() {
                Ok(worker) => self.worker = Some(worker),
                Err(e) => {
                    tracing::warn!("can't start what reads files: {e}");
                    return Outcome::NoSandbox;
                }
            }
        }
        let Some(worker) = &mut self.worker else {
            return Outcome::NoSandbox;
        };
        worker.count += 1;
        match worker.ask(reader, file, self.patience) {
            Ok(Ok(found)) => Outcome::Found(found.cleaned()),
            Ok(Err(problem)) => Outcome::Unreadable(extract::clean(&problem, 200)),
            Err(e) => {
                tracing::debug!("reading a file failed: {e}");
                self.worker = None;
                Outcome::Died
            }
        }
    }

    /// Have a program of others write what is in a file into another one
    fn convert(&self, reader: Reader, file: &File) -> Result<File, Outcome> {
        let name = reader.program().ok_or(Outcome::NoProgram)?;
        let program = (self.find)(name).ok_or(Outcome::NoProgram)?;
        let ways: &[&[&str]] = match reader {
            Reader::Pdf => &[&[
                "-q",
                "-enc",
                "UTF-8",
                "-nopgbrk",
                "-htmlmeta",
                "-l",
                "200",
                "-",
                "-",
            ]],
            // The first can jump to the end, where some videos have what is needed, but only newer versions know it.
            _ => &[&PROBE_FILE, &PROBE_PIPE],
        };
        let mut last = Outcome::Unreadable("nothing in it".into());
        for arguments in ways {
            match run(&program, arguments, file, self.patience) {
                Ok((output, _)) if output.metadata().is_ok_and(|m| m.len() > 4) => {
                    return Ok(output);
                }
                Ok((_, true)) => {}
                Ok((_, false)) => last = Outcome::Unreadable(format!("{name} can't read it")),
                Err(e) if e.kind() == io::ErrorKind::TimedOut => return Err(Outcome::Died),
                Err(e) => {
                    tracing::warn!("can't run {name}: {e}");
                    return Err(Outcome::NoProgram);
                }
            }
        }
        Err(last)
    }
}

const PROBE_FILE: [&str; 9] = [
    "-v",
    "error",
    "-protocol_whitelist",
    "fd",
    "-of",
    "json",
    "-show_entries",
    "format=duration:format_tags",
    "fd:",
];
const PROBE_PIPE: [&str; 9] = [
    "-v",
    "error",
    "-protocol_whitelist",
    "pipe",
    "-of",
    "json",
    "-show_entries",
    "format=duration:format_tags",
    "pipe:0",
];

/// Returns what it has written, and whether it ended well.
fn run(
    program: &Path,
    arguments: &[&str],
    input: &File,
    patience: Duration,
) -> io::Result<(File, bool)> {
    let mut input = input.try_clone()?;
    input.rewind()?;
    let mut output = byo::memory::anonymous()?;
    let mut command: Command = confine::program(program)?;
    command
        .args(arguments)
        .stdin(input)
        .stdout(output.try_clone()?)
        .stderr(Stdio::null());
    let mut child = command.process_group(0).spawn()?;
    let end = Instant::now() + patience;
    let mut pause = Duration::from_millis(2);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= end {
            // With all that it has started
            let _ = kill_process_group(Pid::from_child(&child), Signal::KILL);
            let _ = child.wait();
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(50));
    };
    output.rewind()?;
    Ok((output, status.success()))
}

impl ReadFiles for Workers {
    fn read(&mut self, reader: Reader, file: File) -> Outcome {
        if !self.support.worker {
            return Outcome::NoSandbox;
        }
        if reader.program().is_none() {
            return self.ask(reader, &file);
        }
        if !self.support.programs {
            return Outcome::NoProgram;
        }
        match self.convert(reader, &file) {
            // Not even that is looked at here.
            Ok(output) => self.ask(reader, &output),
            Err(outcome) => outcome,
        }
    }

    fn can_read(&self, reader: Reader) -> bool {
        match reader.program() {
            None => self.support.worker,
            Some(name) => self.support.programs && (self.find)(name).is_some(),
        }
    }

    fn rest(&mut self) {
        self.worker = None;
    }
}

impl Worker {
    fn ask(
        &mut self,
        reader: Reader,
        file: &File,
        patience: Duration,
    ) -> io::Result<Result<Extract, String>> {
        let end = Instant::now() + patience;
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        let files = [file.as_fd()];
        control.push(SendAncillaryMessage::ScmRights(&files));
        let what = [reader.number()];
        sendmsg(
            &self.socket,
            &[IoSlice::new(&what)],
            &mut control,
            SendFlags::empty(),
        )?;
        let mut length = [0; 4];
        self.fill(&mut length, end)?;
        let length = u32::from_le_bytes(length) as usize;
        if length > LONGEST {
            return Err(io::Error::other("the answer is too long"));
        }
        let mut answer = vec![0; length];
        self.fill(&mut answer, end)?;
        serde_json::from_slice(&answer).map_err(io::Error::other)
    }

    /// Like `read_exact`, but all of it has to be there at the end of the time
    fn fill(&mut self, mut into: &mut [u8], end: Instant) -> io::Result<()> {
        while !into.is_empty() {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.socket.set_read_timeout(Some(left))?;
            match self.socket.read(into) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(count) => into = &mut into[count..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// What `byo-search --extract` does. It has a socket as its stdin.
pub fn serve() -> io::Result<()> {
    confine::enter()?;
    let mut socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    loop {
        let mut what = [0];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let got = recvmsg(
            &socket,
            &mut [IoSliceMut::new(&mut what)],
            &mut control,
            RecvFlags::empty(),
        )?;
        if got.bytes == 0 {
            return Ok(());
        }
        let mut file = None;
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(files) = message {
                file = files.map(File::from).last();
            }
        }
        confine::allow_time();
        let answer = match (Reader::from_number(what[0]), file) {
            (Some(reader), Some(mut file)) => extract::read(reader, &mut file),
            _ => Err("nothing to read".into()),
        };
        let answer = serde_json::to_vec(&answer)?;
        let length = u32::try_from(answer.len()).map_err(io::Error::other)?;
        socket.write_all(&length.to_le_bytes())?;
        socket.write_all(&answer)?;
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::extract::tests::file;

    /// Programs that do something else than answering
    fn bad(script: &str) -> Outcome {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = crate::db::tests::folder(&format!("worker-{number}"));
        let path = folder.join("worker");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut workers = Workers::new(path);
        workers.support.worker = true;
        workers.patience = Duration::from_millis(500);
        let found = workers.read(Reader::Plain, file(b"text"));
        std::fs::remove_dir_all(folder).unwrap();
        found
    }

    #[test]
    fn workers_that_misbehave() {
        let start = Instant::now();
        for script in [
            "kill -ABRT $$",
            "exec sleep 60",
            "exec cat /dev/zero >&0",
            "printf '\\377\\377\\377\\377' >&0; sleep 60",
        ] {
            let found = bad(script);
            assert_eq!(found, Outcome::Died, "{script}");
        }
        assert!(start.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn programs_that_are_not_there() {
        let mut workers = Workers::new("/nowhere".into());
        workers.support = Support {
            worker: true,
            programs: true,
        };
        workers.find = |_| None;
        assert_eq!(workers.read(Reader::Pdf, file(b"x")), Outcome::NoProgram);
        assert!(!workers.can_read(Reader::Media) && workers.can_read(Reader::Plain));
        workers.support = Support::default();
        assert_eq!(workers.read(Reader::Plain, file(b"x")), Outcome::NoSandbox);
    }
}
