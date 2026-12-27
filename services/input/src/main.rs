//! Input methods for Korean, Japanese and Chinese, and what changes between them. See `INPUT_METHODS.md`.

mod draw;
mod engine;
mod fetch;
mod hangul;
mod japanese;
mod korean;
mod pinyin;
mod place;
mod punctuation;
mod reading;
mod service;
mod sources;
mod words;
mod zhuyin;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::Command;
use byo_kit::component::Job;
use byo_kit::out::SharedOut;

use service::{Progress, Service, Work};
use words::Opened;

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    Opened(u64, Box<Opened>),
    Fetched(u64, Progress),
    FetchEnded(u64, Result<(), String>),
    End,
}

/// How often dictionaries were opened and downloaded. What was begun before the last one doesn't count any more.
#[derive(Clone, Default)]
struct Counts {
    loads: Arc<AtomicU64>,
    fetches: Arc<AtomicU64>,
}

fn next(count: &AtomicU64) -> u64 {
    count.fetch_add(1, Ordering::Relaxed) + 1
}

fn is_last(number: u64, count: &AtomicU64) -> bool {
    number == count.load(Ordering::Relaxed)
}

/// What is done in threads
struct Worker {
    inputs: Sender<Input>,
    counts: Counts,
    fetch: Option<Job>,
}

/// Where data of all programs is
fn data() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"))
}

/// What was chosen, in files that only this program has
fn learned() -> PathBuf {
    data().join("byo-os/input")
}

impl Work for Worker {
    fn load(&mut self, is_fuzzy: bool) {
        let (number, inputs) = (next(&self.counts.loads), self.inputs.clone());
        std::thread::spawn(move || {
            let folder = data().join("byo/input");
            let opened = Opened::from_folder(&folder, &learned(), is_fuzzy);
            // Nobody listens any more if everything ends.
            let _ = inputs.send(Input::Opened(number, Box::new(opened)));
        });
    }

    fn fetch(&mut self) {
        let number = next(&self.counts.fetches);
        let (inputs, end) = (self.inputs.clone(), self.inputs.clone());
        let started = fetch::start(
            move |progress| drop(inputs.send(Input::Fetched(number, progress))),
            move |result| drop(end.send(Input::FetchEnded(number, result))),
        );
        match started {
            Ok(fetch) => self.fetch = Some(fetch),
            Err(e) => drop(
                self.inputs
                    .send(Input::FetchEnded(number, Err(e.to_string()))),
            ),
        }
    }

    fn stop_fetching(&mut self) {
        // What it says from now on is about nothing.
        next(&self.counts.fetches);
        if let Some(fetch) = self.fetch.take() {
            fetch.stop();
        }
    }

    fn forget(&mut self) {
        for name in [
            "japanese.txt",
            "chinese-simplified.txt",
            "chinese-traditional.txt",
        ] {
            let path = learned().join(name);
            if let Err(e) = std::fs::remove_file(path)
                && e.kind() != io::ErrorKind::NotFound
            {
                tracing::error!("can't forget what is in {name}: {e}");
            }
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let counts = Counts::default();
    let worker = Worker {
        inputs: sender.clone(),
        counts: counts.clone(),
        fetch: None,
    };
    let mut service = Service::new(SharedOut::new(io::stdout()), Box::new(worker));
    service.start();
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    loop {
        service.draw();
        let wait = service.next().map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => service.update(commands),
            Ok(Input::Opened(number, opened)) if is_last(number, &counts.loads) => {
                service.loaded(opened.into_words());
            }
            Ok(Input::Fetched(number, progress)) if is_last(number, &counts.fetches) => {
                service.fetched(progress);
            }
            Ok(Input::FetchEnded(number, result)) if is_last(number, &counts.fetches) => {
                service.fetch_ended(result);
            }
            Ok(Input::Opened(..) | Input::Fetched(..) | Input::FetchEnded(..)) => {}
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => service.wait(Instant::now()),
        }
    }
}

#[cfg(test)]
mod tests;
