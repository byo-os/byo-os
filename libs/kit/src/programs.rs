//! Programs of others that are asked for something, and don't take long. There is never a shell in between, and what
//! they say is only data.
//!
//! One that hangs would keep whoever waits for it from doing anything else, so each has an end to how long it may take.
//! This is not for what asks people for a password, or works as long as there is something to do.

use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

#[cfg(unix)]
use rustix::process::{Pid, Signal, kill_process, kill_process_group, test_kill_process};

/// More than that is an error.
const LARGEST: usize = 256 << 20;

/// The rest of what went wrong isn't kept.
const ERRORS: u64 = 1 << 20;

/// How often to look whether it has ended
const BEAT: Duration = Duration::from_millis(100);

/// Without it, there would be the window of a console for a moment.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What a program has said, once it has ended
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Done {
    /// 0 if all went well, and `None` if something has ended it
    pub code: Option<i32>,
    pub output: Vec<u8>,
    pub errors: String,
}

impl Done {
    pub fn is_right(&self) -> bool {
        self.code == Some(0)
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.output).into_owned()
    }

    /// The last thing that it complained about, which says most of what went wrong
    pub fn problem(&self) -> Option<&str> {
        let mut lines = self.errors.lines().map(str::trim);
        lines.rfind(|l| !l.is_empty())
    }
}

/// Run something to its end, but not for longer than `patience`. It can't ask for anything.
pub fn run(command: &mut Command, patience: Duration) -> io::Result<Done> {
    run_up_to(command, patience, LARGEST)
}

/// The same, for what may say up to `largest` bytes. If it says more, the error is `FileTooLarge`.
pub fn run_up_to(command: &mut Command, patience: Duration, largest: usize) -> io::Result<Done> {
    command.stdin(Stdio::null());
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let done = listen(&mut child, Instant::now() + patience, largest);
    if done.is_err() {
        // With all that it has started
        #[cfg(not(unix))]
        let _ = child.kill();
        #[cfg(unix)]
        let _ = kill_process_group(Pid::from_child(&child), Signal::KILL);
        let _ = child.wait();
    }
    done
}

/// Have another program go on in place of this one. It only returns if that doesn't work.
#[cfg(unix)]
pub fn become_one(command: &mut Command) -> io::Error {
    command.exec()
}

/// Nothing can take the place of a program here, so this waits for the other one, and ends as it did.
#[cfg(not(unix))]
pub fn become_one(command: &mut Command) -> io::Error {
    match command.status() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(e) => e,
    }
}

/// Have a program of ours stop where it is, or go on. Nothing happens if it has ended.
pub fn pause(child: &mut Child, is_paused: bool) {
    // One that has ended but wasn't waited for still has its number, so nobody else can get this.
    if let Ok(None) = child.try_wait() {
        pause_process(child.id(), is_paused);
    }
}

#[cfg(unix)]
fn pause_process(process: u32, is_paused: bool) {
    let signal = match is_paused {
        true => Signal::STOP,
        false => Signal::CONT,
    };
    let process = i32::try_from(process).ok().and_then(Pid::from_raw);
    if let Some(process) = process {
        let _ = kill_process(process, signal);
    }
}

#[cfg(not(any(unix, windows)))]
fn pause_process(_: u32, _: bool) {}

/// Windows can only do that with threads.
#[cfg(windows)]
fn pause_process(process: u32, is_paused: bool) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows::Win32::System::Threading::{
        OpenThread, ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME,
    };

    // SAFETY: The handles are only used here, and closed at the end.
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else {
            return;
        };
        let mut thread = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut next = Thread32First(all, &mut thread);
        while next.is_ok() {
            if thread.th32OwnerProcessID == process
                && let Ok(handle) = OpenThread(THREAD_SUSPEND_RESUME, false, thread.th32ThreadID)
            {
                match is_paused {
                    true => SuspendThread(handle),
                    false => ResumeThread(handle),
                };
                let _ = CloseHandle(handle);
            }
            next = Thread32Next(all, &mut thread);
        }
        let _ = CloseHandle(all);
    }
}

/// Whether there is a process with this number, whoever it belongs to
#[cfg(unix)]
pub fn is_there(process: i32) -> bool {
    let process = Pid::from_raw(process);
    process.is_some_and(|p| test_kill_process(p) != Err(rustix::io::Errno::SRCH))
}

/// There are no others.
#[cfg(not(any(unix, windows)))]
pub fn is_there(process: i32) -> bool {
    u32::try_from(process) == Ok(std::process::id())
}

#[cfg(windows)]
pub fn is_there(process: i32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, STILL_ACTIVE};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let number = process.cast_unsigned();
    // SAFETY: The handle is only used here, and closed at the end.
    unsafe {
        let handle = match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, number) {
            Ok(handle) => handle,
            // We may not be allowed to look at one that is there.
            Err(e) => return e.code() != ERROR_INVALID_PARAMETER.to_hresult(),
        };
        // One that has ended is kept as long as somebody has a handle.
        let mut code = 0;
        let is_known = GetExitCodeProcess(handle, &mut code).is_ok();
        let _ = CloseHandle(handle);
        !is_known || code == STILL_ACTIVE.0.cast_unsigned()
    }
}

/// What it writes if all goes well, or nothing
pub fn ask(command: &mut Command, patience: Duration) -> Option<String> {
    let problem = match run(command, patience) {
        Ok(done) if done.is_right() => return Some(done.text()),
        Ok(done) => done.problem().unwrap_or("it failed").to_owned(),
        Err(e) => e.to_string(),
    };
    tracing::debug!("{}: {problem}", command.get_program().display());
    None
}

fn listen(child: &mut Child, end: Instant, largest: usize) -> io::Result<Done> {
    // Both have to be read at the same time, or the program would wait at some point.
    let output = child.stdout.take().map(|o| read(o, u64::MAX));
    let errors = child.stderr.take().map(|e| read(e, ERRORS));
    let mut all = |parts: Option<Receiver<Vec<u8>>>| match parts {
        Some(parts) => collect(child, &parts, end, largest),
        None => Ok(Vec::new()),
    };
    let output = all(output)?;
    let errors = all(errors)?;
    Ok(Done {
        code: wait(child, end)?,
        output,
        errors: String::from_utf8_lossy(&errors).into_owned(),
    })
}

/// Everything that comes out of a pipe, in parts
fn read(mut from: impl Read + Send + 'static, most: u64) -> Receiver<Vec<u8>> {
    let (sender, parts) = channel();
    std::thread::spawn(move || {
        let mut part = vec![0; 64 * 1024];
        let mut limited = from.by_ref().take(most);
        loop {
            match limited.read(&mut part) {
                Ok(0) => break,
                Ok(n) if sender.send(part[..n].to_vec()).is_ok() => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                _ => break,
            }
        }
        drop(sender);
        // Whoever says more shouldn't end because of that.
        let _ = io::copy(&mut from, &mut io::sink());
    });
    parts
}

/// Put the parts together until there are no more. What the program has started may keep the pipe open for much longer, so
/// nobody waits for that once the program itself has ended and there is nothing left to read.
fn collect(
    child: &mut Child,
    parts: &Receiver<Vec<u8>>,
    end: Instant,
    largest: usize,
) -> io::Result<Vec<u8>> {
    let mut all = Vec::new();
    let mut has_ended = false;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        match parts.recv_timeout(left.min(BEAT)) {
            Ok(part) => all.extend(part),
            Err(RecvTimeoutError::Disconnected) => return Ok(all),
            Err(RecvTimeoutError::Timeout) if has_ended => return Ok(all),
            // Something can have come right before it ended, so this listens once more.
            Err(RecvTimeoutError::Timeout) => has_ended = child.try_wait()?.is_some(),
        }
        if all.len() > largest {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        if left.is_zero() && !has_ended {
            return Err(io::ErrorKind::TimedOut.into());
        }
    }
}

/// It has said everything, so it should end soon.
fn wait(child: &mut Child, end: Instant) -> io::Result<Option<i32>> {
    loop {
        match child.try_wait()? {
            Some(status) => return Ok(status.code()),
            None if Instant::now() < end => std::thread::sleep(Duration::from_millis(1)),
            None => return Err(io::ErrorKind::TimedOut.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    fn shell(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn what_it_says() {
        let done = run(&mut shell("echo a; echo 'x\n no \n' >&2; exit 3"), LONG).unwrap();
        assert_eq!((done.code, &*done.text()), (Some(3), "a\n"));
        assert_eq!((done.is_right(), done.problem()), (false, Some("no")));
        assert_eq!(Done::default().problem(), None);
        assert_eq!(ask(&mut shell("cat; echo b"), LONG).as_deref(), Some("b\n"));
        assert_eq!(ask(&mut shell("echo b; exit 1"), LONG), None);
        let missing = run(&mut Command::new("/byo-nothing"), LONG).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn much_of_both() {
        let script = "head -c 3000000 /dev/zero >&2; head -c 300000 /dev/zero";
        let done = run(&mut shell(script), LONG).unwrap();
        assert_eq!(done.output.len(), 300_000);
        assert_eq!(done.errors.len() as u64, ERRORS);
        let large = run_up_to(&mut shell(script), LONG, 1000).unwrap_err();
        assert_eq!(large.kind(), io::ErrorKind::FileTooLarge);
    }

    #[test]
    fn one_can_pause() {
        let mark = std::env::temp_dir().join(format!("byo-paused-{}", std::process::id()));
        let script = format!("sleep 0.3; touch '{}'", mark.display());
        let mut child = shell(&script).spawn().unwrap();
        pause(&mut child, true);
        std::thread::sleep(Duration::from_millis(800));
        assert!(!mark.exists());
        pause(&mut child, false);
        assert!(child.wait().unwrap().success() && mark.exists());
        std::fs::remove_file(mark).unwrap();
    }

    #[test]
    fn it_does_not_wait_for_ever() {
        let start = Instant::now();
        for slow in ["exec sleep 60", "exec sleep 60 >&- 2>&-"] {
            let slow = run(&mut shell(slow), Duration::from_millis(50)).unwrap_err();
            assert_eq!(slow.kind(), io::ErrorKind::TimedOut);
        }
        // Whatever it has started ends with it.
        let mark = std::env::temp_dir().join(format!("byo-programs-{}", std::process::id()));
        let script = format!("(sleep 1; touch '{}') & wait", mark.display());
        run(&mut shell(&script), Duration::from_millis(50)).unwrap_err();
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!mark.exists());
        // What it leaves behind has its output open.
        let done = run(&mut shell("sleep 5 & echo a"), LONG).unwrap();
        assert_eq!((done.is_right(), &*done.text()), (true, "a\n"));
        assert!(start.elapsed() < Duration::from_secs(4));
    }
}
