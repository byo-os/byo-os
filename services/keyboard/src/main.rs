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
use byo_kit::component::list::own_folder;
use byo_kit::out::SharedOut;
use byo_kit::watch::Watch;

use service::Service;
use words::Library;

enum Input {
    Commands(Vec<Command>),
    /// The words of a language, unless there are none
    Words(String, Option<byo_words::Words>),
    /// Something in a folder with words, or with stickers, is different.
    Changed(Folder),
    End,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Folder {
    Words,
    Stickers,
}

/// A download changes many files. This is how long there is nothing new before they are read.
const SETTLED: Duration = Duration::from_secs(2);

fn watch(sender: &mpsc::Sender<Input>) -> Option<Watch> {
    let (sender, stickers) = (sender.clone(), stickers::folder());
    let of_stickers = stickers.clone();
    let mut watch = Watch::new(move |paths| {
        let is_sticker = |p: &std::path::PathBuf| p.starts_with(&of_stickers);
        let folder = match paths.iter().any(is_sticker) {
            true => Folder::Stickers,
            false => Folder::Words,
        };
        let _ = sender.send(Input::Changed(folder));
    })?;
    // The folder of the words is replaced as a whole.
    let words = words::folder();
    watch.folder(words.parent().unwrap_or(&words));
    watch.folder(&own_folder().join("dictionaries"));
    watch.folder(&stickers);
    Some(watch)
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let (loaded, changes) = (sender.clone(), sender.clone());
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
    let _watch = watch(&changes);
    let mut changed: Vec<(Folder, Instant)> = Vec::new();
    loop {
        let now = Instant::now();
        for (folder, _) in changed.extract_if(.., |(_, at)| *at <= now) {
            match folder {
                Folder::Words => service.reload(),
                Folder::Stickers => service.set_stickers(stickers::all(&stickers::folder())),
            }
        }
        service.draw();
        let next = changed
            .iter()
            .map(|(_, at)| *at)
            .chain(service.next())
            .min();
        let wait = next.map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => service.update(commands, Instant::now()),
            Ok(Input::Words(language, words)) => service.loaded(&language, words),
            Ok(Input::Changed(folder)) => {
                changed.retain(|(f, _)| *f != folder);
                changed.push((folder, Instant::now() + SETTLED));
            }
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => service.wait(Instant::now()),
        }
    }
    service.end();
}

#[cfg(test)]
mod tests;
