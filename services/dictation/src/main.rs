//! Writes what someone says into the field that has the focus. See `DICTATION.md`.

mod consent;
mod draw;
mod engine;
mod listen;
mod live;
mod online;
mod service;
mod sherpa;
mod whisper;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::Command;
use byo_capture::sound::{self, Choice, Stream};
use byo_kit::address::Address;
use byo_kit::component::list::{find, own_folder};
use byo_kit::out::SharedOut;
use byo_kit::web::Stop;
use byo_kit::{files, folders};
use byo_speech::setup;

use engine::{Engine, Said, ToDo, With};
use live::Live;
use online::Online;
use service::{Service, Work};
use whisper::Whisper;

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    Opened(u64, Result<Stream, String>),
    Heard(u64, sound::Heard),
    /// About the sentence with that number
    Said(u64, Said),
    Setup(setup::Said),
    End,
}

/// What is done in threads. The microphone is on as long as someone has its `Stream`, which is the main loop.
struct Worker {
    inputs: Sender<Input>,
    to_do: Sender<ToDo>,
    /// Has what is done for a part of a sentence, which is over once the whole one is there.
    hurry: Stop,
    /// It is told to let go of the microphone.
    deaf: Sender<()>,
}

impl Work for Worker {
    fn listen(&mut self, run: u64) {
        let inputs = self.inputs.clone();
        std::thread::spawn(move || {
            let heard = inputs.clone();
            // Nobody listens any more if everything ends.
            let tell = move |what| drop(heard.send(Input::Heard(run, what)));
            let result = sound::start(&Choice::Default, tell);
            let _ = inputs.send(Input::Opened(run, result));
        });
    }

    fn deafen(&mut self) {
        let _ = self.deaf.send(());
    }

    fn prepare(&mut self, with: With) {
        self.act(ToDo::Prepare(with));
    }

    fn rest(&mut self) {
        self.act(ToDo::Rest);
    }

    fn begin(&mut self, index: u64, with: With) {
        self.act(ToDo::Begin(index, with));
    }

    fn more(&mut self, index: u64, samples: Vec<f32>) {
        self.act(ToDo::More(index, samples));
    }

    fn end(&mut self, index: u64, samples: Vec<f32>) {
        self.act(ToDo::End(index, samples));
        self.hurry.kill();
    }

    fn forget(&mut self, index: u64) {
        self.act(ToDo::Forget(index));
        self.hurry.kill();
    }

    fn tools(&self, model: &str) -> Option<(PathBuf, PathBuf)> {
        let program = find("whisper")?.path()?;
        let model = own_folder()
            .join("speech-models")
            .join(model)
            .join("model.bin");
        model.is_file().then_some((program, model))
    }

    fn live_tools(&self, model: &str) -> Option<(PathBuf, PathBuf)> {
        let entry = find("sherpa-onnx")?;
        // Only this one, as another version could be different inside.
        let folder = own_folder().join(entry.there);
        let name = match cfg!(target_os = "macos") {
            true => "libsherpa-onnx-c-api.dylib",
            false => "libsherpa-onnx-c-api.so",
        };
        let library = folder.join(name);
        let model = own_folder()
            .join("speech-models")
            .join(format!("live-{model}"));
        (library.is_file() && model.is_dir()).then_some((library, model))
    }

    fn key(&self, address: &Address) -> String {
        let key = std::fs::read_to_string(key_file(address)).unwrap_or_default();
        let key = key.trim();
        match online::is_key(key) {
            true => key.to_owned(),
            false => String::new(),
        }
    }

    fn set_key(&mut self, address: &Address, key: &str) -> io::Result<()> {
        let path = key_file(address);
        match key {
            "" => match std::fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
            key => files::store(&path, key),
        }
    }

    fn tell(&self) -> setup::Tell {
        let inputs = self.inputs.clone();
        Arc::new(move |said| drop(inputs.send(Input::Setup(said))))
    }
}

impl Worker {
    fn act(&self, what: ToDo) {
        // It is only gone if everything ends.
        let _ = self.to_do.send(what);
    }
}

/// Where the key for a server is. Only the user can read it.
fn key_file(address: &Address) -> PathBuf {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '-';
    let name = address.origin().replace(|c: char| !is_plain(c), "_");
    (folders::data().join("byo-os/dictation")).join(format!("{name}.key"))
}

fn make(with: &With, hurry: &Stop) -> Box<dyn Engine> {
    match with.clone() {
        With::Whisper {
            program,
            model,
            language,
        } => Box::new(Whisper::new(&program, &model, &language, hurry.clone())),
        With::Live {
            library,
            model,
            language,
        } => Box::new(Live::new(library, model, language)),
        With::Online {
            address,
            key,
            model,
            language,
        } => Box::new(Online {
            address,
            key,
            model,
            language,
            stop: Stop::default(),
        }),
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(("--recognize", rest)) = arguments.split_first().map(|(a, rest)| (a.as_str(), rest))
    {
        return sherpa::serve(rest);
    }
    let (sender, inputs) = mpsc::channel();
    let (to_do, all) = mpsc::channel::<ToDo>();
    let hurry = Stop::default();
    let (deaf, is_deaf) = mpsc::channel();
    let worker = Worker {
        inputs: sender.clone(),
        to_do,
        hurry: hurry.clone(),
        deaf,
    };
    let done = sender.clone();
    std::thread::spawn(move || {
        let mut make = |with: &With| make(with, &hurry);
        engine::work(&all, &mut make, &mut |index, said| {
            let _ = done.send(Input::Said(index, said));
        });
    });
    let mut service = Service::new(SharedOut::new(io::stdout()), Box::new(worker));
    service.start();
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    let mut stream: Option<Stream> = None;
    loop {
        service.draw();
        let wait = service.next().map_or(Duration::from_secs(3600), |at| {
            at.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => service.update(commands),
            Ok(Input::Opened(run, Ok(new))) => {
                if service.wants(run) {
                    service.opened(run, Ok(new.format));
                    stream = Some(new);
                }
            }
            Ok(Input::Opened(run, Err(why))) => service.opened(run, Err(why)),
            Ok(Input::Heard(run, heard)) => service.heard(run, heard),
            Ok(Input::Said(index, said)) => service.hears(index, said),
            Ok(Input::Setup(said)) => service.heard_setup(said),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => service.wait(Instant::now()),
        }
        if is_deaf.try_iter().count() > 0 {
            stream = None;
        }
    }
    drop(stream);
}
