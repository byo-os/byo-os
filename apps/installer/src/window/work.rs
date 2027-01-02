//! What needs more rights than the window has, and what it has to remember until the session has started again.

use byo_kit::tr;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;

use byo_kit::{component, files, folders, plain};

use super::Input;
use crate::plan::Plan;

const PROGRAM: &str = "byo-install-system";

fn program() -> Command {
    // polkit only knows it by its whole path.
    let program = component::program(PROGRAM).unwrap_or_else(|| PathBuf::from(PROGRAM));
    let mut command = Command::new("pkexec");
    command.arg(program);
    command
}

/// Start it, and tell about it until it has ended.
pub fn install(plan: &Plan, inputs: Sender<Input>) {
    let plan = serde_json::to_string(plan).unwrap_or_default();
    std::thread::spawn(move || {
        let done = run(&plan, &inputs);
        drop(inputs.send(Input::Ended(done)));
    });
}

fn run(plan: &str, inputs: &Sender<Input>) -> Result<(), String> {
    let mut command = program();
    command.arg("--install").stdin(Stdio::piped());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let wrong = |e: std::io::Error| {
        tr!(
            "The installer can’t be started: {reason}",
            reason = e.to_string()
        )
    };
    let mut child = command.spawn().map_err(wrong)?;
    if let Some(mut stdin) = child.stdin.take() {
        // If it has ended already, it says why.
        let _ = stdin.write_all(plan.as_bytes());
    }
    // An error is a line or two, so this doesn't fill up while the other one is read.
    let stderr = child.stderr.take();
    for line in child
        .stdout
        .take()
        .into_iter()
        .flat_map(|o| BufReader::new(o).lines())
    {
        let Ok(line) = line else { break };
        drop(said(&line).map(|input| inputs.send(input)));
    }
    let mut text = String::new();
    if let Some(mut stderr) = stderr {
        let _ = stderr.read_to_string(&mut text);
    }
    match child.wait() {
        Ok(status) if status.success() => Ok(()),
        _ if text.trim().is_empty() => Err(tr!("The installation ended unexpectedly.").to_owned()),
        _ => Err(plain::lines(text.trim(), 1000)),
    }
}

/// A line of the program that installs
fn said(line: &str) -> Option<Input> {
    if let Some(name) = line.strip_prefix("==> ") {
        return Some(Input::Step(name.to_owned()));
    }
    match line.strip_prefix("percent ")? {
        "unknown" => Some(Input::Percent(None)),
        percent => Some(Input::Percent(Some(percent.parse().ok()?))),
    }
}

/// Use another layout, which starts the session again. Only if that fails, this says something.
pub fn set_keyboard(keyboard: &str, inputs: Sender<Input>) {
    let mut command = program();
    command.args(["--keyboard", keyboard]).stdin(Stdio::null());
    std::thread::spawn(move || {
        let why = match command.output() {
            Ok(done) if done.status.success() => return,
            Ok(done) => String::from_utf8_lossy(&done.stderr).trim().to_owned(),
            Err(e) => e.to_string(),
        };
        drop(inputs.send(Input::Keyboard(why)));
    });
}

pub fn restart() {
    if let Err(e) = Command::new("systemctl").arg("reboot").spawn() {
        tracing::error!("can't restart: {e}");
    }
}

fn file() -> PathBuf {
    folders::state().join("byo-os/installer")
}

pub fn remember(language: &str) {
    if let Err(e) = files::store(&file(), language.as_bytes()) {
        tracing::warn!("can't remember the language: {e}");
    }
}

pub fn forget() {
    let _ = std::fs::remove_file(file());
}

/// The language that was chosen before the session started again. It is forgotten then.
pub fn remembered() -> Option<String> {
    let text = read(&file());
    if text.is_some() {
        forget();
    }
    text
}

fn read(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    Some(text.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_says() {
        assert!(matches!(said("==> Copying"), Some(Input::Step(name)) if name == "Copying"));
        assert!(matches!(said("percent 40"), Some(Input::Percent(Some(40)))));
        assert!(matches!(
            said("percent unknown"),
            Some(Input::Percent(None))
        ));
        assert!(said("percent x").is_none());
        assert!(said("anything").is_none());
    }
}
