//! `byo-folders` shares folders with connected devices and people, who open them from afar or keep them on their devices. See
//! `FOLDERS.md`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use byo::{Command, Prop};
use byo_folders::afar::client::{Afar, Online, source};
use byo_folders::afar::notices;
use byo_folders::afar::used::Used;
use byo_folders::config::Folders;
use byo_folders::leave::Copies;
use byo_folders::manager::{self, Do, Handle};
use byo_folders::service::{Input, Service, Work};
use byo_folders::store::Keys;
use byo_kit::folders;
use byo_kit::out::{SharedOut, val};
use byo_kit::props::get;
use byo_kit::watch::Watch;
use byo_transfer::door::{Doors, LINK, What, serve};

struct Real {
    handle: Handle,
    afar: Arc<Afar>,
    keys: Keys,
    /// Where encrypted copies of others are
    hosted: PathBuf,
}

impl Work for Real {
    fn manage(&self, what: Do) {
        self.handle.tell(what);
    }

    fn set_online(&self, all: Vec<Online>) {
        self.afar.set_online(all);
    }

    fn password(&self, folder: &str, device: &str) -> Option<String> {
        self.keys.find(folder, device)
    }

    fn delete(&self, path: PathBuf) {
        // The path is from a file that people can change.
        if path.parent() != Some(self.hosted.as_path()) || path.file_name().is_none() {
            return;
        }
        thread::spawn(move || {
            // Syncthing has to let go of it first.
            thread::sleep(Duration::from_secs(10));
            if let Err(e) = fs::remove_dir_all(&path) {
                tracing::warn!("can't delete {}: {e}", path.display());
            }
        });
    }
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = channel();
    let out = SharedOut::new(io::stdout());
    let doors = Arc::new(Doors::new(out.clone()));
    let state = folders::data().join("byo-os/folders");
    if let Err(e) = folders::make_private(&state) {
        tracing::error!("can't make {}: {e}", state.display());
        return ExitCode::FAILURE;
    }
    let config = folders::config().join("byo-os/folders.toml");
    let list = Arc::new(Folders::open(config.clone(), folders::home()));
    {
        let sender = sender.clone();
        list.listen(move || sender.send(Input::Changed).is_ok());
    }
    let _watch = watch(&config, &list);
    let source = source(out.clone());
    source.start();
    let shares = sender.clone();
    let afar = Afar::new(
        source,
        doors.clone(),
        Box::new(move |device, all| {
            let _ = shares.send(Input::Shares(device.to_owned(), all));
        }),
    );
    read(sender.clone(), doors.clone(), afar.clone());
    let news = sender;
    let tell = Box::new(move |what| drop(news.send(Input::Tell(what))));
    let (handle, thread) = manager::start(list.clone(), doors.clone(), state.clone(), tell);
    {
        let (list, link) = (list.clone(), doors.clone());
        let used = Used::new(move |device: &str| {
            link.say(
                "used",
                LINK,
                &[val("device", device), val("feature", "shares")],
            );
        });
        serve(doors.clone(), What::Shares, move |peer, stream| {
            notices::answer(&peer, &list, &used, stream);
        });
    }
    for what in [What::Sync, What::Store] {
        let handle = handle.clone();
        serve(doors.clone(), what, move |peer, stream| {
            handle.answer(&peer, what, stream);
        });
    }
    let work = Real {
        handle: handle.clone(),
        afar,
        keys: Keys(state.join("keys")),
        hosted: state.join("hosted"),
    };
    let copies = Copies::open(state.join("copies.json"));
    let mut service = Service::new(out, work, list, state.join("told"), copies);
    loop {
        match inputs.recv_timeout(Duration::from_secs(1)) {
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(input) => service.hear(input, Instant::now()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        service.tick(Instant::now());
    }
    // The Syncthings write what they know before they end.
    handle.tell(Do::Stop);
    let _ = thread.join();
    ExitCode::SUCCESS
}

/// Read the list again if someone has changed the file.
fn watch(config: &Path, list: &Arc<Folders>) -> Option<Watch> {
    let (path, list) = (config.to_owned(), list.clone());
    let mut watch = Watch::new(move |paths: Vec<PathBuf>| {
        if paths.is_empty() || paths.contains(&path) {
            list.read_again();
        }
    })?;
    let folder = config.parent()?;
    let _ = fs::create_dir_all(folder);
    watch.folder(folder);
    Some(watch)
}

fn read(sender: Sender<Input>, doors: Arc<Doors>, afar: Arc<Afar>) {
    thread::spawn(move || {
        byo_kit::input::read(|commands| {
            let mut rest = Vec::new();
            for command in commands {
                match command {
                    Command::Response { seq, props, .. } => doors.answer(seq, props),
                    other => rest.extend(files(&afar, other)),
                }
            }
            if !rest.is_empty() {
                let _ = sender.send(Input::Commands(rest));
            }
        });
        let _ = sender.send(Input::End);
    });
}

/// Do what `byo-files` wants of the folders of others. Returns what is something else.
fn files(afar: &Arc<Afar>, command: Command) -> Option<Command> {
    let is_source = |id: &str| id.rsplit(':').next() == Some("main");
    match command {
        Command::Request {
            kind,
            seq,
            targets,
            props,
        } if targets.iter().any(|t| is_source(t)) => {
            let job = afar.source.job(&props);
            let afar = afar.clone();
            // Each can take long, and none should have to wait for another one.
            thread::spawn(move || afar.source.answer(kind.as_str(), seq, &props, job));
        }
        Command::Message {
            kind,
            target,
            props,
            ..
        } if is_source(&target) => match kind.as_str() {
            "shown" => {
                afar.source.set_shown(&props);
                afar.set_shown(&places(&props));
            }
            "cancel" => afar.source.cancel(&props),
            _ => {}
        },
        other => return Some(other),
    }
    None
}

fn places(props: &[Prop]) -> Vec<&str> {
    let all = get(props, "places").unwrap_or_default().split('\n');
    all.filter(|p| !p.is_empty()).collect()
}
