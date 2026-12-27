//! Programs of the system that are asked for something. No shell is in between, and what they say is only data.

use std::process::{Command, Stdio};
use std::time::Duration;

use tokio::sync::mpsc::UnboundedSender;

use crate::{Input, Shown};

/// What a program says, in English, or `None` if it isn't there or something went wrong.
pub fn ask(program: &str, arguments: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command.args(arguments).env("LC_ALL", "C");
    let output = command.stdin(Stdio::null()).output().ok()?;
    if !output.status.success() {
        tracing::debug!("{program} says {}", output.status);
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Look for something from time to time, on a thread of its own, and tell when it has changed. Returns a sender: with
/// each message, it looks again at once.
pub fn watch(
    name: &'static str,
    every: Duration,
    out: UnboundedSender<Input>,
    look: impl Fn() -> Vec<Shown> + Send + 'static,
) -> std::sync::mpsc::Sender<()> {
    use std::sync::mpsc::{RecvTimeoutError, channel};
    let (wake, woken) = channel::<()>();
    std::thread::spawn(move || {
        let mut last = Vec::new();
        loop {
            let now = look();
            if now != last {
                if out.send(Input::Others(name, now.clone())).is_err() {
                    return;
                }
                last = now;
            }
            match woken.recv_timeout(every) {
                // Many can come at once.
                Ok(()) => while woken.try_recv().is_ok() {},
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    wake
}
