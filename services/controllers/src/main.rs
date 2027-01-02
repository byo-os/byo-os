//! Controllers of games, real ones and one on the screen. See `CONTROLLERS.md`.

mod foreign;
mod games;
#[cfg(target_os = "linux")]
mod input_event;
mod navigate;
mod pointer;
mod real;
mod screen;
mod service;
mod setup;

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::Command;
use byo_kit::out::SharedOut;

use service::Service;

pub enum Input {
    Commands(Vec<Command>),
    Real(real::News),
    /// How this device itself is turned
    #[cfg(target_os = "linux")]
    Motion(byo_pads::sensors::Motion),
    End,
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let mut service = Service::new(SharedOut::new(io::stdout()), sender.clone());
    service.start();
    let real = sender.clone();
    let devices = real::Devices::new(Arc::new(move |news| drop(real.send(Input::Real(news)))));
    // The rules for a device that has just been connected sometimes come late.
    let mut looks_at = Some(Instant::now() + Duration::from_secs(1));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    loop {
        service.draw();
        let now = Instant::now();
        if looks_at.is_some_and(|at| at <= now) {
            looks_at = devices.look_again().then(|| now + Duration::from_secs(2));
        }
        let next = service.next().into_iter().chain(looks_at).min();
        let wait = next.map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(now)
        });
        let first = match inputs.recv_timeout(wait) {
            Ok(input) => Some(input),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // Sticks say a lot. Only draw once all of it is heard.
        let mut is_over = false;
        for input in first.into_iter().chain(inputs.try_iter()) {
            match input {
                Input::End => is_over = true,
                input => service.update(input, Instant::now()),
            }
        }
        if is_over {
            break;
        }
        service.wait(Instant::now());
    }
    service.end();
}
