//! Lets another computer see and control this one, over SSH. See `REMOTE-HOST.md`.
//!
//! - Without arguments, it is what `ssh` runs for `byo-remote-desktop`: it only connects that with one of the two below.
//! - With `--share`, it is a daemon of a desktop, which someone there can share.
//! - With `--session`, it is the same for a session of its own, which nobody sees but whoever is connected.

mod agent;
mod door;
mod places;
mod screen;
mod session;
mod stream;

use std::process::ExitCode;

use byo_remote_frames::messages::Kind;

fn main() -> ExitCode {
    // stdout is for the protocol, or for the other computer.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .init();
    let argument = std::env::args().nth(1);
    let result = match argument.as_deref() {
        None => door::run(),
        Some("--share") => agent::run(Kind::Share),
        Some("--session") => agent::run(Kind::Session),
        Some(_) => {
            eprintln!("Usage: byo-remote-host [--share | --session]");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}
