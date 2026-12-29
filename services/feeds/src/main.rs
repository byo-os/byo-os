//! ```text
//! byo-buffer-feeds far <token> [--wayland] -- <command…>   run an app, and send what its buffers show
//! byo-buffer-feeds join <token>                            connect stdin and stdout with that
//! ```
//!
//! `byo-remote-helper` starts both on the other computer. They aren't meant to be started by people.

use std::io;
use std::process::ExitCode;

use byo_buffer_feeds::serve;

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(|w| &**w).collect();
    let result = match words[..] {
        ["far", token, "--wayland", "--", ref app @ ..] if !app.is_empty() => {
            serve::far(token, true, app)
        }
        ["far", token, "--", ref app @ ..] if !app.is_empty() => serve::far(token, false, app),
        ["join", token] => serve::join(token).map(|()| 0),
        _ => {
            println!("Sends what apps show to another computer with BYO/OS.");
            println!("Remote Apps there uses it over SSH. It isn’t started by hand.");
            Ok(0)
        }
    };
    match result {
        Ok(status) => ExitCode::from(status.clamp(0, 255) as u8),
        Err(e) => {
            eprintln!("byo-buffer-feeds: {e}");
            ExitCode::FAILURE
        }
    }
}
