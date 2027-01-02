//! Reads text aloud, for everyone who has some. See `SPEECH.md`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};

use crate::wav::Sound;
use crate::{engine, setup};
use byo::Command;
use byo::pipes::Io;
use byo_kit::component::items::Item;
use byo_kit::component::list::Entry;
use byo_kit::out::SharedOut;

use crate::engine::Voice;
use crate::phone::{Done, Phone};
use crate::player::{self, Player};
use crate::service::{Service, Work};

/// What the main loop waits for
enum Input {
    Commands(Vec<Command>),
    Voices(Vec<Voice>),
    Made(u64, usize, Result<Sound, String>),
    Player(player::Said),
    Setup(setup::Said),
    End,
}

/// Phones have no programs that read, but voices of their own.
const IS_PHONE: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// What is done in threads, or by the platform
struct Worker {
    inputs: Sender<Input>,
    phone: Option<Rc<RefCell<Phone>>>,
    player: Player,
    /// How often it was looked for voices. Only the last answer counts.
    looks: Arc<AtomicU64>,
}

impl Work for Worker {
    fn look(&mut self) {
        if let Some(phone) = &self.phone {
            return phone.borrow_mut().look();
        }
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
        if let Some(phone) = &self.phone {
            let result = phone.borrow_mut().make(run, index, voice, text, rate);
            if let Err(why) = result {
                let _ = self.inputs.send(Input::Made(run, index, Err(why)));
            }
            return;
        }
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
        if let Some(phone) = &self.phone {
            phone.borrow_mut().stop();
        }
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

pub fn run(io: Io, _: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let said = sender.clone();
    let player = Player::start(move |what| drop(said.send(Input::Player(what))));
    let out = SharedOut::new(io.output);
    let phone = IS_PHONE.then(|| Rc::new(RefCell::new(Phone::new(out.clone()))));
    let worker = Worker {
        inputs: sender.clone(),
        phone: phone.clone(),
        player: player.expect("there can be a thread"),
        looks: Arc::default(),
    };
    let mut service = Service::new(out, Box::new(worker));
    service.start();
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        let _ = sender.send(Input::End);
    });
    for input in inputs {
        match input {
            Input::Commands(mut commands) => {
                let done = phone.as_ref().map(|p| p.borrow_mut().hear(&mut commands));
                for done in done.into_iter().flatten() {
                    match done {
                        Done::Voices(voices) => service.looked(voices),
                        Done::Made(run, index, result) => service.made(run, index, result),
                    }
                }
                service.update(commands);
            }
            Input::Voices(voices) => service.looked(voices),
            Input::Made(run, index, result) => service.made(run, index, result),
            Input::Player(said) => service.heard(said),
            Input::Setup(said) => service.heard_setup(said),
            Input::End => break,
        }
        service.draw();
    }
    engine::clean();
    0
}
