//! Programs of others that are run to do one thing. There is never a shell in between.

use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// More than that is an error.
const LARGEST: u64 = 64 * 1024 * 1024;

pub struct Done {
    pub is_right: bool,
    pub output: Vec<u8>,
    pub errors: String,
}

impl Done {
    /// The line that says most of what went wrong
    pub fn problem(&self) -> String {
        let mut lines = self.errors.lines().map(str::trim);
        let last = lines.rfind(|l| !l.is_empty()).unwrap_or("Unknown error");
        let last = last.strip_prefix("Error: ").unwrap_or(last);
        byo_kit::page::cut(&crate::model::shown(last), 400)
    }
}

/// Run something to its end, but not for longer than `patience`.
pub fn run(command: &mut Command, patience: Duration) -> io::Result<Done> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let output = child.stdout.take().map(read);
    let errors = child.stderr.take().map(read);
    let start = Instant::now();
    let mut pause = Duration::from_millis(2);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > patience {
            // Whoever it has started may still have its output open, so nobody waits for that.
            child.kill()?;
            child.wait()?;
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(100));
    };
    let all = |thread: Option<std::thread::JoinHandle<Vec<u8>>>| {
        let data = thread.and_then(|t| t.join().ok());
        data.unwrap_or_default()
    };
    Ok(Done {
        is_right: status.success(),
        output: all(output),
        errors: String::from_utf8_lossy(&all(errors)).into_owned(),
    })
}

/// Both have to be read at the same time, or the program would wait at some point.
fn read(from: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut data = Vec::new();
        if let Err(e) = from.take(LARGEST).read_to_end(&mut data) {
            tracing::warn!("can't read what a program says: {e}");
        }
        data
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_went_wrong() {
        let done = Done {
            is_right: false,
            output: Vec::new(),
            errors: "warning: x\nError: no such container\n\n".into(),
        };
        assert_eq!(done.problem(), "no such container");
    }
}
