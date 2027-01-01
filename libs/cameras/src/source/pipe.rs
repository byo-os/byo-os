//! Pictures that another program writes to its stdout, in the format of `yuv4mpeg`: a line that says how large they are, and a
//! short line before each of them. `ffmpeg` and GStreamer both write it, and so can many others.

use byo_kit::tr;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Instant;

use super::{Feed, LONGEST, WAIT};
use crate::frame::{Frame, length};

/// No camera has more pixels on a side.
const MOST: usize = 16_384;
/// A line is never longer.
const LINE: u64 = 1024;

pub struct Pipe {
    child: Child,
    frames: Receiver<Frame>,
    first: Option<Frame>,
    /// What it complains about
    errors: Option<JoinHandle<String>>,
    /// When the last one came
    last: Instant,
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Pipe {
    /// Start the program.
    pub fn start(command: &mut Command) -> std::io::Result<Self> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (output, errors) = (child.stdout.take(), child.stderr.take());
        // Only one waits. Later ones are read once that is taken, so that nothing gets old.
        let (sender, frames) = sync_channel(1);
        std::thread::spawn(move || {
            if let Some(output) = output {
                read(BufReader::with_capacity(1 << 20, output), &sender);
            }
        });
        let errors = std::thread::spawn(move || {
            let mut text = Vec::new();
            if let Some(errors) = errors {
                let _ = errors.take(64 * 1024).read_to_end(&mut text);
            }
            String::from_utf8_lossy(&text).into_owned()
        });
        Ok(Self {
            child,
            frames,
            first: None,
            errors: Some(errors),
            last: Instant::now(),
        })
    }

    /// Wait for the first picture. The error is what the program has written.
    pub fn begin(&mut self) -> Result<(), String> {
        match self.frames.recv_timeout(LONGEST) {
            Ok(frame) => {
                self.last = Instant::now();
                self.first = Some(frame);
                Ok(())
            }
            Err(RecvTimeoutError::Timeout) => Err(String::new()),
            Err(RecvTimeoutError::Disconnected) => Err(self.complaint()),
        }
    }

    fn complaint(&mut self) -> String {
        let _ = self.child.kill();
        let errors = self.errors.take();
        errors.and_then(|e| e.join().ok()).unwrap_or_default()
    }
}

impl Feed for Pipe {
    fn next(&mut self) -> Result<Option<Frame>, String> {
        if let Some(first) = self.first.take() {
            return Ok(Some(first));
        }
        match self.frames.recv_timeout(WAIT) {
            Ok(frame) => {
                self.last = Instant::now();
                Ok(Some(frame))
            }
            Err(RecvTimeoutError::Timeout) if self.last.elapsed() < LONGEST => Ok(None),
            Err(RecvTimeoutError::Timeout) => Err(tr!("The camera isn’t responding.").to_owned()),
            Err(RecvTimeoutError::Disconnected) => {
                tracing::warn!("a camera has ended: {}", self.complaint().trim());
                Err(tr!("The camera is no longer available.").to_owned())
            }
        }
    }
}

/// Until the program ends, or nobody wants any more
fn read(mut input: impl BufRead, sender: &SyncSender<Frame>) {
    let Some(Head { size, is_full }) = line(&mut input).and_then(|l| head(&l)) else {
        return;
    };
    let (width, height) = size;
    // Odd sizes have a color more than half of them.
    let (half, rows) = (width.div_ceil(2), height.div_ceil(2));
    while line(&mut input).is_some_and(|l| l.starts_with("FRAME")) {
        let mut pixels = vec![0; width * height + 2 * half * rows];
        if input.read_exact(&mut pixels).is_err() {
            return;
        }
        let frame = match pixels.len() == length(width, height) {
            true => Some(Frame {
                width,
                height,
                is_full,
                pixels,
            }),
            false => {
                let (y, colors) = pixels.split_at(width * height);
                let (u, v) = colors.split_at(half * rows);
                Frame::from_planes(size, is_full, [(y, width), (u, half), (v, half)])
            }
        };
        let Some(frame) = frame else {
            return;
        };
        if sender.send(frame).is_err() {
            return;
        }
    }
}

fn line(input: &mut impl BufRead) -> Option<String> {
    let mut line = Vec::new();
    input.take(LINE).read_until(b'\n', &mut line).ok()?;
    (line.pop() == Some(b'\n')).then(|| String::from_utf8_lossy(&line).into_owned())
}

#[derive(Debug, PartialEq)]
struct Head {
    size: (usize, usize),
    is_full: bool,
}

/// `None` if it is something that we haven't asked for
fn head(line: &str) -> Option<Head> {
    let mut words = line.split_whitespace();
    if words.next() != Some("YUV4MPEG2") {
        return None;
    }
    let (mut width, mut height, mut is_full, mut is_known) = (0, 0, false, true);
    for word in words {
        let (kind, value) = word.split_at_checked(1)?;
        match kind {
            "W" => width = value.parse().ok()?,
            "H" => height = value.parse().ok()?,
            // `420jpeg` and so on only say where the colors are between the pixels, but `420p10` has more bits.
            "C" => is_known = value.starts_with("420") && !value.starts_with("420p"),
            "X" => is_full |= value == "COLORRANGE=FULL",
            _ => {}
        }
    }
    // `420paldv` is one of those.
    is_known |= line.contains(" C420paldv");
    let is_right = |n: usize| (2..=MOST).contains(&n);
    (is_known && is_right(width) && is_right(height)).then_some(Head {
        size: (width, height),
        is_full,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_programs_write() {
        // GStreamer, and then ffmpeg
        let found = head("YUV4MPEG2 C420 W66 H34 Ip F30:1 A1:1").unwrap();
        assert_eq!((found.size, found.is_full), ((66, 34), false));
        let of_ffmpeg = "YUV4MPEG2 W64 H48 F25:1 Ip A1:1 C420jpeg XYSCSS=420JPEG XCOLORRANGE=FULL";
        assert!(head(of_ffmpeg).unwrap().is_full);
        for wrong in [
            "",
            "FRAME",
            "YUV4MPEG2 W64 H48 C444",
            "YUV4MPEG2 W64 H48 C420p10",
            "YUV4MPEG2 W64",
            "YUV4MPEG2 W99999 H48 C420",
        ] {
            assert_eq!(head(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn one_after_the_other() {
        let mut data = b"YUV4MPEG2 W2 H3 C420\n".to_vec();
        for i in 0..2 {
            data.extend(b"FRAME\n");
            data.extend([1, 2, 3, 4, 5, 6, 7, 70, 8, 80 + i]);
        }
        // The program was ended in between.
        data.extend(b"FRAME\n123");
        let (sender, frames) = sync_channel(5);
        read(&data[..], &sender);
        drop(sender);
        let all: Vec<_> = frames.iter().map(|f| f.pixels).collect();
        assert_eq!(all, [[1, 2, 3, 4, 7, 8], [1, 2, 3, 4, 7, 8]]);
    }

    #[test]
    fn a_program_that_fails() {
        let mut command = Command::new("sh");
        command.args(["-c", "echo no camera >&2; exit 1"]);
        let mut pipe = Pipe::start(&mut command).unwrap();
        assert_eq!(pipe.begin().unwrap_err().trim(), "no camera");
    }
}
