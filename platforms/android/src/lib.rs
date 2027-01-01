//! The host for Android. Nearly all of it is in Kotlin (`host`), and this is the engine and the programs below that. See
//! `README.md`.
#![cfg(target_os = "android")]

mod bridge;
mod log;

pub use bridge::loaded;

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufWriter};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::thread;

use byo::pipes::Program;
use byo_engine::{Options, Session};
use byo_orchestrator::{config::Config, threads};

/// What the generated library has in it
struct App {
    session: &'static str,
    programs: &'static [(&'static str, Program)],
    look: &'static str,
}

static APP: OnceLock<App> = OnceLock::new();

thread_local! {
    /// That of the main thread, as everything about windows is there
    static ENGINE: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// Do something with the engine. `None` if there is none, or if it is asking the host for something right now.
fn with_engine<T>(run: impl FnOnce(&mut Session) -> T) -> Option<T> {
    ENGINE.with(|engine| engine.try_borrow_mut().ok()?.as_mut().map(run))
}

/// Start the orchestrator and the engine, with a pipe in each direction. The variables with the folders have to be there.
fn start(types: &str, font: &str, arguments: Vec<String>) -> Result<(), String> {
    let app = APP.get().ok_or("no app is loaded")?;
    let mut config = Config::parse(app.session).map_err(|e| e.to_string())?;
    config.pass_arguments(arguments);
    let (input, to_engine) = io::pipe().map_err(|e| e.to_string())?;
    let (from_engine, output) = io::pipe().map_err(|e| e.to_string())?;
    let from_engine = File::from(OwnedFd::from(from_engine));
    let to_engine = File::from(OwnedFd::from(to_engine));
    let run = move || {
        let code = threads::run(config, app.programs, from_engine, to_engine);
        // The process can't just end here, as the system would take that for a crash.
        bridge::ended(code.unwrap_or_else(|e| {
            eprintln!("byo-host-android: {e}");
            1
        }));
    };
    // As much as a main thread has
    let thread = thread::Builder::new().name("orchestrator".into());
    thread
        .stack_size(8 << 20)
        .spawn(run)
        .map_err(|e| e.to_string())?;
    let session = Session::new(Options {
        input: Box::new(input),
        // Every message ends with a flush.
        output: Box::new(BufWriter::new(output)),
        wake: Box::new(bridge::wake),
        types: types.split_whitespace().map(str::to_owned).collect(),
        widgets: Box::new(bridge::Sizes),
        font: (!font.is_empty()).then(|| font.to_owned()),
        assets: std::env::var_os("BYO_ASSETS").map(PathBuf::from),
    });
    ENGINE.with(|engine| engine.replace(Some(session)));
    Ok(())
}
