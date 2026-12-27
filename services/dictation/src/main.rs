//! Writes what someone says into the field that has the focus. See `DICTATION.md`.

mod draw;
mod listen;
mod service;
mod whisper;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::Command;
use byo_capture::sound::{self, Choice, Stream};
use byo_kit::component::list::{find, own_folder};
use byo_kit::out::SharedOut;
use byo_speech::setup;

use service::{Job, Service, Work};

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    Opened(u64, Result<Stream, String>),
    Heard(u64, sound::Heard),
    Recognized(u64, Result<String, String>),
    Setup(setup::Said),
    End,
}

/// What is done in threads. The microphone is on as long as someone has its `Stream`, which is the main loop.
struct Worker {
    inputs: Sender<Input>,
    jobs: Sender<Job>,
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

    fn recognize(&mut self, job: Job) {
        let _ = self.jobs.send(job);
    }

    fn tools(&self, model: &str) -> Option<(PathBuf, PathBuf)> {
        let program = find("whisper")?.path()?;
        let model = own_folder()
            .join("speech-models")
            .join(model)
            .join("model.bin");
        model.is_file().then_some((program, model))
    }

    fn tell(&self) -> setup::Tell {
        let inputs = self.inputs.clone();
        Arc::new(move |said| drop(inputs.send(Input::Setup(said))))
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let (jobs, to_do) = mpsc::channel::<Job>();
    let (deaf, is_deaf) = mpsc::channel();
    let worker = Worker {
        inputs: sender.clone(),
        jobs,
        deaf,
    };
    let done = sender.clone();
    std::thread::spawn(move || {
        for job in to_do {
            let text = whisper::recognize(&job.program, &job.model, &job.language, job.samples);
            let _ = done.send(Input::Recognized(job.index, text));
        }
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
            Ok(Input::Recognized(index, text)) => service.recognized(index, text),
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
