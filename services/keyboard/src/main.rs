//! The keyboard on the screen, for phones and whoever has no other one at hand. See `KEYBOARD.md`.

mod board;
mod draw;
mod field;
mod layouts;
mod service;

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::Command;
use byo_kit::out::SharedOut;

use service::Service;

enum Input {
    Commands(Vec<Command>),
    End,
}

/// Which layouts the keyboards of this computer have, such as `de,us`
fn xkb() -> String {
    if let Ok(names) = std::env::var("XKB_DEFAULT_LAYOUT")
        && !names.is_empty()
    {
        return names;
    }
    let files = [
        "/etc/default/keyboard",
        "/etc/X11/xorg.conf.d/00-keyboard.conf",
    ];
    let texts = files.iter().filter_map(|f| std::fs::read_to_string(f).ok());
    let mut names = texts.filter_map(|text| layouts::in_file(&text).map(str::to_owned));
    names.next().unwrap_or_default()
}

fn language() -> String {
    let names = ["LC_ALL", "LC_MESSAGES", "LANG"].iter();
    let mut values = names.filter_map(|name| std::env::var(name).ok());
    values.find(|value| !value.is_empty()).unwrap_or_default()
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let mut service = Service::new(SharedOut::new(io::stdout()), xkb(), language());
    service.start();
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    loop {
        service.draw();
        let wait = service.next().map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => service.update(commands, Instant::now()),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => service.wait(Instant::now()),
        }
    }
}

#[cfg(test)]
mod tests;
