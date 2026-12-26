//! The clipboard: what was copied stays after its program has ended (`keeper.rs`), and what was copied before
//! can be found again (`service.rs`). See `system/compositor/CLIPBOARD.md` and `CLIPBOARD_HISTORY.md`.

mod history;
mod keeper;
mod picker;
mod service;
mod store;

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use byo_kit::out::SharedOut;

use crate::service::{Input, Service};

/// In seconds since 1970
fn clock() -> i64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, |t| t.as_secs() as i64)
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "clipboard".into());
    let (sender, inputs) = mpsc::channel();
    let commands = sender.clone();
    let out = SharedOut::new(io::stdout());
    let mut service = Service::new(out, client, store::folder(), service::pictures(sender));
    service.start();
    std::thread::spawn(move || {
        byo_kit::input::read(|all| drop(commands.send(Input::Commands(all))));
        let _ = commands.send(Input::Gone);
    });
    loop {
        let next = service.wait(Instant::now(), clock());
        let input = match inputs.recv_timeout(next.min(Duration::from_secs(3600))) {
            Ok(Input::Gone) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(input) => input,
            Err(RecvTimeoutError::Timeout) => continue,
        };
        service.set_time(Instant::now(), clock());
        service.input(input);
    }
}

#[cfg(test)]
mod tests;
