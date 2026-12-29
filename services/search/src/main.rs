//! Finds files, and what apps have, for everyone. See `SEARCH.md`.
//!
//! It also starts itself with `--extract`, to read files without being able to do anything else.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use byo_kit::folders;
use byo_kit::out::SharedOut;
use byo_search::answering::Answering;
use byo_search::find::Live;
use byo_search::indexer::{Indexer, Order};
use byo_search::peers;
use byo_search::private::Private;
use byo_search::service::{Input, Outside, Service};
use byo_search::usage::Usage;
use byo_search::watching::Watcher;
use byo_search::worker::{self, Workers};

fn main() -> ExitCode {
    // Only this and nothing before it, as the one that reads files should know nothing.
    if std::env::args_os().nth(1).is_some_and(|a| a == "--extract") {
        return match worker::serve() {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("can't search: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let home = folders::home();
    // The index can be made again at any time, but not what someone has opened.
    let cache = folders::cache().join("byo-os/search");
    let data = folders::data().join("byo-os/search");
    let live = Arc::new(Live::new(&cache));
    let answering = Arc::new(Answering::new(
        live.clone(),
        // If it can't be kept, it is at least known for now.
        Usage::open(&data).or_else(|_| Usage::in_memory())?,
        Private::open(&cache)?,
        home.clone(),
    ));
    let (sender, inputs) = channel();
    let (orders, for_indexer) = channel();
    let indexer = Indexer::new(
        &cache,
        &home,
        live,
        Box::new(Workers::new(worker::own_program())),
    )?;
    let indexing = index(
        indexer,
        orders.clone(),
        for_indexer,
        sender.clone(),
        home.clone(),
    )?;
    let service = {
        let outside = Outside {
            ask: Arc::new(peers::ask),
            orders: orders.clone(),
            home,
        };
        Service::new(
            SharedOut::new(io::stdout()),
            sender.clone(),
            answering,
            outside,
        )
    };
    thread::spawn(move || {
        byo_kit::input::read(|commands| {
            let _ = sender.send(Input::Commands(commands));
        });
        let _ = sender.send(Input::End);
    });
    serve(service, &inputs);
    // What was read but not written down yet would have to be read again.
    let _ = orders.send(Order::Quit);
    let start = Instant::now();
    while !indexing.is_finished() && start.elapsed() < Duration::from_secs(1) {
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Start the thread that keeps the index
fn index(
    mut indexer: Indexer,
    orders: Sender<Order>,
    inputs: Receiver<Order>,
    sender: Sender<Input>,
    home: PathBuf,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new().name("index".into()).spawn(move || {
        indexer.watch(Watcher::new(&home, move |hint| {
            drop(orders.send(Order::Hint(hint)))
        }));
        let tell = |status| drop(sender.send(Input::Status(status)));
        if let Err(e) = indexer.run(&inputs, tell) {
            // Questions are still answered from what there is.
            tracing::error!("the index can't be kept: {e}");
        }
    })
}

fn serve(mut service: Service, inputs: &Receiver<Input>) {
    loop {
        let now = Instant::now();
        let next = service
            .next(now)
            .map_or(Duration::from_secs(3600), |at| at.duration_since(now));
        match inputs.recv_timeout(next) {
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(input) => service.hear(input, Instant::now()),
            Err(RecvTimeoutError::Timeout) => service.tick(Instant::now()),
        }
    }
}
