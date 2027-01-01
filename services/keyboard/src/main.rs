//! The keyboard on the screen, for phones and whoever has no other one at hand. See `KEYBOARD.md`.

mod board;
mod desk;
mod draw;
mod field;
mod full;
mod large;
mod layouts;
mod mods;
mod pads;
mod service;
mod settings;
mod stickers;
mod tables;
mod track;
mod words;

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::Command;
use byo_kit::out::SharedOut;

use service::Service;
use words::Library;

enum Input {
    Commands(Vec<Command>),
    /// The words of a language, unless there are none
    Words(String, Option<byo_words::Words>),
    End,
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let loaded = sender.clone();
    let load = move |language: String| {
        let sender = loaded.clone();
        std::thread::spawn(move || {
            let words = words::read(&language);
            let _ = sender.send(Input::Words(language, words));
        });
    };
    let library = Library::new(Box::new(load), Some(Library::usual_file()));
    let mut service = Service::new(
        SharedOut::new(io::stdout()),
        layouts::of_keyboards(),
        layouts::language(),
        library,
    );
    service.set_emoji(words::emoji());
    service.set_stickers(stickers::all(&stickers::folder()));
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
            Ok(Input::Words(language, words)) => service.loaded(&language, words),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => service.wait(Instant::now()),
        }
    }
    service.end();
}

#[cfg(test)]
mod tests;
