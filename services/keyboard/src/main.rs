//! The keyboard on the screen, for phones and whoever has no other one at hand. See `KEYBOARD.md`.

mod board;
mod desk;
mod draw;
mod field;
mod full;
mod layouts;
mod service;
mod tables;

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

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let mut service = Service::new(
        SharedOut::new(io::stdout()),
        layouts::of_keyboards(),
        layouts::language(),
    );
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
