//! Apps that are websites: with a window, an icon and shortcuts of their own, but without a browser around them.
//!
//! `byo-browser` makes them, with [`fetch::look`] and [`store::Store::install`], and `byo-web-app <id>` runs one. What it
//! shows is a `web-view`. See `apps/browser/BROWSER.md`.
#![cfg(any(target_os = "linux", target_os = "macos"))]

mod app;
mod draw;
pub mod fetch;
pub mod handlers;
mod icon;
pub mod manifest;
mod open;
mod page;
pub mod store;

use std::io;
use std::sync::mpsc;

use app::{Done, Start, WebApp, Work};
use byo::Command;
use byo_kit::out::SharedOut;
use store::Store;

enum Input {
    Commands(Vec<Command>),
    Done(Done),
    End,
}

/// What would keep the app waiting
fn work(work: Work) -> Done {
    match work {
        Work::Read(number, launch) => {
            let contents = open::read(&launch.files);
            Done::Read(number, launch, contents)
        }
        Work::Check(start, name) => Done::Checked(fetch::look(&start, &name)),
    }
}

pub fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let mut arguments = std::env::args().skip(1);
    let id = arguments.next().unwrap_or_default();
    let store = Store::of_user();
    if id == "--remove" {
        let id = arguments.next().unwrap_or_default();
        if let Err(error) = store.remove(&id) {
            tracing::error!("can't remove it: {error}");
            std::process::exit(1);
        }
        return;
    }
    let Some(app) = store.load(&id) else {
        tracing::error!("there is no such app. Usage: byo-web-app [--remove] <id>");
        std::process::exit(1);
    };
    let start = Start::of(arguments);
    let out = SharedOut::new(io::stdout());
    let (sender, inputs) = mpsc::channel();
    let to_us = sender.clone();
    let begin = move |what: Work| {
        let to_us = to_us.clone();
        std::thread::spawn(move || drop(to_us.send(Input::Done(work(what)))));
    };
    let mut app = WebApp::new(out, store, app, start, Box::new(begin));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    for input in inputs {
        match input {
            Input::Commands(commands) => commands.into_iter().for_each(|c| app.command(c)),
            Input::Done(done) => app.done(done),
            Input::End => break,
        }
        if app.is_over() {
            break;
        }
    }
}

#[cfg(test)]
mod tests;
