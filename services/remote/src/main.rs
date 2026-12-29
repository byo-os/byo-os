//! `byo-remote` keeps connections to other computers, for their apps and files. See `REMOTE.md`.
//!
//! `ssh` also starts it to ask for a password, as it can't show anything itself, and `./build.sh --helpers` to build the helper
//! for other systems.

use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use std::{io, thread};

use byo::Command;
use byo_kit::out::SharedOut;
use byo_kit::{component, folders};
use byo_peers::Asker;
use byo_remote::connection::{ASK, Change, Connection, Prepare};
use byo_remote::hosts::{Computer, Store};
use byo_remote::keys::{self, Files};
use byo_remote::peers;
use byo_remote::service::{Connect, Input, Links, Outside, Reach, Service};
use byo_remote::source::Source;
use byo_remote::ssh::{self, Why};
use byo_remote::terminals::Terminals;
use byo_remote::{door, entries, making};

/// How often to look whether something has changed in the folders that are shown
const LOOK: Duration = Duration::from_secs(5);

fn main() -> ExitCode {
    if let Ok(about) = std::env::var(ASK) {
        return ask(&about);
    }
    let words: Vec<_> = std::env::args_os().skip(1).collect();
    if let [flag, folder] = &words[..]
        && flag == "--helpers"
    {
        return making::main(Path::new(folder));
    }
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = channel();
    let out = SharedOut::new(io::stdout());
    let source = Arc::new(Source::new(out.clone()));
    source.start();
    listen(&sender);
    let ways = Ways {
        asker: peers::asker(out.clone()),
        files: Files::new(folders::state().join("byo-os/remote")),
        pipe: pipe_program(),
    };
    {
        let source = source.clone();
        thread::spawn(move || {
            loop {
                thread::sleep(LOOK);
                source.look();
            }
        });
    }
    {
        let (sender, source, out) = (sender.clone(), source.clone(), out.clone());
        let asker = ways.asker.clone();
        thread::spawn(move || {
            byo_kit::input::read(|mut commands| {
                commands.retain(|c| !asker.hear(c));
                let rest = files(&source, &out, commands);
                let _ = sender.send(Input::Commands(rest));
            });
            let _ = sender.send(Input::End);
        });
    }
    let home = folders::home();
    let store = Store::open(folders::config().join("byo-os/remote.toml"));
    let entries = entries::Entries::new(folders::data());
    let links = Links {
        reach: reacher(sender.clone(), ways.clone()),
        pipe: ways.pipe.clone(),
        files: ways.files.clone(),
        terminals: Terminals::new(&home, &folders::config()),
    };
    let outside = Outside {
        links,
        connect: connector(sender.clone(), ways),
        run: Box::new(move |id, line, task| {
            let sender = sender.clone();
            thread::spawn(move || {
                let tell = |step| drop(sender.send(Input::Step(id.clone(), step)));
                let done = task.run(&line, &tell);
                let _ = sender.send(Input::Done(id, done));
            });
        }),
        home,
    };
    let mut service = Service::new(out, source, store, entries, outside);
    loop {
        match inputs.recv_timeout(Duration::from_secs(1)) {
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return ExitCode::SUCCESS,
            Ok(input) => service.hear(input, Instant::now()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        service.tick(Instant::now());
    }
}

/// How linked devices are reached
#[derive(Clone)]
struct Ways {
    asker: Asker,
    files: Files,
    pipe: PathBuf,
}

impl Ways {
    /// What has to happen before `ssh` can connect to a device
    fn prepare(&self, device: &str, control: &Path) -> Prepare {
        let (ways, device, control) = (self.clone(), device.to_owned(), control.to_owned());
        Box::new(move |tell: &dyn Fn(Change)| {
            let user = keys::meet(&ways.asker, &ways.files, &device, &|| tell(Change::Asking))?;
            let options = ssh::linked(&device, &user, &ways.pipe, &ways.files);
            let options = options.ok_or(Why::Other)?;
            tell(Change::Known(user));
            Ok(ssh::master_linked(&options, &device, &control))
        })
    }
}

/// The program that comes with `byo-devices`, next to ours
fn pipe_program() -> PathBuf {
    const NAME: &str = "byo-devices-pipe";
    let own = std::env::current_exe().ok();
    let next = own.map(|own| own.with_file_name(NAME));
    let next = next.filter(|p| component::is_program(p));
    next.or_else(|| component::program(NAME))
        .unwrap_or_else(|| NAME.into())
}

fn reacher(sender: Sender<Input>, ways: Ways) -> Reach {
    Box::new(move |computer: &Computer, seq| {
        let (sender, ways, id) = (sender.clone(), ways.clone(), computer.id.clone());
        let device = computer.device.clone().unwrap_or_default();
        thread::spawn(move || {
            let asking = || drop(sender.send(Input::Asking(id.clone())));
            let result = keys::meet(&ways.asker, &ways.files, &device, &asking);
            let _ = sender.send(Input::Reached(id, seq, result));
        });
    })
}

/// Each attempt has a socket of its own, as the one before may still be there.
fn connector(sender: Sender<Input>, ways: Ways) -> Connect {
    let folder = door::folder();
    Box::new(move |computer, number, by_hand| {
        let control = match &folder {
            Ok(folder) => folder.join(format!("c{number}-{}", std::process::id())),
            Err(e) => {
                tracing::error!("there is no folder for sockets: {e}");
                return None;
            }
        };
        let (sender, id) = (sender.clone(), computer.id.clone());
        let tell = move |change: Change| {
            let _ = sender.send(Input::Change(id.clone(), number, change));
        };
        let device = computer.device.as_deref();
        let prepare = device.map(|device| ways.prepare(device, &control));
        Some(Connection::start(computer, control, by_hand, prepare, tell))
    })
}

/// Do what `byo-files` wants. Returns the rest.
fn files(source: &Arc<Source>, out: &SharedOut, commands: Vec<Command>) -> Vec<Command> {
    let is_ours = |id: &str| id.rsplit(':').next() == Some("main");
    let mut rest = Vec::new();
    for command in commands {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } if targets.iter().any(|t| is_ours(t)) => {
                let job = source.job(&props);
                let source = source.clone();
                // Each can take long, and none should have to wait for another one.
                thread::spawn(move || source.answer(kind.as_str(), seq, &props, job));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if is_ours(&target) => match kind.as_str() {
                "shown" => source.set_shown(&props),
                "cancel" => source.cancel(&props),
                _ => {}
            },
            Command::Event { kind, seq, .. } if kind.as_str() == "ping" => {
                out.batch(|em| em.ack("ping", seq, &[]));
            }
            other => rest.push(other),
        }
    }
    rest
}

/// Listen for `byo-remote-run`, and for questions of `ssh`.
fn listen(sender: &Sender<Input>) {
    let path = match door::socket() {
        Ok(path) => path,
        Err(e) => return tracing::error!("apps of other computers can't be shown: {e}"),
    };
    // One that was left by a crash
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(e) => return tracing::error!("can't listen at {}: {e}", path.display()),
    };
    let sender = sender.clone();
    thread::spawn(move || {
        for (number, stream) in listener.incoming().enumerate() {
            let Ok(stream) = stream else { continue };
            let Ok(ours) = stream.try_clone() else {
                continue;
            };
            let sender = sender.clone();
            let _ = sender.send(Input::Came(number, Box::new(ours)));
            thread::spawn(move || {
                door::read(&stream, |words| {
                    sender.send(Input::Said(number, words)).is_ok()
                });
                let _ = sender.send(Input::Left(number));
            });
        }
    });
}

/// Have the daemon ask for a password, or whatever else `ssh` wants to know. What we print is the answer.
fn ask(about: &str) -> ExitCode {
    let (computer, how) = about.split_once(' ').unwrap_or((about, "auto"));
    let hint = std::env::var("SSH_ASKPASS_PROMPT").unwrap_or_default();
    let prompt = std::env::args().nth(1).unwrap_or_default();
    let Ok(mut door) = door::socket().and_then(UnixStream::connect) else {
        return ExitCode::FAILURE;
    };
    if door::write(&mut door, &["ask", computer, how, &hint, &prompt]).is_err() {
        return ExitCode::FAILURE;
    }
    let mut answer = None;
    door::read(&door, |words| {
        if let [word, text] = &words[..]
            && word == "yes"
        {
            answer = Some(text.clone());
        }
        false
    });
    match answer {
        Some(answer) => {
            println!("{answer}");
            ExitCode::SUCCESS
        }
        None => ExitCode::FAILURE,
    }
}
