use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::Command;
use byo_inference::service::{Service, load, typing_model};
use byo_kit::component::list::own_folder;
use byo_kit::out::SharedOut;
use byo_kit::watch::Watch;

enum Input {
    Commands(Vec<Command>),
    /// Something in the folder of the models is different.
    Changed,
    End,
}

/// A download changes many files. This is how long there is nothing new before they are looked at.
const SETTLED: Duration = Duration::from_secs(1);

/// More threads than that would only wait for each other, and keep a whole computer busy.
const MOST_THREADS: usize = 4;

/// candle takes a thread for each core otherwise, and can only be told in this way.
fn limit_threads() {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    for name in ["RAYON_NUM_THREADS", "CANDLE_NUM_THREADS"] {
        if std::env::var_os(name).is_none() && cores > MOST_THREADS {
            // SAFETY: this is the start of `main`, so there are no other threads yet.
            unsafe { std::env::set_var(name, MOST_THREADS.to_string()) };
        }
    }
}

fn main() {
    limit_threads();
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let changes = sender.clone();
    let models = own_folder().join("language-models");
    let watch = Watch::new({
        let models = models.clone();
        move |paths| {
            if paths.iter().any(|p| p.starts_with(&models)) {
                let _ = changes.send(Input::Changed);
            }
        }
    });
    let mut watch = watch;
    let mut watch_all = move || {
        if let Some(watch) = &mut watch {
            // Each model is a folder that is replaced as a whole.
            watch.folder(&own_folder());
            watch.folder(&models);
            watch.folder(&models.join("typing"));
        }
    };
    watch_all();
    let mut service = Service::new(SharedOut::new(io::stdout()), typing_model(), Box::new(load));
    service.start();
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    let mut looks_at: Option<Instant> = None;
    loop {
        let wait = looks_at.map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => service.update(commands),
            Ok(Input::Changed) => looks_at = Some(Instant::now() + SETTLED),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if looks_at.take().is_some() {
                    // There may be folders now that weren't there before.
                    watch_all();
                    service.look();
                }
            }
        }
    }
}
