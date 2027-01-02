//! A web browser: the engine of Ladybird, with windows of ours. See `BROWSER.md`.
#![cfg(any(target_os = "linux", target_os = "macos"))]

mod browser;
mod draw;
mod phone;
mod places;
mod settings;
mod swipe;
mod tab;

// What the browser and the daemon for `web-view` have in common
use byo_webview::{
    address, asks, bridge, cards, downloads, exchange, extension, fingers, frames, hub, keys, over,
    platform, record, theme, wire,
};

use std::io;
use std::sync::OnceLock;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Instant;

use browser::Browser;
use byo::Command;
use byo_kit::component;
use byo_kit::out::SharedOut;
use byo_web_app::fetch::{Found, look};
use extension::{Extension, Role};
use hub::Hub;
use theme::Look;
use wire::Value;

enum Input {
    Commands(Vec<Command>),
    /// What the engine says, with the number of the process that said it, as there can be a new one
    Hub(u64, Option<(String, Value)>),
    /// What a page says that wants to be installed, with the same number
    Page(u64, bridge::News),
    /// About downloading the engine
    Component(component::News),
    /// What a website would be as an app, with the number of the question
    Examined(u64, Result<Found, String>),
    End,
}

static INPUTS: OnceLock<Sender<Input>> = OnceLock::new();

/// Ask a website what it would be as an app.
fn examine(number: u64, url: String, title: String) {
    std::thread::spawn(move || {
        let result = look(&url, &title);
        if let Some(inputs) = INPUTS.get() {
            let _ = inputs.send(Input::Examined(number, result));
        }
    });
}

pub fn main() {
    // The engine starts us again to talk to pages.
    if bridge::relay() {
        return;
    }
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let out = SharedOut::new(io::stdout());
    let (sender, inputs) = mpsc::channel();
    let _ = INPUTS.set(sender.clone());
    let data = byo_kit::folders::data().join("byo-os/browser");
    let profile = data.join("ladybird");
    let to_us = sender.clone();
    let number = std::rc::Rc::new(std::cell::Cell::new(0_u64));
    let current = number.clone();
    let start = move |look: &Look| -> Result<Box<dyn hub::Engine>, String> {
        let path = hub::find().ok_or_else(String::new)?;
        std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
        number.set(number.get() + 1);
        let (id, to_us) = (number.get(), to_us.clone());
        let arguments = [format!("--profile-path={}", profile.display())];
        let for_pages = to_us.clone();
        let extension = Extension::try_write(&profile, look, &Role::Browser, move |news| {
            drop(for_pages.send(Input::Page(id, news)));
        });
        let hub = Hub::start(
            &path,
            &arguments,
            &hub::info(look, &[]),
            false,
            extension,
            move |said| drop(to_us.send(Input::Hub(id, said))),
        );
        Ok(Box::new(hub.map_err(|e| e.to_string())?))
    };
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    let client = std::env::var("BYO_CLIENT").unwrap_or_default();
    let mut browser = Browser::new(out, client, places::Places::load(data), Box::new(start));
    browser.installer.tell(|news| {
        if let Some(inputs) = INPUTS.get() {
            let _ = inputs.send(Input::Component(news));
        }
    });
    browser.examine = examine;
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let wants_settings = arguments.iter().any(|a| a == "--settings");
    let is_private = arguments.iter().any(|a| a == "--private");
    let urls: Vec<String> = arguments
        .into_iter()
        .filter(|a| !a.starts_with("--"))
        .map(|a| match std::path::absolute(&a) {
            Ok(path) if path.exists() => address::of_file(&path.to_string_lossy()),
            _ => a,
        })
        .collect();
    // What the desktop looks like comes at once, and the engine should know it from the start.
    let until = Instant::now() + std::time::Duration::from_millis(60);
    while let Ok(input) = inputs.recv_timeout(until.saturating_duration_since(Instant::now())) {
        match input {
            Input::Commands(commands) => commands.into_iter().for_each(|c| browser.command(c)),
            Input::End => return,
            _ => {}
        }
    }
    browser.start();
    if wants_settings {
        browser.show_settings("");
    } else if urls.is_empty() && browser.windows.is_empty() {
        browser.open_first(is_private);
    }
    browser.open_all(&urls, "");
    while browser.is_needed() {
        let wait = browser.tick();
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => commands.into_iter().for_each(|c| browser.command(c)),
            Ok(Input::Hub(id, said)) if id == current.get() => match said {
                Some((name, value)) => browser.heard(&name, &value),
                None => browser.lost(),
            },
            Ok(Input::Page(id, news)) if id == current.get() => browser.script_says(news),
            Ok(Input::Hub(..) | Input::Page(..)) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::Component(news)) => browser.component_says(news),
            Ok(Input::Examined(number, result)) => browser.examined(number, result),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;
