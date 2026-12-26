//! `ffmpeg`, which makes videos of what we record.
//!
//! It is a program and not a library: nothing has to be built or linked, it is the same on Linux
//! and macOS, and a video that it can't make doesn't take us down with it.

use std::io::{self, Read as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread::JoinHandle;

use byo_capture::program;

/// What to say if it isn't there
pub const MISSING: &str = match cfg!(target_os = "macos") {
    true => {
        "Recording the screen needs ffmpeg, which isn't installed. In a terminal: brew install ffmpeg"
    }
    false => {
        "Recording the screen needs ffmpeg, which isn't installed. Get it with your package manager, \
         such as with: sudo apt install ffmpeg"
    }
};

/// Those that we know, the best first, and how to get a good picture from them
const ENCODERS: [(&str, &[&str]); 4] = [
    // In the hardware of Macs. Text needs more than what it takes for films.
    (
        "h264_videotoolbox",
        &["-q:v", "65", "-allow_sw", "1", "-realtime", "1"],
    ),
    // With B-frames, files would say that they are shorter, as times between pictures differ a lot.
    (
        "libx264",
        &["-preset", "veryfast", "-crf", "20", "-bf", "0"],
    ),
    ("libopenh264", &["-b:v", "12M"]),
    ("mpeg4", &["-q:v", "3"]),
];

pub fn is_there() -> bool {
    program::find("ffmpeg").is_some()
}

/// Which encoder to use, from what `ffmpeg -encoders` writes
fn choose(list: &str) -> Option<(&'static str, &'static [&'static str])> {
    let names: Vec<_> = list
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect();
    let mut known = ENCODERS.into_iter();
    known.find(|(name, _)| names.contains(name))
}

pub struct Encoder {
    child: Child,
    /// It ends once this is closed.
    pub input: ChildStdin,
    /// What it complains about
    errors: JoinHandle<String>,
}

fn command() -> Result<Command, String> {
    let program = program::find("ffmpeg").ok_or(MISSING)?;
    let mut command = Command::new(program);
    command.args(["-hide_banner", "-loglevel", "error"]);
    Ok(command)
}

impl Encoder {
    /// Start one that writes to a file, which can be used up to the last seconds if anything
    /// ends too early.
    pub fn start(file: &Path) -> Result<Self, String> {
        let failed = |e: io::Error| format!("ffmpeg doesn't start: {e}");
        let list = command()?.arg("-encoders").stdin(Stdio::null()).output();
        let list = list.map_err(failed)?.stdout;
        let (encoder, options) = choose(&String::from_utf8_lossy(&list))
            .ok_or("This ffmpeg has no encoder for H.264 or MPEG-4")?;
        let mut command = command()?;
        // It doesn't wait to find out more about what we send.
        command.args(["-probesize", "1000000", "-analyzeduration", "0"]);
        command.args(["-f", "matroska", "-i", "pipe:0"]);
        command.args(["-map", "0:v", "-map", "0:a?"]);
        // Most players want even sizes, and take the colors of larger videos to be BT.709.
        command.args([
            "-vf",
            "scale=trunc(iw/2)*2:trunc(ih/2)*2:out_color_matrix=bt709:out_range=tv,format=yuv420p",
        ]);
        command.args(["-colorspace", "bt709", "-color_primaries", "bt709"]);
        command.args(["-color_trc", "bt709", "-color_range", "tv"]);
        command.args(["-fps_mode", "vfr", "-c:v", encoder]);
        command.args(options);
        command.args(["-c:a", "aac", "-b:a", "160k"]);
        command.args(["-cluster_time_limit", "2000", "-flush_packets", "1"]);
        command.args(["-f", "matroska", "-n"]).arg(file);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        let input = child.stdin.take().ok_or("ffmpeg has no input")?;
        let errors = child.stderr.take();
        let errors = std::thread::spawn(move || {
            let mut text = Vec::new();
            if let Some(errors) = errors {
                let _ = errors.take(64 * 1024).read_to_end(&mut text);
            }
            String::from_utf8_lossy(&text).into_owned()
        });
        Ok(Self {
            child,
            input,
            errors,
        })
    }

    /// Wait until everything is written.
    pub fn finish(self) -> Result<(), String> {
        let Self {
            mut child,
            input,
            errors,
        } = self;
        drop(input);
        let status = child.wait().map_err(|e| e.to_string())?;
        let errors = errors.join().unwrap_or_default();
        match status.success() {
            true => Ok(()),
            false => Err(why(&errors)),
        }
    }

    pub fn abort(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn why(errors: &str) -> String {
    let last = errors.lines().rfind(|l| !l.trim().is_empty());
    let last = last.unwrap_or("it doesn't say why");
    format!("ffmpeg has failed: {}", last.trim())
}

/// Make a file that everyone can play from one that was recorded. Nothing is encoded again. It has
/// its name only once it is complete.
pub fn convert(from: &Path, to: &Path) -> Result<(), String> {
    let new = to.with_extension("part");
    let output = command()?
        .arg("-i")
        .arg(from)
        .args(["-map", "0", "-c", "copy", "-movflags", "+faststart"])
        .args(["-f", "mp4", "-y"])
        .arg(&new)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg doesn't start: {e}"))?;
    let result = match output.status.success() {
        true => std::fs::rename(&new, to).map_err(|e| format!("The video can't be written: {e}")),
        false => Err(why(&String::from_utf8_lossy(&output.stderr))),
    };
    result.inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_encoder() {
        let list = " V..... = Video\n V....D libx264    libx264 H.264\n V.S... mpeg4   MPEG-4";
        assert_eq!(choose(list).unwrap().0, "libx264");
        assert_eq!(
            choose(" V.S... mpeg4rv x\n V.S... mpeg4   MPEG-4")
                .unwrap()
                .0,
            "mpeg4"
        );
        assert!(choose(" A....D aac  AAC").is_none());
    }

    #[test]
    fn what_it_complains_about() {
        assert_eq!(why("a\nb: no space\n\n"), "ffmpeg has failed: b: no space");
        assert!(why("").contains("doesn't say"));
    }
}
