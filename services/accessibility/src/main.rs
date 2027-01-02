//! What helps people to use this computer in other ways: a screen reader, Voice Control, Switch Control, larger things and so on.
//! See `ACCESSIBILITY.md`.

#[cfg(target_os = "linux")]
mod bus;
mod captions;
mod cues;
mod draw;
mod dwell;
mod focus;
mod head;
mod hover;
mod hub;
mod inspect;
mod look;
mod outline;
mod reader;
mod say;
mod scanning;
mod service;
mod settings;
mod voice;

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::Command;
use byo_kit::out::SharedOut;

pub enum Input {
    Commands(Vec<Command>),
    /// What an app of another desktop says about its window
    #[cfg(target_os = "linux")]
    Bus(hub::Ask, Vec<byo::Prop>),
    #[cfg(target_os = "linux")]
    Motion(byo_pads::sensors::Motion),
    Face(head::News),
    End,
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let mut service = service::Service::new(SharedOut::new(io::stdout()), sender.clone());
    service.start();
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    loop {
        service.draw();
        let now = Instant::now();
        let wait = service.next().map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(now)
        });
        let first = match inputs.recv_timeout(wait) {
            Ok(input) => Some(input),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let mut is_over = false;
        for input in first.into_iter().chain(inputs.try_iter()) {
            match input {
                Input::End => is_over = true,
                input => service.update(input),
            }
        }
        if is_over {
            break;
        }
        service.wait(Instant::now());
    }
}
