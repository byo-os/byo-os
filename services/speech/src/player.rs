//! Plays sentences one after the other, and says where it is. The output is only open while there is something to play.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use byo_speech::wav::Sound;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};

/// How often it says where it is
const OFTEN: Duration = Duration::from_millis(40);

/// How long the output stays open without anything to play
const IDLE: Duration = Duration::from_secs(2);

enum Wish {
    Play(u64, usize, Sound),
    Pause,
    Resume,
    Stop,
}

/// What it says, about a run and the number of a sentence in it
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// So many seconds of it were heard.
    At(u64, usize, f64),
    Played(u64, usize),
    /// There is no sound. The text is for people.
    Failed(String),
}

struct Part {
    run: u64,
    index: usize,
    rate: u32,
    samples: Vec<f32>,
    at: usize,
}

#[derive(Default)]
struct Queue {
    parts: VecDeque<Part>,
    is_paused: bool,
    failure: Option<String>,
}

impl Queue {
    fn next(&mut self) -> f32 {
        if self.is_paused {
            return 0.0;
        }
        // Those that are over are still there until someone was told.
        let part = self.parts.iter_mut().find(|p| p.at < p.samples.len());
        part.map_or(0.0, |part| {
            part.at += 1;
            part.samples[part.at - 1]
        })
    }

    /// Those that are over, and where the current one is
    fn news(&mut self) -> Vec<Said> {
        let mut news = Vec::new();
        while let Some(part) = self.parts.front() {
            if part.at < part.samples.len() {
                let seconds = part.at as f64 / f64::from(part.rate.max(1));
                news.push(Said::At(part.run, part.index, seconds));
                break;
            }
            news.push(Said::Played(part.run, part.index));
            self.parts.pop_front();
        }
        news
    }

    /// The output has another rate than what is there.
    fn change_rate(&mut self, rate: u32) {
        for part in self.parts.iter_mut().filter(|p| p.rate != rate) {
            let share = part.at as f64 / part.samples.len().max(1) as f64;
            let sound = Sound {
                rate: part.rate,
                samples: std::mem::take(&mut part.samples),
            };
            part.samples = sound.at_rate(rate);
            part.at = (share * part.samples.len() as f64) as usize;
            part.rate = rate;
        }
    }
}

type Shared = Arc<Mutex<Queue>>;

fn lock(queue: &Shared) -> MutexGuard<'_, Queue> {
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    queue: Shared,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: SizedSample + FromSample<f32> + 'static,
{
    let channels = usize::from(config.channels.max(1));
    let failed = queue.clone();
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            let mut queue = lock(&queue);
            for moment in data.chunks_mut(channels) {
                moment.fill(T::from_sample(queue.next()));
            }
        },
        move |error: cpal::StreamError| lock(&failed).failure = Some(error.to_string()),
        None,
    )
}

/// Open the output of the system. Returns its rate, too.
fn open(queue: &Shared) -> Result<(cpal::Stream, u32), String> {
    let device = cpal::default_host().default_output_device();
    let device = device.ok_or("No sound output device found.")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = config.sample_rate();
    let (kind, config) = (config.sample_format(), config.config());
    lock(queue).change_rate(rate);
    let queue = queue.clone();
    let stream = match kind {
        cpal::SampleFormat::I16 => build::<i16>(&device, &config, queue),
        cpal::SampleFormat::I32 => build::<i32>(&device, &config, queue),
        cpal::SampleFormat::U8 => build::<u8>(&device, &config, queue),
        cpal::SampleFormat::F32 => build::<f32>(&device, &config, queue),
        other => return Err(format!("The audio format {other} isn’t supported.")),
    };
    let stream = stream.map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, rate))
}

fn work(wishes: &Receiver<Wish>, tell: impl Fn(Said)) {
    let queue = Shared::default();
    let mut output: Option<(cpal::Stream, u32)> = None;
    loop {
        let is_playing = {
            let queue = lock(&queue);
            !queue.is_paused && !queue.parts.is_empty()
        };
        let wait = match (is_playing, &output) {
            (true, _) => OFTEN,
            (false, Some(_)) => IDLE,
            (false, None) => Duration::from_secs(3600),
        };
        match wishes.recv_timeout(wait) {
            Ok(Wish::Play(run, index, sound)) => {
                let rate = output.as_ref().map_or(sound.rate, |(_, rate)| *rate);
                let part = Part {
                    run,
                    index,
                    rate,
                    samples: sound.at_rate(rate),
                    at: 0,
                };
                lock(&queue).parts.push_back(part);
            }
            Ok(Wish::Pause) => lock(&queue).is_paused = true,
            Ok(Wish::Resume) => lock(&queue).is_paused = false,
            Ok(Wish::Stop) => *lock(&queue) = Queue::default(),
            Err(RecvTimeoutError::Timeout) if !is_playing => output = None,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // Not in the `if`, where it would stay locked
        let failure = lock(&queue).failure.take();
        if let Some(why) = failure {
            output = None;
            *lock(&queue) = Queue::default();
            tell(Said::Failed(why));
        }
        let needs_output = {
            let queue = lock(&queue);
            !queue.is_paused && !queue.parts.is_empty()
        };
        if needs_output && output.is_none() {
            match open(&queue) {
                Ok(new) => output = Some(new),
                Err(why) => {
                    *lock(&queue) = Queue::default();
                    tell(Said::Failed(why));
                }
            }
        }
        let news = lock(&queue).news();
        news.into_iter().for_each(&tell);
    }
}

/// The thread that plays
pub struct Player(Sender<Wish>);

impl Player {
    pub fn start(tell: impl Fn(Said) + Send + 'static) -> std::io::Result<Self> {
        let (sender, wishes) = channel();
        let player = std::thread::Builder::new().name("player".into());
        player.spawn(move || work(&wishes, tell))?;
        Ok(Self(sender))
    }

    fn wish(&self, wish: Wish) {
        // It only ends with us.
        let _ = self.0.send(wish);
    }

    pub fn play(&self, run: u64, index: usize, sound: Sound) {
        self.wish(Wish::Play(run, index, sound));
    }

    pub fn pause(&self) {
        self.wish(Wish::Pause);
    }

    pub fn resume(&self) {
        self.wish(Wish::Resume);
    }

    /// Forget all that there is to play, and that it was paused.
    pub fn stop(&self) {
        self.wish(Wish::Stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(index: usize, samples: &[f32]) -> Part {
        Part {
            run: 1,
            index,
            rate: 2,
            samples: samples.to_vec(),
            at: 0,
        }
    }

    #[test]
    fn one_after_the_other() {
        let mut queue = Queue::default();
        queue
            .parts
            .extend([part(0, &[0.1, 0.2]), part(1, &[]), part(2, &[0.3])]);
        assert_eq!(queue.next(), 0.1);
        assert_eq!(queue.news(), [Said::At(1, 0, 0.5)]);
        queue.is_paused = true;
        assert_eq!(queue.next(), 0.0);
        queue.is_paused = false;
        assert_eq!([queue.next(), queue.next(), queue.next()], [0.2, 0.3, 0.0]);
        let played: Vec<_> = (0..3).map(|i| Said::Played(1, i)).collect();
        assert_eq!(queue.news(), played);
        assert!(queue.news().is_empty());
    }

    #[test]
    fn another_output() {
        let mut queue = Queue::default();
        queue.parts.push_back(part(0, &[0.0; 4]));
        queue.parts[0].at = 2;
        queue.change_rate(4);
        assert_eq!((queue.parts[0].at, queue.parts[0].samples.len()), (4, 8));
        assert_eq!(queue.news(), [Said::At(1, 0, 1.0)]);
    }
}
