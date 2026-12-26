//! The programs `ffmpeg` and `ffprobe`: whether they are there, what they can do, and running them.
//!
//! They get lists of arguments, never a line for a shell, so names of files can have anything in them.

use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, Read as _};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use byo_capture::program;

use crate::media::{self, Media};
use crate::time::Time;

pub const MISSING: &str = match cfg!(target_os = "macos") {
    true => {
        "This app needs ffmpeg, which isn’t installed. In a terminal: brew install ffmpeg. If there is no \
         brew yet, it is at brew.sh."
    }
    false => {
        "This app needs ffmpeg, which isn’t installed. In a terminal: sudo apt install ffmpeg (Debian, \
         Ubuntu), sudo dnf install ffmpeg (Fedora, with RPM Fusion) or sudo pacman -S ffmpeg (Arch)."
    }
};

/// What to do if it can't do something
pub const LESS: &str = match cfg!(target_os = "macos") {
    true => "The one of Homebrew can do it: brew install ffmpeg",
    false => {
        "Some distributions leave it out. On Fedora, the one of RPM Fusion has it, and on openSUSE that of \
         Packman."
    }
};

/// Only files are read, even if one says that the rest of it is on some server.
pub const FILES_ONLY: [&str; 2] = ["-protocol_whitelist", "file"];

/// What this `ffmpeg` can do
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Abilities {
    pub encoders: HashSet<String>,
    pub filters: HashSet<String>,
}

impl Abilities {
    pub fn has(&self, encoder: &str) -> bool {
        self.encoders.contains(encoder)
    }

    /// Whether bright colors can be brought down to those of ordinary screens
    pub fn has_tone_mapping(&self) -> bool {
        ["zscale", "tonemap"]
            .iter()
            .all(|f| self.filters.contains(*f))
    }

    pub fn find() -> Result<Self, String> {
        if program::find("ffprobe").is_none() {
            return Err(MISSING.to_owned());
        }
        let ask = |what: &str| -> Result<String, String> {
            let output = command("ffmpeg")?
                .args(["-hide_banner", what])
                .stdin(Stdio::null())
                .output()
                .map_err(|e| failed_to_start(&e))?;
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        };
        let encoders = names(&ask("-encoders")?);
        if encoders.is_empty() {
            return Err("ffmpeg is installed, but doesn’t work. Install it again.".to_owned());
        }
        Ok(Self {
            encoders,
            filters: names(&ask("-filters")?),
        })
    }
}

/// The second word of each line, in the lists that `ffmpeg` writes
fn names(list: &str) -> HashSet<String> {
    let names = list.lines().filter_map(|l| l.split_whitespace().nth(1));
    names.filter(|n| *n != "=").map(str::to_owned).collect()
}

fn failed_to_start(e: &std::io::Error) -> String {
    format!("ffmpeg doesn’t start: {e}")
}

pub fn command(name: &str) -> Result<Command, String> {
    let program = program::find(name).ok_or(MISSING)?;
    Ok(Command::new(program))
}

fn complete(output: Output) -> Result<Vec<u8>, String> {
    match output.status.success() {
        true => Ok(output.stdout),
        false => Err(why(&String::from_utf8_lossy(&output.stderr))),
    }
}

/// Find out what is in a file.
pub fn probe(path: &Path) -> Result<Media, String> {
    if !path.is_file() {
        return Err("There is no such file.".to_owned());
    }
    let output = command("ffprobe")?
        .args(media::PROBE)
        .args(FILES_ONLY)
        .arg("-i")
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| failed_to_start(&e))?;
    Media::parse(path, &String::from_utf8_lossy(&complete(output)?))
}

/// Find out where a file can be cut without encoding. This reads all of it.
pub fn keys(media: &Media) -> Result<Vec<Time>, String> {
    let output = command("ffprobe")?
        .args(["-v", "error", "-select_streams", "V:0"])
        .args(["-show_entries", "packet=pts,flags", "-of", "csv=p=0"])
        .args(FILES_ONLY)
        .arg("-i")
        .arg(&media.path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| failed_to_start(&e))?;
    let lines = complete(output)?;
    Ok(media::parse_keys(&String::from_utf8_lossy(&lines), media))
}

/// Why it has failed, in words that help
pub fn why(errors: &str) -> String {
    let has = |text: &str| errors.contains(text);
    if has("No space left on device") {
        return "The disk is full.".to_owned();
    }
    if has("Permission denied") {
        return "It isn’t allowed to read or write there.".to_owned();
    }
    if has("Unknown encoder") || has("No such filter") || has("Encoder not found") {
        return format!("This ffmpeg can’t do that. {LESS}");
    }
    if has("Invalid data found when processing input") || has("moov atom not found") {
        return "One of the files is damaged, or isn’t complete.".to_owned();
    }
    let lines = errors.lines().map(str::trim).filter(|l| !l.is_empty());
    // The last ones only say that nothing was written.
    let is_vague = |line: &&str| {
        [
            "Conversion failed",
            "Nothing was written",
            "Error opening output",
            "Last message",
        ]
        .iter()
        .any(|v| line.contains(v))
    };
    let last = lines.clone().rfind(|l| !is_vague(l));
    let last = last.or_else(|| lines.clone().next_back());
    match last {
        Some(line) => format!("ffmpeg says: {}", without_place(line)),
        None => "ffmpeg has failed, and doesn’t say why.".to_owned(),
    }
}

/// `[libx264 @ 0x55d0] no` is only `no` for people.
fn without_place(line: &str) -> &str {
    match line.strip_prefix('[').and_then(|l| l.split_once("] ")) {
        Some((_, rest)) if !rest.is_empty() => rest,
        _ => line,
    }
}

/// How something ended that didn't work
#[derive(Debug, PartialEq)]
pub enum Failure {
    Cancelled,
    Error(String),
}

/// Stops, pauses and resumes what runs, from another thread
#[derive(Default)]
pub struct Control {
    is_cancelled: AtomicBool,
    child: Mutex<Option<Child>>,
}

impl Control {
    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
        self.with(|child| drop(child.kill()));
    }

    pub fn pause(&self, is_paused: bool) {
        let signal = if is_paused {
            libc::SIGSTOP
        } else {
            libc::SIGCONT
        };
        self.with(|child| {
            // One that has ended but wasn't waited for still has its number, so nobody else can get this.
            if let (Ok(None), Ok(id)) = (child.try_wait(), i32::try_from(child.id())) {
                // SAFETY: it only takes numbers.
                unsafe { libc::kill(id, signal) };
            }
        });
    }

    fn with(&self, f: impl FnOnce(&mut Child)) {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(child) = child.as_mut() {
            f(child);
        }
    }

    fn set(&self, child: Option<Child>) -> Option<Child> {
        let mut place = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *place, child)
    }

    /// Wait for it without keeping others from ending it.
    fn wait(&self) -> bool {
        loop {
            let mut status = None;
            self.with(|child| status = Some(child.try_wait()));
            match status {
                Some(Ok(Some(status))) => {
                    self.set(None);
                    return status.success();
                }
                Some(Ok(None)) => std::thread::sleep(Duration::from_millis(20)),
                Some(Err(_)) | None => return false,
            }
        }
    }
}

/// Run `ffmpeg`, and say how far it is: the time in the result up to which it is done.
pub fn run(
    args: &[OsString],
    control: &Control,
    tell: &mut dyn FnMut(Time),
) -> Result<(), Failure> {
    let error = |e: std::io::Error| Failure::Error(failed_to_start(&e));
    let mut child = command("ffmpeg")
        .map_err(Failure::Error)?
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(["-nostats", "-progress", "pipe:1"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(error)?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    control.set(Some(child));
    if control.is_cancelled() {
        // That was before there was anything to end.
        control.cancel();
    }
    let errors = std::thread::spawn(move || stderr.map(last_of).unwrap_or_default());
    if let Some(stdout) = stdout {
        let lines = BufReader::new(stdout).lines().map_while(Result::ok);
        lines.filter_map(|l| progress(&l)).for_each(tell);
    }
    let is_done = control.wait();
    let errors = errors.join().unwrap_or_default();
    match is_done {
        _ if control.is_cancelled() => Err(Failure::Cancelled),
        true => Ok(()),
        false => Err(Failure::Error(why(&errors))),
    }
}

/// The end of what it complains about. A damaged file can make it say a lot.
fn last_of(mut stream: impl std::io::Read) -> String {
    const MOST: usize = 32 * 1024;
    let mut text = Vec::new();
    let mut buffer = [0; 4096];
    while let Ok(count) = stream.read(&mut buffer)
        && count > 0
    {
        text.extend_from_slice(&buffer[..count]);
        if text.len() > 2 * MOST {
            text.drain(..text.len() - MOST);
        }
    }
    String::from_utf8_lossy(&text).into_owned()
}

/// A line that says how far it is
fn progress(line: &str) -> Option<Time> {
    let millionths: i64 = line.strip_prefix("out_time_us=")?.trim().parse().ok()?;
    Some(Time::from_seconds(millionths.max(0) as f64 / 1e6))
}

/// Run `ffmpeg` for what it writes to stdout, and give that to someone piece by piece until they have enough.
pub fn read(args: &[OsString], mut take: impl FnMut(&[u8]) -> bool) -> Result<(), String> {
    let mut child = command("ffmpeg")?
        .args(["-hide_banner", "-loglevel", "quiet", "-nostdin"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| failed_to_start(&e))?;
    if let Some(mut stdout) = child.stdout.take() {
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(count) = stdout.read(&mut buffer)
            && count > 0
        {
            if !take(&buffer[..count]) {
                let _ = child.kill();
                break;
            }
        }
    }
    child.wait().map(drop).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_can_do() {
        let list = "Encoders:\n V..... = Video\n ------\n V....D libx264    libx264 H.264\n\
                    \x20A....D aac   AAC\n .SC zscale  V->V  x\n";
        let found = names(list);
        assert!(found.contains("libx264") && found.contains("aac") && found.contains("zscale"));
        assert!(!found.contains("="));
    }

    #[test]
    fn how_far_it_is() {
        assert_eq!(progress("out_time_us=1500000"), Time::parse("1.5"));
        assert_eq!(progress("out_time_us=-20"), Some(Time::ZERO));
        for line in ["out_time_us=N/A", "frame=12", "progress=end", ""] {
            assert_eq!(progress(line), None, "{line}");
        }
    }

    #[test]
    fn why_it_failed() {
        let text =
            "[h264 @ 0x1] odd thing\n[out#0/mp4 @ 0x2] Nothing was written into output file\n";
        assert_eq!(why(text), "ffmpeg says: odd thing");
        assert!(why("av_interleaved_write_frame(): No space left on device").contains("full"));
        assert!(why("[vost#0:0 @ 0x5] Unknown encoder 'libx265'").contains("can’t do that"));
        assert_eq!(why("Conversion failed!"), "ffmpeg says: Conversion failed!");
        assert!(why("\n").contains("doesn’t say why"));
    }

    #[test]
    fn only_the_end_of_what_it_says() {
        let text = "x".repeat(200_000) + "end";
        let last = last_of(text.as_bytes());
        assert!(last.ends_with("end") && last.len() < 70_000);
    }

    #[test]
    fn nothing_runs_after_it_was_cancelled() {
        let control = Control::default();
        control.cancel();
        assert!(control.is_cancelled() && !control.wait());
        control.pause(true);
    }
}
