//! A web browser: the engine of Ladybird, with windows of ours. See `BROWSER.md`.
#![cfg(any(target_os = "linux", target_os = "macos"))]

mod address;
mod asks;
mod browser;
mod draw;
mod frames;
mod hub;
mod keys;
mod places;
mod platform;
mod tab;
mod theme;
mod wire;

use std::io;
use std::path::PathBuf;
use std::process::{Command as Program, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Instant;

use browser::{Browser, Look};
use byo::Command;
use byo_kit::out::SharedOut;
use hub::Hub;
use wire::Value;

enum Input {
    Commands(Vec<Command>),
    /// What the engine says, with the number of the process that said it, as there can be a new one
    Hub(u64, Option<(String, Value)>),
    Fetched(Result<(), String>),
    End,
}

static INPUTS: OnceLock<Sender<Input>> = OnceLock::new();

/// Download the engine, which takes a while.
fn fetch() {
    std::thread::spawn(|| {
        let script = Program::new("sh")
            .arg("-c")
            .arg(include_str!("../engine/fetch.sh"))
            .stdin(Stdio::null())
            .output();
        let result = match script {
            Ok(output) if output.status.success() => Ok(()),
            Ok(output) => {
                let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
                tracing::error!("can't download the engine: {said}");
                Err(said.lines().last().unwrap_or("It didn’t work.").to_owned())
            }
            Err(error) => Err(error.to_string()),
        };
        if let Some(inputs) = INPUTS.get() {
            let _ = inputs.send(Input::Fetched(result));
        }
    });
}

fn folder(name: &str, default: &str) -> PathBuf {
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(default);
    std::env::var_os(name).map_or_else(home, PathBuf::from)
}

pub fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let out = SharedOut::new(io::stdout());
    let (sender, inputs) = mpsc::channel();
    let _ = INPUTS.set(sender.clone());
    let data = folder("XDG_DATA_HOME", ".local/share").join("byo-os/browser");
    let profile = data.join("ladybird");
    let to_us = sender.clone();
    let number = std::rc::Rc::new(std::cell::Cell::new(0_u64));
    let current = number.clone();
    let start = move |look: &Look| {
        let path = hub::find().ok_or_else(String::new)?;
        std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
        number.set(number.get() + 1);
        let (id, to_us) = (number.get(), to_us.clone());
        let arguments = [format!("--profile-path={}", profile.display())];
        let hub = Hub::start(
            &path,
            &arguments,
            &hub::info(look.is_dark, &[]),
            move |said| drop(to_us.send(Input::Hub(id, said))),
        );
        hub.map(|hub| Box::new(hub) as Box<dyn browser::Engine>)
            .map_err(|e| e.to_string())
    };
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    let client = std::env::var("BYO_CLIENT").unwrap_or_default();
    let mut browser = Browser::new(out, client, places::Places::load(data), Box::new(start));
    browser.fetch = fetch;
    let arguments: Vec<String> = std::env::args().skip(1).collect();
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
    if urls.is_empty() && browser.windows.is_empty() {
        let n = browser.open_window(is_private);
        browser.open(n, None, "");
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
            Ok(Input::Hub(..)) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::Fetched(result)) => browser.fetched(result),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;
