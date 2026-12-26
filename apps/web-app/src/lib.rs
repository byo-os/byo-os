//! Apps that are websites: with a window, an icon and shortcuts of their own, but without a browser around them.
//!
//! `byo-browser` makes them, with [`fetch::look`] and [`store::Store::install`], and `byo-web-app <id>` runs one. What it
//! shows is a `web-view`. See `apps/browser/BROWSER.md`.
#![cfg(any(target_os = "linux", target_os = "macos"))]

mod app;
mod draw;
pub mod fetch;
mod icon;
pub mod manifest;
mod page;
pub mod store;

use std::io;

use app::WebApp;
use byo_kit::out::SharedOut;
use store::Store;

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
    let shortcut = arguments.next();
    let out = SharedOut::new(io::stdout());
    let mut app = WebApp::new(out, store, app, shortcut.as_deref());
    byo_kit::input::read(|commands| {
        commands.into_iter().for_each(|c| app.command(c));
        if app.is_over() {
            std::process::exit(0);
        }
    });
}

#[cfg(test)]
mod tests;
