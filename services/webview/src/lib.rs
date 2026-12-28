//! Shows websites and other pages for everyone, as `web-view`, with the engine of Ladybird. See `WEBVIEW.md`.
//!
//! `byo-browser` still talks to the engine itself, with what is public here.
#![cfg(any(target_os = "linux", target_os = "macos"))]

pub mod address;
pub mod asks;
pub mod bridge;
pub mod cards;
pub mod downloads;
pub mod exchange;
pub mod extension;
pub mod fingers;
pub mod frames;
mod html;
pub mod hub;
pub mod keys;
pub mod launch;
mod place;
pub mod platform;
pub mod style;
pub mod theme;
pub mod url;
mod view;
mod webviews;
pub mod wire;
pub mod words;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{LazyLock, OnceLock};
use std::thread::JoinHandle;

use byo::Command;
use byo_kit::component;
use byo_kit::out::SharedOut;
use extension::{Extension, Role};
use hub::Engine;
use place::Place;
use theme::Look;
use webviews::{Started, WebViews};
use wire::Value;

enum Input {
    Commands(Vec<Command>),
    Started(u64, Result<Started, String>),
    /// What an engine says, with the number that it was started with
    Hub(u64, Option<(String, Value)>),
    /// What pages of installed apps say, with the same number
    Page(u64, bridge::News),
    /// About downloading the engine
    Component(component::News),
    End,
}

static INPUTS: OnceLock<Sender<Input>> = OnceLock::new();

/// Whether the system can take the network away from programs
static CAN_CUT_OFF: LazyLock<bool> = LazyLock::new(|| {
    let can = platform::can_cut_off();
    if !can {
        tracing::info!("documents are only kept from the network by the engine and by us");
    }
    can
});

fn tell(input: Input) {
    if let Some(inputs) = INPUTS.get() {
        let _ = inputs.send(input);
    }
}

fn start(
    run: u64,
    place: &Place,
    look: &Look,
    role: &Role,
    data: PathBuf,
    ending: Option<JoinHandle<()>>,
) -> Result<Started, String> {
    // Two with the same folder can't run at once.
    if let Some(ending) = ending {
        let _ = ending.join();
    }
    let hub = hub::find().ok_or_else(String::new)?;
    let (folder, temporary) = match place.folder(&data) {
        Some(folder) => {
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            (folder, None)
        }
        None => {
            let folder = place::temporary(&run.to_string()).map_err(|e| e.to_string())?;
            (folder.clone(), Some(folder))
        }
    };
    let arguments = [format!("--profile-path={}", folder.display())];
    // Private pages and documents never look like the desktop, so nothing is there that could.
    let to_us = move |news| tell(Input::Page(run, news));
    let extension = place
        .keeps()
        .then(|| Extension::try_write(&folder, look, role, to_us));
    let extension = extension.flatten();
    let is_cut_off = !place.has_network() && *CAN_CUT_OFF;
    let info = hub::info(look, &[]);
    let said = move |said| tell(Input::Hub(run, said));
    let result = hub::Hub::start(&hub, &arguments, &info, is_cut_off, extension, said)
        .map_err(|e| e.to_string())
        .and_then(|hub| {
            let state = hub
                .ask("initialize", record! {})
                .map_err(|e| e.to_string())?;
            for download in state.get("state").get("downloads").list() {
                hub.send(
                    "remove_inactive_download",
                    record! { id: download.get("id").id() },
                );
            }
            Ok(hub)
        });
    match result {
        Ok(hub) => Ok(Started {
            engine: Box::new(hub) as Box<dyn Engine + Send>,
            temporary,
        }),
        Err(error) => {
            if let Some(folder) = temporary {
                let _ = std::fs::remove_dir_all(folder);
            }
            Err(error)
        }
    }
}

pub fn main() {
    // The engine starts us again to talk to pages.
    if bridge::relay() {
        return;
    }
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let out = SharedOut::new(io::stdout());
    let (sender, inputs) = mpsc::channel();
    let _ = INPUTS.set(sender);
    std::thread::spawn(|| {
        byo_kit::input::read(|commands| tell(Input::Commands(commands)));
        tell(Input::End);
    });
    std::thread::spawn(place::tidy);
    let data = place::data_folder();
    let start_one = {
        let data = data.clone();
        move |run: u64, place: &Place, look: &Look, role: &Role, ending: Option<JoinHandle<()>>| {
            let (place, look, data) = (place.clone(), look.clone(), data.clone());
            let role = role.clone();
            std::thread::spawn(move || {
                tell(Input::Started(
                    run,
                    start(run, &place, &look, &role, data, ending),
                ));
            });
        }
    };
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "webview".into());
    let mut views = WebViews::new(out, client, data, Box::new(start_one));
    views.installer.tell(|news| tell(Input::Component(news)));
    loop {
        let wait = views.tick();
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => commands.into_iter().for_each(|c| views.command(c)),
            Ok(Input::Started(run, result)) => views.started(run, result),
            Ok(Input::Hub(run, Some((name, value)))) => views.heard(run, &name, &value),
            Ok(Input::Hub(run, None)) => views.lost(run),
            Ok(Input::Page(run, news)) => views.script_says(run, news),
            Ok(Input::Component(news)) => views.component_says(news),
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    views.quit();
}

#[cfg(test)]
mod tests;
