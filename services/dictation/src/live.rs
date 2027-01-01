//! A model that writes down what it hears at once, with sherpa-onnx. That runs in a program of its own, see `sherpa.rs`.

use byo_kit::{tr, tr_now};
use std::io::BufReader;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use crate::engine::{Engine, Tell, clean};
use crate::sherpa::{self, Line};

/// How long the end of a sentence can take, also if the model still has to be read
const PATIENCE: Duration = Duration::from_secs(60);

/// The other program, which ends with this
struct Running {
    child: Child,
    input: ChildStdin,
    lines: Receiver<Line>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Running {
    fn start(mut command: Command) -> Result<Self, String> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let gone = || tr!("The speech recognizer can’t be started.").to_owned();
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (input, output) = input.zip(output).ok_or_else(gone)?;
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in sherpa::lines(BufReader::new(output)) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            lines,
        })
    }
}

pub struct Live {
    library: PathBuf,
    model: PathBuf,
    language: String,
    running: Option<Running>,
    /// Which sentence it is, since the program was started
    number: u64,
    /// It has heard something of that one.
    has_begun: bool,
}

impl Live {
    pub fn new(library: PathBuf, model: PathBuf, language: String) -> Self {
        Self {
            library,
            model,
            language,
            running: None,
            number: 0,
            has_begun: false,
        }
    }

    fn command(&self) -> Result<Command, String> {
        let mut command = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        command.arg("--recognize").arg(&self.library);
        command.arg(&self.model).arg(&self.language);
        Ok(command)
    }

    fn running(&mut self) -> Result<&mut Running, String> {
        if self.running.is_none() {
            let new = Running::start(self.command()?)?;
            (self.number, self.has_begun) = (0, false);
            self.running = Some(new);
        }
        self.running.as_mut().ok_or_else(String::new)
    }

    /// It doesn't work any more. The next sentence begins with another one.
    fn broken(&mut self) -> String {
        let running = self.running.take();
        let why = running.and_then(|mut r| {
            // Then nothing more can come, and it can't take long to read what it said before.
            let _ = r.child.kill();
            r.lines.iter().find_map(|line| match line {
                // The other process doesn’t know the language.
                Line::Failed(why) => Some(tr_now!(&why).to_owned()),
                _ => None,
            })
        });
        why.unwrap_or_else(|| tr!("The speech recognizer quit unexpectedly.").to_owned())
    }
}

impl Engine for Live {
    fn prepare(&mut self) -> Result<(), String> {
        self.running().map(|_| ())
    }

    fn hear(&mut self, samples: &[f32], _: bool, tell: Tell) -> Result<(), String> {
        let running = self.running()?;
        if sherpa::write_samples(&mut running.input, samples).is_err() {
            return Err(self.broken());
        }
        let lines: Vec<Line> = running.lines.try_iter().collect();
        self.has_begun = true;
        let mut last = None;
        for line in lines {
            match line {
                Line::Part(number, text) if number == self.number => last = Some(text),
                Line::Failed(why) => {
                    self.running = None;
                    return Err(why);
                }
                // About a sentence that nobody wants to know any more
                Line::Part(..) | Line::Whole(..) => {}
            }
        }
        if let Some(text) = last.map(|t| clean(&t)).filter(|t| !t.is_empty()) {
            tell(text);
        }
        Ok(())
    }

    fn end(&mut self, _: Vec<f32>, tell: Tell) -> Result<String, String> {
        let number = self.number;
        let running = self.running()?;
        if sherpa::write_sign(&mut running.input, sherpa::END).is_err() {
            return Err(self.broken());
        }
        loop {
            match running.lines.recv_timeout(PATIENCE) {
                Ok(Line::Part(of, text)) if of == number => {
                    let text = clean(&text);
                    if !text.is_empty() {
                        tell(text);
                    }
                }
                Ok(Line::Whole(of, text)) if of == number => {
                    (self.number, self.has_begun) = (number + 1, false);
                    return Ok(clean(&text));
                }
                Ok(Line::Failed(why)) => {
                    self.running = None;
                    return Err(why);
                }
                Ok(_) => {}
                Err(_) => return Err(self.broken()),
            }
        }
    }

    fn forget(&mut self) {
        if !std::mem::take(&mut self.has_begun) {
            return;
        }
        self.number += 1;
        if let Some(running) = &mut self.running
            && sherpa::write_sign(&mut running.input, sherpa::FORGET).is_err()
        {
            self.running = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(script: &str) -> Live {
        let mut live = Live::new("/l".into(), "/m".into(), "de".into());
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        live.running = Some(Running::start(command).unwrap());
        live
    }

    #[test]
    fn what_it_says() {
        // It gets 8 samples and the end of a sentence, and then the end of another one.
        let mut live = running(
            "printf 'part 0 Guten\\nhello\\npart 0 Guten  Tag\\n'; head -c 40 >/dev/null; \
             printf 'whole 0 Guten Tag.\\n'; head -c 4 >/dev/null; printf 'whole 1 Ja\\n'; exec cat >/dev/null",
        );
        let mut told = Vec::new();
        live.hear(&[0.0; 8], false, &mut |t| told.push(t)).unwrap();
        let text = live.end(Vec::new(), &mut |t| told.push(t)).unwrap();
        assert_eq!(text, "Guten Tag.");
        assert_eq!(told.last().unwrap(), "Guten Tag");
        let mut nobody = |_| ();
        // Nothing was heard of the next one yet, so there is nothing to forget.
        live.forget();
        assert_eq!(live.end(Vec::new(), &mut nobody).unwrap(), "Ja");
        live.hear(&[0.0; 8], false, &mut nobody).unwrap();
        live.forget();
        assert_eq!((live.number, live.has_begun), (3, false));
    }

    #[test]
    fn if_it_fails() {
        let mut nobody = |_| ();
        let mut live = running("printf 'failed No model\\n'; exec cat >/dev/null");
        assert_eq!(live.end(Vec::new(), &mut nobody), Err("No model".into()));
        assert!(live.running.is_none());
        let command = running("exec cat >/dev/null").command().unwrap();
        let arguments: Vec<_> = command.get_args().collect();
        assert_eq!(arguments, ["--recognize", "/l", "/m", "de"]);
    }
}
