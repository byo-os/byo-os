//! Finds what someone says in the sound of a microphone: from when it gets louder until there is a pause.

use std::collections::VecDeque;

use byo_speech::wav::Resampler;

/// What the recognizer wants
pub const RATE: u32 = 16_000;

/// How many samples are looked at together, which are 30 ms
const FRAME: usize = 480;

const fn frames(milliseconds: usize) -> usize {
    milliseconds * RATE as usize / 1000 / FRAME
}

/// How long it has to be quiet until something is over
const PAUSE: usize = frames(700);

/// How much is kept from before it got louder, as words can begin quietly
const BEFORE: usize = frames(300);

/// What is shorter is a click or a cough.
const SHORTEST: usize = frames(180);

/// The recognizer takes half a minute at once.
const LONGEST: usize = frames(27_000);

/// Nothing below this is someone who talks, however quiet it is otherwise.
const QUIET: f32 = 0.004;

/// The same for what the computer plays. That has no noise of a room, and music isn’t noise either, as people talk or sing with it.
const FAINT: f32 = 0.0015;

/// Captions have to come while it is being said.
const LONGEST_CAPTION: usize = frames(8_000);
const PAUSE_IN_VIDEO: usize = frames(420);

/// So much louder than the noise around it is someone who talks.
const ABOVE: f32 = 3.0;

#[derive(Debug, PartialEq)]
pub enum Heard {
    /// How loud it was, from 0 to 1, a few times a second
    Level(f32),
    /// Someone has begun to say something.
    Begins,
    /// What was said since then, or since the last one of these. What came before it is in the first one.
    More(Vec<f32>),
    /// It is over. This is all that was said, at [`RATE`].
    Said(Vec<f32>),
}

pub struct Listener {
    /// It is what the computer plays, and not a microphone.
    is_computer: bool,
    channels: usize,
    resampler: Resampler,
    waiting: Vec<f32>,
    /// About how loud it is when nobody says anything
    noise: f32,
    before: VecDeque<Vec<f32>>,
    said: Vec<f32>,
    /// How much of that was in a [`Heard::More`]
    told: usize,
    /// Since it began, in frames: how many there were, how many of them were loud, and quiet ones at the end
    count: usize,
    loud: usize,
    quiet: usize,
    /// Whether there was anything else than zeros
    has_sound: bool,
}

/// About how loud it is for people, from 0 to 1
fn level(loudness: f32) -> f32 {
    let decibels = 20.0 * loudness.max(1e-6).log10();
    ((decibels + 55.0) / 45.0).clamp(0.0, 1.0)
}

fn loudness(samples: &[f32]) -> f32 {
    let sum: f32 = samples.iter().map(|s| s * s).sum();
    (sum / samples.len().max(1) as f32).sqrt()
}

impl Listener {
    pub fn new(rate: u32, channels: u16) -> Self {
        Self {
            is_computer: false,
            channels: usize::from(channels.max(1)),
            resampler: Resampler::new(rate, RATE),
            waiting: Vec::new(),
            noise: QUIET,
            before: VecDeque::new(),
            said: Vec::new(),
            told: 0,
            count: 0,
            loud: 0,
            quiet: 0,
            has_sound: false,
        }
    }

    /// For what the computer plays
    pub fn of_computer(rate: u32, channels: u16) -> Self {
        Self {
            is_computer: true,
            ..Self::new(rate, channels)
        }
    }

    pub fn has_sound(&self) -> bool {
        self.has_sound
    }

    /// `samples` are those of a microphone, with all channels.
    pub fn hear(&mut self, samples: &[f32]) -> Vec<Heard> {
        self.has_sound |= samples.iter().any(|s| *s != 0.0);
        let channels = self.channels as f32;
        let moments = samples.chunks_exact(self.channels);
        let one = moments.map(|m| m.iter().sum::<f32>() / channels);
        let new = self.resampler.push(one);
        self.waiting.extend(new);
        let mut heard = Vec::new();
        let mut waiting = std::mem::take(&mut self.waiting);
        let mut frames = waiting.chunks_exact(FRAME);
        for frame in &mut frames {
            self.frame(frame, &mut heard);
        }
        let rest = frames.remainder().len();
        waiting.drain(..waiting.len() - rest);
        self.waiting = waiting;
        heard
    }

    fn frame(&mut self, frame: &[f32], heard: &mut Vec<Heard>) {
        let loudness = loudness(frame);
        heard.push(Heard::Level(level(loudness)));
        let is_loud = match self.is_computer {
            true => loudness > FAINT,
            false => loudness > (self.noise * ABOVE).max(QUIET),
        };
        // It follows silence at once, and noise only slowly, so that talking doesn't count as noise.
        self.noise = match loudness < self.noise {
            true => loudness,
            false => self.noise + (loudness - self.noise) * 0.0003,
        };
        if self.count == 0 {
            self.before.push_back(frame.to_vec());
            if self.before.len() > BEFORE {
                self.before.pop_front();
            }
            if !is_loud {
                return;
            }
            self.said = self.before.drain(..).flatten().collect();
            (self.count, self.loud, self.quiet) = (1, 1, 0);
            return;
        }
        self.said.extend_from_slice(frame);
        self.count += 1;
        if is_loud {
            self.quiet = 0;
            self.loud += 1;
            if self.loud == SHORTEST {
                heard.push(Heard::Begins);
                self.told = 0;
            }
        } else {
            self.quiet += 1;
        }
        if self.loud >= SHORTEST {
            heard.push(Heard::More(self.said[self.told..].to_vec()));
            self.told = self.said.len();
        }
        // After a while, a shorter pause will do.
        let (pause, longest) = match self.is_computer {
            true => (PAUSE_IN_VIDEO, LONGEST_CAPTION),
            false => (PAUSE, LONGEST),
        };
        let pause = if self.count > longest / 2 {
            pause / 2
        } else {
            pause
        };
        if self.quiet >= pause || self.count >= longest {
            heard.extend(self.end().map(Heard::Said));
        }
    }

    /// What was said until now, if that is enough to be something
    pub fn end(&mut self) -> Option<Vec<f32>> {
        let said = std::mem::take(&mut self.said);
        self.count = 0;
        (std::mem::take(&mut self.loud) >= SHORTEST).then_some(said)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone of so many milliseconds in two channels at 48000
    fn tone(milliseconds: usize, loudness: f32) -> Vec<f32> {
        let one = |i: usize| (i as f32 * 0.05).sin() * loudness;
        (0..milliseconds * 48)
            .flat_map(|i| [one(i), one(i)])
            .collect()
    }

    fn said(listener: &mut Listener, samples: &[f32]) -> Vec<usize> {
        // In pieces as they come
        let heard = samples.chunks(1000).flat_map(|part| listener.hear(part));
        let said = heard.filter_map(|h| match h {
            Heard::Said(samples) => Some(samples.len() / 16),
            _ => None,
        });
        said.collect()
    }

    #[test]
    fn it_ends_with_a_pause() {
        let mut listener = Listener::new(48_000, 2);
        assert!(said(&mut listener, &tone(500, 0.0)).is_empty());
        assert!(!listener.has_sound());
        assert!(said(&mut listener, &tone(1000, 0.001)).is_empty());
        assert!(said(&mut listener, &tone(900, 0.3)).is_empty());
        // Between words
        assert!(said(&mut listener, &tone(300, 0.001)).is_empty());
        assert!(said(&mut listener, &tone(500, 0.3)).is_empty());
        let all = said(&mut listener, &tone(1000, 0.001));
        assert_eq!(all.len(), 1);
        // With a bit of what was before and after it
        assert!((2500..2900).contains(&all[0]), "{all:?}");
        assert!(listener.has_sound() && listener.end().is_none());
    }

    #[test]
    fn clicks_and_noise() {
        let mut listener = Listener::new(48_000, 2);
        said(&mut listener, &tone(500, 0.001));
        said(&mut listener, &tone(60, 0.5));
        assert!(said(&mut listener, &tone(1000, 0.001)).is_empty());
        // Someone who doesn't stop
        let all = said(&mut listener, &tone(35_000, 0.3));
        assert_eq!(all.len(), 1);
        assert!(listener.end().is_some_and(|s| s.len() > 16_000));
    }

    #[test]
    fn captions_come_while_it_plays() {
        let mut listener = Listener::of_computer(48_000, 2);
        // Music all the time, which would be noise in a room
        let all = said(&mut listener, &tone(20_000, 0.02));
        assert_eq!(all, [7980, 7980]);
        assert!(said(&mut listener, &tone(2000, 0.0)).len() == 1);
        assert!(said(&mut listener, &tone(2000, 0.0)).is_empty());
    }

    #[test]
    fn while_someone_talks() {
        let mut listener = Listener::new(48_000, 2);
        let mut samples = tone(500, 0.001);
        samples.extend(tone(900, 0.3));
        samples.extend(tone(1000, 0.001));
        let (mut begins, mut parts, mut whole) = (0, Vec::new(), Vec::new());
        for heard in samples.chunks(1000).flat_map(|part| listener.hear(part)) {
            match heard {
                Heard::Level(_) => {}
                Heard::Begins => begins += 1,
                Heard::More(more) => {
                    assert!(begins == 1 && whole.is_empty());
                    parts.extend(more);
                }
                Heard::Said(all) => whole = all,
            }
        }
        // The parts are the same as all of it.
        assert!(!whole.is_empty() && parts == whole);
    }

    #[test]
    fn levels() {
        assert_eq!(level(0.0), 0.0);
        assert_eq!(level(1.0), 1.0);
        assert!(level(0.05) > 0.5 && level(0.05) < 0.8);
        let mut listener = Listener::new(16_000, 1);
        let heard = listener.hear(&[0.0; FRAME + 5]);
        assert_eq!(heard, [Heard::Level(0.0)]);
    }
}
