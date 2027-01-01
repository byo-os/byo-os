//! Plays sentences one after the other, and says where it is. The output is only open while there is something to play.

use byo_kit::tr;
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use byo_speech::wav::{Sound, at_pace};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};

/// How often it says where it is
const OFTEN: Duration = Duration::from_millis(40);

/// How long the output stays open without anything to play
const IDLE: Duration = Duration::from_secs(2);

enum Wish {
    /// The last two are how fast it was made, and how fast it should be.
    Play(u64, usize, Sound, f64, f64),
    /// How fast all of it should be from now on
    Rate(f64),
    Pause,
    Resume,
    Stop,
}

/// What it says, about a run and the number of a sentence in it
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// So many seconds of it were heard, as it was made.
    At(u64, usize, f64),
    Played(u64, usize),
    /// There is no sound. The text is for people.
    Failed(String),
}

struct Part {
    run: u64,
    index: usize,
    /// Samples for each second
    rate: u32,
    /// As it was made, and how fast that was
    source: Arc<Vec<f32>>,
    made: f64,
    /// What is played: the rest of it from `from` on, and how much faster that is
    samples: Arc<Vec<f32>>,
    from: f64,
    pace: f64,
    at: usize,
}

impl Part {
    fn new(run: u64, index: usize, rate: u32, samples: Vec<f32>, made: f64) -> Self {
        let source = Arc::new(samples);
        Self {
            run,
            index,
            rate,
            samples: source.clone(),
            source,
            made,
            from: 0.0,
            pace: 1.0,
            at: 0,
        }
    }

    /// Which sample of the source is heard now
    fn place(&self) -> f64 {
        self.from + self.at as f64 * self.pace
    }

    /// The rest of it at another pace
    fn paced(&self, pace: f64) -> Paced {
        let from = (self.place() as usize).min(self.source.len());
        Paced {
            key: (self.run, self.index),
            samples: Arc::new(at_pace(&self.source[from..], self.rate, pace)),
            from: from as f64,
            pace,
        }
    }

    /// Go on with that. It took a moment to make, and this went on meanwhile.
    fn set(&mut self, new: Paced) {
        let at = ((self.place() - new.from) / new.pace).max(0.0) as usize;
        self.at = at.min(new.samples.len());
        (self.samples, self.from, self.pace) = (new.samples, new.from, new.pace);
    }
}

/// The rest of a sentence, made faster or slower
struct Paced {
    key: (u64, usize),
    samples: Arc<Vec<f32>>,
    from: f64,
    pace: f64,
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
                let seconds = part.place() / f64::from(part.rate.max(1));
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
            let place = part.place() * f64::from(rate) / f64::from(part.rate.max(1));
            let sound = Sound {
                rate: part.rate,
                samples: part.source.to_vec(),
            };
            let new = Part::new(part.run, part.index, rate, sound.at_rate(rate), part.made);
            let pace = std::mem::replace(part, new).pace;
            part.at = (place as usize).min(part.samples.len());
            if pace != 1.0 {
                let paced = part.paced(pace);
                part.set(paced);
            }
        }
    }

    fn set(&mut self, new: Paced) {
        let mut parts = self.parts.iter_mut();
        if let Some(part) = parts.find(|p| (p.run, p.index) == new.key) {
            part.set(new);
        }
    }
}

type Shared = Arc<Mutex<Queue>>;

/// Everything that is still to be heard at another rate. What makes the sound doesn't wait for that.
fn change_pace(queue: &Shared, rate: f64) {
    let copy = |p: &Part| Part {
        source: p.source.clone(),
        samples: p.samples.clone(),
        ..*p
    };
    let parts: Vec<Part> = lock(queue).parts.iter().map(copy).collect();
    for part in parts {
        let new = part.paced(rate / part.made);
        lock(queue).set(new);
    }
}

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
        move |error: cpal::StreamError| {
            // It goes on by itself after a gap.
            if !matches!(error, cpal::StreamError::BufferUnderrun) {
                lock(&failed).failure = Some(error.to_string());
            }
        },
        None,
    )
}

/// Open the output of the system. Returns its rate, too.
fn open(queue: &Shared) -> Result<(cpal::Stream, u32), String> {
    let device = cpal::default_host().default_output_device();
    let device = device.ok_or(tr!("No sound output device found."))?;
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
        other => return Err(tr!("The audio format {other} isn’t supported.", other)),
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
            Ok(Wish::Play(run, index, sound, made, wanted)) => {
                let rate = output.as_ref().map_or(sound.rate, |(_, rate)| *rate);
                let mut part = Part::new(run, index, rate, sound.at_rate(rate), made);
                if made != wanted {
                    let paced = part.paced(wanted / made);
                    part.set(paced);
                }
                lock(&queue).parts.push_back(part);
            }
            Ok(Wish::Rate(rate)) => change_pace(&queue, rate),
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

    /// `made` is how fast it was made, and `rate` how fast it should be.
    pub fn play(&self, run: u64, index: usize, sound: Sound, made: f64, rate: f64) {
        self.wish(Wish::Play(run, index, sound, made, rate));
    }

    /// How fast it goes on
    pub fn set_rate(&self, rate: f64) {
        self.wish(Wish::Rate(rate));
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
        Part::new(1, index, 2, samples.to_vec(), 1.0)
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

    #[test]
    fn another_pace_in_the_middle() {
        let queue = Shared::default();
        let samples = vec![0.5; 8000];
        // One was made at the normal rate, and one is twice as fast already.
        let parts = [1.0, 2.0].map(|made| Part::new(1, made as usize, 8000, samples.clone(), made));
        lock(&queue).parts.extend(parts);
        lock(&queue).parts[0].at = 4000;
        change_pace(&queue, 2.0);
        let mut all = lock(&queue);
        assert_eq!(all.parts[0].samples.len(), 2000);
        assert_eq!(all.parts[1].samples.len(), 8000);
        assert_eq!(all.news(), [Said::At(1, 1, 0.5)]);
        all.parts[0].at = 1000;
        assert_eq!(all.news(), [Said::At(1, 1, 0.75)]);
        drop(all);
        // It goes on from there, also with another output.
        change_pace(&queue, 0.5);
        let mut all = lock(&queue);
        assert_eq!(all.parts[0].samples.len(), 4000);
        all.change_rate(4000);
        assert_eq!(all.news(), [Said::At(1, 1, 0.75)]);
        assert_eq!(all.parts[0].samples.len(), 2000);
    }

    #[test]
    fn what_went_on_meanwhile() {
        let mut part = Part::new(1, 0, 8000, vec![0.5; 8000], 1.0);
        let new = part.paced(2.0);
        part.at = 800;
        part.set(new);
        assert_eq!((part.at, part.place()), (400, 800.0));
    }
}
