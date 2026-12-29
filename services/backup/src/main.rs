//! `byo-backup` makes backups of the home folder with restic, shows what is in them, and stores those of others. See
//! `BACKUP.md`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{fs, io, thread};

use byo::Command;
use byo_backup::config::{Files, Offer};
use byo_backup::disk;
use byo_backup::door::{self, Limit};
use byo_backup::engine::{self, Engine};
use byo_backup::hosting::{self, Hosting, Order, Want};
use byo_backup::jobs::{Hands, Work};
use byo_backup::link::Link;
use byo_backup::look::Lists;
use byo_backup::password::Passwords;
use byo_backup::service::{Input, Outside, Service};
use byo_backup::source::{Mount, Source};
use byo_backup::work::Tools;
use byo_kit::folders;
use byo_kit::out::SharedOut;

/// How long to wait at the end for what is still running. restic ends within a second or two if it is asked to.
const PATIENCE: Duration = Duration::from_secs(8);

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |n| n.as_secs())
}

struct World {
    hands: Hands,
    hosting: Hosting,
    limit: Limit,
    sender: Sender<Input>,
    /// Is given to all threads, so that nobody else has it once they are done.
    busy: Arc<()>,
}

impl Outside for World {
    fn begin(&self, work: Work) {
        let (hands, sender, busy) = (self.hands.clone(), self.sender.clone(), self.busy.clone());
        thread::spawn(move || {
            // A `Sender` can be used by several threads.
            let tell = |now| drop(sender.send(Input::Going(now)));
            let done = hands.run(work, &tell);
            if let Some(done) = done {
                let _ = sender.send(Input::Done(done));
            }
            drop(busy);
        });
    }

    fn mount(&self, mounts: Vec<Mount>) {
        self.hands.source.set(mounts);
    }

    fn set_tools(&self, tools: Option<Tools>) {
        self.hands.source.set_tools(tools);
    }

    fn set_limit(&self, rate: u64) {
        self.limit.set(rate);
    }

    fn update(&self, offers: &[Offer]) -> Vec<String> {
        self.hosting.update(offers, Instant::now())
    }

    fn know(&self, names: &BTreeMap<String, String>, sealed: &BTreeMap<String, String>) {
        self.hosting.know(names, sealed);
    }

    fn order(&self, offer: &str, order: &Order) -> bool {
        self.hosting.order(offer, order)
    }

    fn delete(&self, offer: &Offer) {
        self.hosting.delete(offer);
    }

    fn folder(&self, offer: &Offer) -> PathBuf {
        self.hosting.folder(offer)
    }
}

/// Finds restic, and only asks it for its version if it is another one than before.
fn finder(link: Link, limit: Limit, sockets: PathBuf) -> impl Fn() -> Option<Tools> + Send + Sync {
    type Known = Option<((PathBuf, SystemTime), Tools)>;
    let known: Mutex<Known> = Mutex::default();
    let cache = folders::cache().join("byo-os/backup");
    let folder = folders::state().join("byo-os/backup/running");
    move || {
        let program = engine::find()?;
        let time = fs::metadata(&program).ok()?.modified().ok()?;
        let key = (program, time);
        let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, tools)) = known.as_ref().filter(|(k, _)| *k == key) {
            return Some(tools.clone());
        }
        let engine = Engine::new(key.0.clone(), &cache).ok()?;
        folders::keep_private(&folder).ok()?;
        let link = link.clone();
        let tools = Tools {
            engine,
            dial: Arc::new(move |device: &str, want: &Want| link.open(device, want.args(), || ())),
            find_disk: disk::find,
            limit: limit.clone(),
            sockets: sockets.clone(),
            folder: folder.clone(),
        };
        *known = Some((key, tools.clone()));
        Some(tools)
    }
}

/// Do what `byo-files` wants. Returns the rest.
fn files(source: &Source, commands: Vec<Command>) -> Vec<Command> {
    let is_source = |id: &str| id.rsplit(':').next() == Some("main");
    let mut rest = Vec::new();
    for command in commands {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } if targets.iter().any(|t| is_source(t)) => {
                let work = source.begin(&props);
                let source = source.clone();
                // Each can take long, and none should have to wait for another one.
                thread::spawn(move || source.answer(kind.as_str(), seq, &props, work));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if is_source(&target) => {
                // What is shown doesn't matter, as nothing in a snapshot ever changes.
                if kind.as_str() == "cancel" {
                    source.cancel(&props);
                }
            }
            other => rest.push(other),
        }
    }
    rest
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let sockets = match door::folder() {
        Ok(folder) => folder,
        Err(e) => {
            tracing::error!("there is no folder for sockets: {e}");
            return ExitCode::FAILURE;
        }
    };
    let (sender, inputs) = channel();
    let out = SharedOut::new(io::stdout());
    let source = Source::new(
        out.clone(),
        Lists::new(folders::cache().join("byo-os/backup/lists")),
    );
    source.start();
    let link = Link::new(out.clone());
    {
        let (sender, source, link) = (sender.clone(), source.clone(), link.clone());
        thread::spawn(move || {
            byo_kit::input::read(|mut commands| {
                commands.retain(|c| !link.hear(c));
                let _ = sender.send(Input::Commands(files(&source, commands)));
            });
            let _ = sender.send(Input::End);
        });
    }
    let data = folders::data().join("byo-os");
    let news = sender.clone();
    let hosting = Hosting::new(
        hosting::program(),
        data.join("backup-stores"),
        sockets.clone(),
        Arc::new(move |new| drop(news.send(Input::News(new)))),
    );
    let has_offers = Arc::new(AtomicBool::new(false));
    {
        let (hosting, has_offers) = (hosting.clone(), has_offers.clone());
        link.serve(
            move || has_offers.load(Ordering::Relaxed),
            move |incoming| hosting.take(incoming),
        );
    }
    let limit = Limit::default();
    let busy = Arc::new(());
    let world = World {
        hands: Hands {
            out: out.clone(),
            source,
            link: link.clone(),
            tools: Arc::new(finder(link, limit.clone(), sockets.clone())),
        },
        hosting: hosting.clone(),
        limit,
        sender,
        busy: busy.clone(),
    };
    let files = Files::new(
        &folders::config().join("byo-os"),
        &folders::state().join("byo-os/backup"),
    );
    let passwords = Passwords::new(&data.join("backup"));
    let mut service = Service::new(out, world, files, passwords, now());
    let mut end: Option<Instant> = None;
    loop {
        match inputs.recv_timeout(Duration::from_secs(1)) {
            Ok(input) => {
                let is_end = matches!(input, Input::End);
                service.hear(input, now());
                if is_end {
                    end = Some(Instant::now() + PATIENCE);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        match end {
            // What restic has written until now isn't lost, and it removes its lock.
            Some(end) if Arc::strong_count(&busy) <= 2 || Instant::now() > end => break,
            Some(_) => {}
            None => {
                service.tick(now());
                has_offers.store(service.has_offers(), Ordering::Relaxed);
            }
        }
    }
    // The stores end when nobody can tell them anything any more.
    hosting.update(&[], Instant::now());
    let _ = fs::remove_dir_all(&sockets);
    ExitCode::SUCCESS
}
