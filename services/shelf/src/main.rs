//! The shelf: a place at the edge of the screen that holds what someone drags until they drag it on. See `SHELF.md`.

mod draw;
mod kept;
mod settings;
mod shelf;

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo_kit::out::SharedOut;

use crate::shelf::Shelf;

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "shelf".into());
    let (sender, inputs) = mpsc::channel();
    let mut shelf = Shelf::new(SharedOut::new(io::stdout()), client);
    shelf.start();
    std::thread::spawn(move || {
        // The channel ends with this thread, and the program with the channel.
        byo_kit::input::read(|commands| drop(sender.send(commands)));
    });
    loop {
        let next = shelf.wait(Instant::now());
        match inputs.recv_timeout(next.min(Duration::from_secs(3600))) {
            Ok(commands) => shelf.input(commands, Instant::now()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;
