//! `whisper-cli` of whisper.cpp, with a model that is in a file here. It gets the sound through a pipe, so there is never a
//! file with it.
//!
//! It only knows whole recordings. While someone talks, it is started again and again for what was said so far, if this computer
//! is fast enough.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use byo_kit::tr;
use byo_kit::web::Stop;
use byo_speech::wav::{self, Sound};

use crate::engine::{Engine, Tell, clean};
use crate::listen::RATE;

/// It is an error to give it less than a second.
const LEAST: usize = RATE as usize * 5 / 4;

/// So much has to be new until it is asked again
const NEW: Duration = Duration::from_secs(1);

/// If it takes longer, what it says is too old to help anyone.
const SLOW: Duration = Duration::from_millis(2500);

/// It always looks at half a minute, which is so many steps. That takes most of the time, so it is less for a part of a
/// sentence: these for each second, and some more, as it makes things up otherwise.
const STEPS: usize = 1500;
const STEPS_A_SECOND: usize = 50;
const MORE_STEPS: usize = 256;

fn command(program: &Path, model: &Path, language: &str) -> Command {
    // All of them would make everything else slow.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let threads = threads.saturating_sub(2).clamp(1, 8).to_string();
    let mut command = Command::new(program);
    command.arg("--model").arg(model);
    command.args(["--language", language, "--threads", &threads]);
    command.args(["--no-timestamps", "--no-prints", "--file", "-"]);
    command
}

fn steps(samples: usize) -> usize {
    let own = (samples * STEPS_A_SECOND).div_ceil(RATE as usize);
    (own + MORE_STEPS).min(STEPS)
}

fn recording(mut samples: Vec<f32>) -> Vec<u8> {
    if samples.len() < LEAST {
        samples.resize(LEAST, 0.0);
    }
    wav::write(&Sound {
        rate: RATE,
        samples,
    })
}

pub struct Whisper {
    program: PathBuf,
    model: PathBuf,
    language: String,
    /// The sentence until now
    heard: Vec<f32>,
    /// How much of it there was when it was asked last
    asked: usize,
    /// How long that took
    took: Duration,
    /// Has the program for a part of a sentence, which ends if the whole sentence is there.
    hurry: Stop,
}

impl Whisper {
    pub fn new(program: &Path, model: &Path, language: &str, hurry: Stop) -> Self {
        Self {
            program: program.to_owned(),
            model: model.to_owned(),
            language: language.to_owned(),
            heard: Vec::new(),
            asked: 0,
            took: Duration::ZERO,
            hurry,
        }
    }

    fn is_time(&self) -> bool {
        let new = (self.heard.len() - self.asked) as f64 / f64::from(RATE);
        self.took <= SLOW && new >= NEW.max(self.took).as_secs_f64()
    }

    /// What it seems to be so far. `None` if something went wrong, or it was ended. The whole sentence says why.
    fn part(&self) -> Option<String> {
        let mut command = command(&self.program, &self.model, &self.language);
        command.args(["--audio-ctx", &steps(self.heard.len()).to_string()]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.stderr(Stdio::null()).spawn().ok()?;
        let (input, output) = (child.stdin.take()?, child.stdout.take()?);
        if !self.hurry.hold(child) {
            return None;
        }
        let sound = recording(self.heard.clone());
        let writer = std::thread::spawn(move || {
            let mut input = input;
            // It may have been ended.
            let _ = input.write_all(&sound);
        });
        let mut text = Vec::new();
        let read = { output }.read_to_end(&mut text);
        let status = self.hurry.end();
        let _ = writer.join();
        let is_fine = read.is_ok() && status.is_some_and(|s| s.success());
        is_fine.then(|| clean(&String::from_utf8_lossy(&text)))
    }
}

impl Engine for Whisper {
    fn hear(&mut self, samples: &[f32], is_behind: bool, tell: Tell) -> Result<(), String> {
        self.heard.extend_from_slice(samples);
        if is_behind || !self.is_time() {
            return Ok(());
        }
        self.asked = self.heard.len();
        let began = Instant::now();
        if let Some(text) = self.part() {
            self.took = began.elapsed();
            if !text.is_empty() {
                tell(text);
            }
        }
        Ok(())
    }

    fn end(&mut self, said: Vec<f32>, _: Tell) -> Result<String, String> {
        self.forget();
        recognize(&self.program, &self.model, &self.language, said)
    }

    fn forget(&mut self) {
        self.heard.clear();
        self.asked = 0;
    }
}

/// What was said. This takes a while. The error is for people.
fn recognize(
    program: &Path,
    model: &Path,
    language: &str,
    samples: Vec<f32>,
) -> Result<String, String> {
    let sound = recording(samples);
    let mut command = command(program, model, language);
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let child = command.stderr(Stdio::piped()).spawn();
    let mut child = child.map_err(|e| e.to_string())?;
    let input = child.stdin.take();
    // It may write something before it has read everything.
    let writer = std::thread::spawn(move || {
        if let Some(mut input) = input {
            // If this fails, the program says why.
            let _ = input.write_all(&sound);
        }
    });
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = writer.join();
    if output.status.success() {
        return Ok(clean(&String::from_utf8_lossy(&output.stdout)));
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    // There is nothing in it about what was said.
    tracing::error!("can't recognize speech: {}", errors.trim());
    let last = errors.lines().rfind(|l| !l.trim().is_empty());
    Err(last
        .unwrap_or(tr!("The speech recognizer quit unexpectedly."))
        .to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_it_is_started() {
        let command = command(Path::new("/w"), Path::new("/m.bin"), "de");
        let args: Vec<_> = command.get_args().map(|a| a.to_str().unwrap()).collect();
        let args = args.join(" ");
        assert!(
            args.starts_with("--model /m.bin --language de --threads "),
            "{args}"
        );
        assert!(
            args.ends_with("--no-timestamps --no-prints --file -"),
            "{args}"
        );
        assert_eq!(steps(RATE as usize * 2), 356);
        assert_eq!(steps(RATE as usize * 27), STEPS);
    }

    #[test]
    fn when_it_is_asked_for_a_part() {
        let none = Path::new("/nothing/there");
        let mut whisper = Whisper::new(none, none, "en", Stop::default());
        let second = vec![0.1; RATE as usize];
        let mut told = Vec::new();
        whisper
            .hear(&second[..100], false, &mut |t| told.push(t))
            .unwrap();
        assert_eq!(whisper.asked, 0);
        // There is more to do already.
        whisper.hear(&second, true, &mut |t| told.push(t)).unwrap();
        assert_eq!(whisper.asked, 0);
        whisper.hear(&[0.1], false, &mut |t| told.push(t)).unwrap();
        assert_eq!(whisper.asked, second.len() + 101);
        assert!(!whisper.is_time());
        // A slow computer isn't asked as often, or not at all.
        whisper.heard.extend(&second);
        assert!(whisper.is_time());
        whisper.took = Duration::from_millis(1500);
        assert!(!whisper.is_time());
        whisper.heard.extend(&second);
        assert!(whisper.is_time());
        whisper.took = SLOW * 2;
        assert!(!whisper.is_time());
        assert!(told.is_empty());
        let mut nobody = |_| ();
        assert!(whisper.end(second, &mut nobody).is_err());
        assert!(whisper.heard.is_empty());
    }
}
