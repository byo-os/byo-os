//! Sound with one channel, and WAV files of it: those that engines write, and what a recognizer gets.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sound {
    pub rate: u32,
    /// 1 is the loudest.
    pub samples: Vec<f32>,
}

impl Sound {
    pub fn seconds(&self) -> f64 {
        match self.rate {
            0 => 0.0,
            rate => self.samples.len() as f64 / f64::from(rate),
        }
    }

    /// Numbers of two bytes, without anything around them
    pub fn of_raw(data: &[u8], rate: u32) -> Self {
        let samples = data.as_chunks::<2>().0.iter();
        let samples = samples.map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0);
        Self {
            rate,
            samples: samples.collect(),
        }
    }

    /// When something can be heard for the first and last time, in seconds. Engines leave some silence at the end.
    pub fn loud(&self) -> (f64, f64) {
        let is_loud = |s: &f32| s.abs() > 0.01;
        let first = self.samples.iter().position(is_loud);
        let last = self.samples.iter().rposition(is_loud);
        match (first, last) {
            (Some(first), Some(last)) => {
                let at = |i: usize| i as f64 / f64::from(self.rate.max(1));
                (at(first), at(last + 1))
            }
            _ => (0.0, self.seconds()),
        }
    }

    /// The same at another rate, with lines between the samples
    pub fn at_rate(&self, rate: u32) -> Vec<f32> {
        if rate == self.rate || self.rate == 0 || rate == 0 {
            return self.samples.clone();
        }
        let step = f64::from(self.rate) / f64::from(rate);
        let count = (self.samples.len() as f64 / step) as usize;
        let sample = |i: usize| self.samples.get(i).copied().unwrap_or(0.0);
        let one = |i: usize| {
            let at = i as f64 * step;
            let (before, share) = (at as usize, at.fract() as f32);
            sample(before) * (1.0 - share) + sample(before + 1) * share
        };
        (0..count).map(one).collect()
    }
}

/// Speech that is `pace` times as fast, with the same voice: pieces of 40 ms of it, closer to each other or farther away. Each
/// is taken from where it goes on best from the one before, so that the waves of a voice stay whole.
pub fn at_pace(samples: &[f32], rate: u32, pace: f64) -> Vec<f32> {
    if (pace - 1.0).abs() < 0.001 || pace <= 0.0 {
        return samples.to_vec();
    }
    // Half of a piece, which the next one covers
    let half = (rate as usize / 50).max(4);
    // Deep voices have waves of about 10 ms.
    let around = half / 2;
    // This is precise enough to find them.
    let stride = (rate as usize / 8000).max(1);
    let at = |i: usize| samples.get(i).copied().unwrap_or(0.0);
    let is_close = |from: usize, next: usize| {
        let (mut both, mut own) = (0.0, 1e-6);
        for i in (0..half).step_by(stride) {
            both += at(from + i) * at(next + i);
            own += at(from + i) * at(from + i);
        }
        both / own.sqrt()
    };
    let length = (samples.len() as f64 / pace) as usize;
    let mut out = vec![0.0; length + 2 * half];
    let mut last = 0;
    for start in (0..length).step_by(half) {
        let mut from = 0;
        if start > 0 {
            let next = last + half;
            let middle = (start as f64 * pace) as usize;
            let places = (middle.saturating_sub(around)..=middle + around).step_by(stride);
            let places = places.map(|from| (is_close(from, next), from));
            from = places
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map_or(middle, |p| p.1);
        }
        for i in 0..2 * half {
            let turn = i as f32 / half as f32 * std::f32::consts::PI;
            // Two of these on top of each other are 1. There is nothing before the first.
            let share = match start == 0 && i < half {
                true => 1.0,
                false => 0.5 - 0.5 * turn.cos(),
            };
            out[start + i] += at(from + i) * share;
        }
        last = from;
    }
    out.truncate(length);
    out
}

/// What is in a WAV file, as one channel. `None` if it is something else, or in a format that nobody here uses.
pub fn read(data: &[u8]) -> Option<Sound> {
    let mut rest = data
        .strip_prefix(b"RIFF")?
        .get(4..)?
        .strip_prefix(b"WAVE")?;
    let mut format = None;
    loop {
        let (name, after) = rest.split_at_checked(4)?;
        let (length, after) = after.split_at_checked(4)?;
        let length = u32::from_le_bytes(length.try_into().ok()?) as usize;
        // If it is written to a pipe, nobody knows the length before the end, and there is some large number.
        let content = after.get(..length).unwrap_or(after);
        match name {
            b"fmt " => {
                let two = |at: usize| Some(u16::from_le_bytes(*content.get(at..)?.first_chunk()?));
                let rate = u32::from_le_bytes(*content.get(4..)?.first_chunk()?);
                // The one for others says at its end what it is.
                let kind = match two(0)? {
                    0xfffe => two(24)?,
                    kind => kind,
                };
                format = Some((kind, two(14)?, usize::from(two(2)?).max(1), rate));
            }
            b"data" => {
                let (kind, bits, channels, rate) = format?;
                let all: Vec<f32> = match (kind, bits) {
                    (1, 16) => Sound::of_raw(content, rate).samples,
                    (3, 32) => {
                        let samples = content.as_chunks::<4>().0.iter();
                        samples.map(|b| f32::from_le_bytes(*b)).collect()
                    }
                    _ => return None,
                };
                let samples = match channels {
                    1 => all,
                    more => {
                        let moments = all.chunks_exact(more);
                        moments
                            .map(|m| m.iter().sum::<f32>() / more as f32)
                            .collect()
                    }
                };
                return Some(Sound { rate, samples });
            }
            _ => {}
        }
        // They begin at even places.
        rest = after.get(length + length % 2..)?;
    }
}

/// A WAV file with numbers of two bytes
pub fn write(sound: &Sound) -> Vec<u8> {
    let bytes = sound.samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16_u32.to_le_bytes());
    // Plain numbers, one channel
    out.extend(1_u16.to_le_bytes());
    out.extend(1_u16.to_le_bytes());
    out.extend(sound.rate.to_le_bytes());
    out.extend((sound.rate * 2).to_le_bytes());
    out.extend(2_u16.to_le_bytes());
    out.extend(16_u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for sample in &sound.samples {
        out.extend(((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

/// Turns sound that is still coming in into another rate: each new sample is the average of those that it stands for.
pub struct Resampler {
    /// How many of the old ones a new one stands for
    step: f64,
    /// How much of the next one isn't there yet
    left: f64,
    sum: f64,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = f64::from(from.max(1)) / f64::from(to.max(1));
        Self {
            step,
            left: step,
            sum: 0.0,
        }
    }

    pub fn push(&mut self, samples: impl IntoIterator<Item = f32>) -> Vec<f32> {
        let mut out = Vec::new();
        for sample in samples {
            let sample = f64::from(sample);
            let mut amount = 1.0;
            while amount >= self.left {
                amount -= self.left;
                out.push(((self.sum + sample * self.left) / self.step) as f32);
                (self.sum, self.left) = (0.0, self.step);
            }
            self.sum += sample * amount;
            self.left -= amount;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: &[f32], b: &[f32]) {
        assert_eq!(a.len(), b.len(), "{a:?} {b:?}");
        assert!(
            a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001),
            "{a:?} {b:?}"
        );
    }

    #[test]
    fn there_and_back() {
        let sound = Sound {
            rate: 16000,
            samples: vec![0.0, 0.5, -0.5, 1.0],
        };
        let read = read(&write(&sound)).unwrap();
        assert_eq!(read.rate, 16000);
        close(&read.samples, &sound.samples);
    }

    #[test]
    fn files_of_others() {
        let mut data = write(&Sound {
            rate: 22050,
            samples: vec![0.25; 3],
        });
        // eSpeak NG doesn't know the length when it writes the header.
        data[40..44].copy_from_slice(&0x7fff_f000_u32.to_le_bytes());
        close(&read(&data).unwrap().samples, &[0.25; 3]);
        // macOS puts something in between, here with an odd length.
        let mut more = data[..36].to_vec();
        more.extend(b"FLLR\x03\0\0\0abc\0");
        more.extend(&data[36..]);
        close(&read(&more).unwrap().samples, &[0.25; 3]);
        // Two channels become one.
        data[22] = 2;
        data.extend(8192_i16.to_le_bytes());
        close(&read(&data).unwrap().samples, &[0.25; 2]);
        assert!(read(b"RIFF").is_none() && read(b"").is_none());
        assert!(read(&data[..40]).is_none());
    }

    #[test]
    fn other_rates() {
        let sound = Sound {
            rate: 2,
            samples: vec![0.0, 1.0],
        };
        close(&sound.at_rate(4), &[0.0, 0.5, 1.0, 0.5]);
        assert_eq!(sound.seconds(), 1.0);
        let mut third = Resampler::new(48000, 16000);
        close(&third.push([0.3, 0.6, 0.9, 1.0]), &[0.6]);
        close(&third.push([1.0, 1.0]), &[1.0]);
        let mut odd = Resampler::new(44100, 16000);
        let count = odd.push(vec![0.5; 44100]).len();
        assert!((15999..=16000).contains(&count), "{count}");
    }

    #[test]
    fn faster_with_the_same_voice() {
        // A second of 200 Hz
        let wave = |i: usize| (i as f32 / 8000.0 * 200.0 * std::f32::consts::TAU).sin();
        let voice: Vec<f32> = (0..8000).map(wave).collect();
        let waves = |samples: &[f32]| {
            let ups = samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0);
            ups.count() as f64 / samples.len() as f64
        };
        for pace in [0.5, 0.75, 1.25, 2.0, 3.0] {
            let new = at_pace(&voice, 8000, pace);
            assert_eq!(new.len(), (8000.0 / pace) as usize);
            let change = waves(&new) / waves(&voice);
            assert!((0.9..1.1).contains(&change), "{pace}: {change}");
            let loudest = new.iter().fold(0.0_f32, |most, s| most.max(s.abs()));
            assert!((0.8..1.3).contains(&loudest), "{pace}: {loudest}");
        }
        assert_eq!(at_pace(&voice, 8000, 1.0), voice);
        assert!(at_pace(&[], 8000, 2.0).is_empty());
    }

    #[test]
    fn silence_around_it() {
        let sound = Sound {
            rate: 2,
            samples: vec![0.0, 0.5, 0.5, 0.0],
        };
        assert_eq!(sound.loud(), (0.5, 1.5));
        let silent = Sound {
            rate: 2,
            samples: vec![0.0; 4],
        };
        assert_eq!(silent.loud(), (0.0, 2.0));
    }
}
