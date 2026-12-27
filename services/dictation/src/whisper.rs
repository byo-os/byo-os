//! The program that knows what was said: `whisper-cli` of whisper.cpp, with a model that is in a file here. It gets the sound
//! through a pipe, so there is never a file with it.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use byo_speech::wav::{self, Sound};

use crate::listen::RATE;

/// It is an error to give it less than a second.
const LEAST: usize = RATE as usize * 5 / 4;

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

/// What was said. This takes a while. The error is for people.
pub fn recognize(
    program: &Path,
    model: &Path,
    language: &str,
    mut samples: Vec<f32>,
) -> Result<String, String> {
    if samples.len() < LEAST {
        samples.resize(LEAST, 0.0);
    }
    let sound = wav::write(&Sound {
        rate: RATE,
        samples,
    });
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
        .unwrap_or("The speech recognizer quit unexpectedly.")
        .to_owned())
}

/// Only what was said, without what it writes about other sounds, such as `[BLANK_AUDIO]`, `(music)` or `*coughs*`
fn clean(text: &str) -> String {
    let mut out = String::new();
    // What ends the one that we are in
    let mut until: Option<char> = None;
    for c in text.chars() {
        match (until, c) {
            (Some(end), c) if c == end => until = None,
            (Some(_), _) => {}
            (None, '[') => until = Some(']'),
            (None, '(') => until = Some(')'),
            (None, '*') => until = Some('*'),
            (None, '♪' | '♫') => {}
            (None, c) if c.is_control() => out.push(' '),
            (None, c) => out.push(c),
        }
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    let out = words.join(" ");
    match out.chars().any(char::is_alphanumeric) {
        true => out,
        false => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_said() {
        assert_eq!(
            clean("\n And so, my fellow\n Americans.\n"),
            "And so, my fellow Americans."
        );
        for nothing in [
            " [BLANK_AUDIO]",
            "(upbeat music)\n",
            " *coughs*",
            " ♪ ♪",
            " ...",
            "",
        ] {
            assert_eq!(clean(nothing), "", "{nothing}");
        }
        assert_eq!(clean(" Hello [noise] there."), "Hello there.");
        assert_eq!(clean(" 東京です。"), "東京です。");
        assert_eq!(clean("a\u{1b}[31m b"), "a");
    }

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
    }
}
