//! Shows what is in archives as if they were folders, takes files out of them, and makes new ones.
//! See `ARCHIVES.md`.

mod create;
mod edit;
mod extract;
mod formats;
mod job;
mod libarchive;
mod names;
mod service;
mod store;
#[cfg(test)]
mod tests;
mod tree;
mod trouble;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;
use std::{io, thread};

use byo::Command;
use byo_kit::out::{SharedOut, val};
use byo_kit::watch::Watch as Watcher;
use service::{Service, Watch};
use store::{Store, cache_folder, clean_up};

/// How long to wait for more changes, as programs often write a file in several steps
const CALM: Duration = Duration::from_millis(300);

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    limit_memory();
    let cache = cache_folder();
    clean_up(&cache);
    let (watch, told) = channel();
    let out = SharedOut::new(io::stdout());
    let store = Store::new(cache.clone());
    let service = Arc::new(Service::new(store, out.clone(), watch.clone()));
    byo_kit::formats::observe(&out);
    service.start();
    {
        let service = service.clone();
        thread::spawn(move || watch_folders(&service, watch, &told));
    }
    byo_kit::input::read(|commands| {
        for command in commands {
            handle(&service, &out, command);
        }
    });
    let _ = std::fs::remove_dir_all(cache);
}

fn handle(service: &Arc<Service>, out: &SharedOut, command: Command) {
    match command {
        Command::Request {
            kind, seq, props, ..
        } if kind.as_str() != "expand" => {
            let job = service.job(&props);
            let service = service.clone();
            // Each can take long, and none should have to wait for another one.
            thread::spawn(move || service.answer(kind.as_str(), seq, &props, job));
        }
        Command::Request { kind, seq, .. } => {
            let error = [val("error", "unhandled")];
            out.batch(|em| em.response(kind.as_str(), seq, &error));
        }
        Command::Message { kind, props, .. } => match kind.as_str() {
            "shown" => {
                service.show(&props);
                let service = service.clone();
                thread::spawn(move || service.show_mounts());
            }
            "cancel" => service.cancel(&props),
            _ => {}
        },
        Command::Event { kind, seq, .. } => {
            out.batch(|em| em.ack(kind.as_str(), seq, &[]));
        }
        _ => {}
    }
}

/// Look again at the archives that are shown when something in their folders has changed.
fn watch_folders(service: &Service, sender: Sender<Watch>, told: &Receiver<Watch>) {
    let watcher = Watcher::new(move |_| drop(sender.send(Watch::Changed)));
    let Some(mut watcher) = watcher else {
        return;
    };
    let mut watched: Vec<PathBuf> = Vec::new();
    while let Ok(first) = told.recv() {
        let mut next = Some(first);
        let mut has_changed = false;
        while let Some(watch) = next {
            match watch {
                Watch::Folders(new) => follow(&mut watcher, &mut watched, new),
                Watch::Changed => has_changed = true,
            }
            next = told.recv_timeout(CALM).ok();
        }
        if has_changed {
            service.show_mounts();
        }
    }
}

fn follow(watcher: &mut Watcher, watched: &mut Vec<PathBuf>, new: Vec<PathBuf>) {
    for folder in watched.iter().filter(|f| !new.contains(f)) {
        watcher.forget(folder);
    }
    for folder in new.iter().filter(|f| !watched.contains(f)) {
        watcher.folder(folder);
    }
    *watched = new;
}

/// An archive can say that it needs any amount of memory. It is better if we end, and start again,
/// than if that slows everything else down.
#[cfg(target_os = "linux")]
fn limit_memory() {
    use rustix::process::{Resource, Rlimit, setrlimit};
    let limit = Rlimit {
        current: Some(4 << 30),
        maximum: Some(4 << 30),
    };
    if let Err(e) = setrlimit(Resource::As, limit) {
        tracing::warn!("can't limit memory: {e}");
    }
}

#[cfg(not(target_os = "linux"))]
fn limit_memory() {}
