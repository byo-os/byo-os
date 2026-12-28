//! Reads text aloud, for everyone who has some. See `SPEECH.md`.

mod engine;
mod player;
mod service;
mod text;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};

use byo::Command;
use byo_kit::component::items::Item;
use byo_kit::component::list::Entry;
use byo_kit::out::SharedOut;
use byo_speech::setup;
use byo_speech::wav::Sound;

use engine::Voice;
use player::Player;
use service::{Service, Work};

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    Voices(Vec<Voice>),
    Made(u64, usize, Result<Sound, String>),
    Player(player::Said),
    Setup(setup::Said),
    End,
}

/// What is done in threads
struct Worker {
    inputs: Sender<Input>,
    player: Player,
    /// How often it was looked for voices. Only the last answer counts.
    looks: Arc<AtomicU64>,
}

impl Work for Worker {
    fn look(&mut self) {
        let (inputs, looks) = (self.inputs.clone(), self.looks.clone());
        let number = looks.fetch_add(1, Ordering::Relaxed) + 1;
        std::thread::spawn(move || {
            let voices = engine::installed();
            if looks.load(Ordering::Relaxed) == number {
                // Nobody listens any more if everything ends.
                let _ = inputs.send(Input::Voices(voices));
            }
        });
    }

    fn make(&mut self, run: u64, index: usize, voice: &Voice, text: &str, rate: f64) {
        let (inputs, voice, text) = (self.inputs.clone(), voice.clone(), text.to_owned());
        std::thread::spawn(move || {
            let result = engine::make(&voice, &text, rate);
            let _ = inputs.send(Input::Made(run, index, result));
        });
    }

    fn play(&mut self, run: u64, index: usize, sound: Sound, made: f64, rate: f64) {
        self.player.play(run, index, sound, made, rate);
    }

    fn set_rate(&mut self, rate: f64) {
        self.player.set_rate(rate);
    }

    fn pause(&mut self) {
        self.player.pause();
    }

    fn resume(&mut self) {
        self.player.resume();
    }

    fn stop(&mut self) {
        self.player.stop();
    }

    fn others(&self) -> Vec<Item> {
        engine::others()
    }

    fn remove(&mut self, id: &str) -> Result<(), String> {
        engine::remove(id).map_err(|e| e.to_string())
    }

    fn needed(&self, language: &str) -> Vec<&'static Entry> {
        engine::needed(language)
    }

    fn tell(&self) -> setup::Tell {
        let inputs = self.inputs.clone();
        Arc::new(move |said| drop(inputs.send(Input::Setup(said))))
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let said = sender.clone();
    let player = Player::start(move |what| drop(said.send(Input::Player(what))));
    let worker = Worker {
        inputs: sender.clone(),
        player: player.expect("there can be a thread"),
        looks: Arc::default(),
    };
    let mut service = Service::new(SharedOut::new(io::stdout()), Box::new(worker));
    service.start();
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    for input in inputs {
        match input {
            Input::Commands(commands) => service.update(commands),
            Input::Voices(voices) => service.looked(voices),
            Input::Made(run, index, result) => service.made(run, index, result),
            Input::Player(said) => service.heard(said),
            Input::Setup(said) => service.heard_setup(said),
            Input::End => break,
        }
        service.draw();
    }
    engine::clean();
}
